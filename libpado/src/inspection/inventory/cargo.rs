//! Native Cargo (`Cargo.toml` + `Cargo.lock`) dependency inventory extractor.
//!
//! Preserves workspace inheritance, alternative registries, Git dependencies,
//! local path dependencies, and multiple resolved versions of the same crate.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity,
    ResolvedComponent, SupportLevel,
};

type ParsedCargoLockPkg = (
    ComponentId,
    String,
    String,
    PackageSource,
    Option<String>,
    Vec<String>,
);

const CRATES_IO_INDEX: &str = "registry+https://github.com/rust-lang/crates.io-index";

pub struct CargoExtractor;

impl InventoryExtractor for CargoExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "cargo-native",
            name: "Cargo native manifest and lockfile extractor",
            ecosystems: &["cargo"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("Cargo.toml") {
            if project.entries.contains("Cargo.lock") {
                SupportLevel::Full
            } else {
                SupportLevel::Partial
            }
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: true,
            resolved_inventory: true,
            dependency_graph: true,
            version_comparison: true,
            update_candidates: true,
            advisories: true,
            licensing: true,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::CARGO);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let root_manifest_path = project.root.join("Cargo.toml");
        let root_manifest_ev = evidence.add(
            EvidenceKind::Manifest {
                path: root_manifest_path.clone(),
            },
            None,
        );

        let root_raw = fs::read_to_string(&root_manifest_path)
            .map_err(|e| format!("failed to read Cargo.toml: {e}"))?;
        let root_toml: toml::Value = match toml::from_str(&root_raw) {
            Ok(v) => v,
            Err(e) => {
                inventory.diagnostics.push(ExtractionDiagnostic {
                    rule_id: "manifest.invalid".to_string(),
                    path: Some(root_manifest_path),
                    message: format!("invalid Cargo.toml: {e}"),
                    is_error: true,
                });
                inventory.completeness = InventoryCompleteness::Partial;
                return Ok(inventory);
            }
        };

        let mut direct_dep_names: BTreeSet<String> = BTreeSet::new();
        let mut workspace_member_names: BTreeSet<String> = BTreeSet::new();

        // Workspace inherited dependency definitions (`[workspace.dependencies]`)
        let workspace_deps = root_toml
            .get("workspace")
            .and_then(|w| w.get("dependencies"))
            .and_then(|d| d.as_table());

        // Parse root package if present
        let root_pkg_name = root_toml
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .map(str::to_string);

        if let Some(ref pkg_name) = root_pkg_name {
            workspace_member_names.insert(pkg_name.clone());
            let owner = ComponentId::new(format!("cargo:workspace:{pkg_name}"));
            parse_manifest_deps(
                &root_toml,
                &owner,
                &eco,
                workspace_deps,
                &root_manifest_ev,
                &mut inventory.declarations,
                &mut direct_dep_names,
            );
        }

        // Parse workspace members if this is a Cargo workspace
        if let Some(ref ws) = project.workspace {
            for member in &ws.declared_members {
                let member_toml_path = member.path.join("Cargo.toml");
                if member_toml_path == root_manifest_path || !member_toml_path.exists() {
                    continue;
                }
                let ev = evidence.add(
                    EvidenceKind::Manifest {
                        path: member_toml_path.clone(),
                    },
                    None,
                );
                match fs::read_to_string(&member_toml_path)
                    .ok()
                    .and_then(|s| toml::from_str::<toml::Value>(&s).ok())
                {
                    Some(member_toml) => {
                        let member_name = member_toml
                            .get("package")
                            .and_then(|p| p.get("name"))
                            .and_then(|n| n.as_str())
                            .unwrap_or(&member.name)
                            .to_string();
                        workspace_member_names.insert(member_name.clone());
                        let owner = ComponentId::new(format!("cargo:workspace:{member_name}"));
                        parse_manifest_deps(
                            &member_toml,
                            &owner,
                            &eco,
                            workspace_deps,
                            &ev,
                            &mut inventory.declarations,
                            &mut direct_dep_names,
                        );
                    }
                    None => {
                        inventory.diagnostics.push(ExtractionDiagnostic {
                            rule_id: "manifest.invalid".to_string(),
                            path: Some(member_toml_path),
                            message: "failed to parse workspace member Cargo.toml".to_string(),
                            is_error: true,
                        });
                    }
                }
            }
        }

        // Parse Cargo.lock (check project root or workspace root)
        let lock_path = find_cargo_lock(project);
        if let Some(lock_path) = lock_path {
            let lock_raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read Cargo.lock: {e}"))?;
            let lock_toml: toml::Value = match toml::from_str(&lock_raw) {
                Ok(v) => v,
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(lock_path),
                        message: format!("invalid Cargo.lock: {e}"),
                        is_error: true,
                    });
                    inventory.completeness = InventoryCompleteness::Partial;
                    return Ok(inventory);
                }
            };

            let lock_version = lock_toml
                .get("version")
                .and_then(|v| v.as_integer())
                .map(|v| v.to_string());
            let lock_ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: lock_version,
                },
                None,
            );

            let packages = lock_toml
                .get("package")
                .and_then(|p| p.as_array())
                .cloned()
                .unwrap_or_default();

            // Index packages by (name, version) -> ComponentId and name -> Vec<ComponentId>
            let mut by_name: BTreeMap<String, Vec<(String, ComponentId)>> = BTreeMap::new();
            let mut parsed_pkgs: Vec<ParsedCargoLockPkg> = Vec::new();

            for pkg in &packages {
                let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(version) = pkg.get("version").and_then(|v| v.as_str()) else {
                    continue;
                };
                let source_str = pkg.get("source").and_then(|v| v.as_str());
                let checksum = pkg
                    .get("checksum")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);

                let source = match source_str {
                    None => {
                        if workspace_member_names.contains(name) {
                            PackageSource::Workspace
                        } else {
                            PackageSource::LocalPath {
                                path: project.root.clone(),
                            }
                        }
                    }
                    Some(s) if s == CRATES_IO_INDEX || s == "sparse+https://index.crates.io/" => {
                        PackageSource::Registry(RegistryIdentity::public("https://crates.io"))
                    }
                    Some(s) if s.starts_with("registry+") || s.starts_with("sparse+") => {
                        PackageSource::Registry(RegistryIdentity::alternative(s))
                    }
                    Some(s) if s.starts_with("git+") => {
                        let stripped = s.trim_start_matches("git+");
                        let (url_part, rev) = match stripped.split_once('#') {
                            Some((u, r)) => (u.to_string(), Some(r.to_string())),
                            None => (stripped.to_string(), None),
                        };
                        PackageSource::Git(GitSource {
                            url: url_part,
                            reference: None,
                            revision: rev,
                        })
                    }
                    Some(_) => PackageSource::Unknown,
                };

                let comp_id = if source == PackageSource::Workspace {
                    ComponentId::new(format!("cargo:workspace:{name}"))
                } else {
                    let src_tag = source_str.unwrap_or("local");
                    ComponentId::new(format!("cargo:{name}@{version}:{src_tag}"))
                };

                let dep_refs: Vec<String> = pkg
                    .get("dependencies")
                    .and_then(|d| d.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();

                by_name
                    .entry(name.to_string())
                    .or_default()
                    .push((version.to_string(), comp_id.clone()));

                parsed_pkgs.push((
                    comp_id,
                    name.to_string(),
                    version.to_string(),
                    source,
                    checksum,
                    dep_refs,
                ));
            }

            // Build ResolvedComponent entries and DependencyEdge entries
            let mut workspace_direct_targets: BTreeSet<ComponentId> = BTreeSet::new();
            for (comp_id, name, version, source, checksum, dep_refs) in parsed_pkgs {
                let is_workspace = source == PackageSource::Workspace;
                let identity = PackageIdentity::new(eco.clone(), &name, Some(version), source);

                inventory.components.push(ResolvedComponent {
                    id: comp_id.clone(),
                    package: identity,
                    checksum,
                    licenses: Vec::new(),
                    direct: false,
                    workspace_member: if is_workspace { Some(name) } else { None },
                    install_path: None,
                    evidence: vec![lock_ev.clone()],
                });

                for dep_spec in dep_refs {
                    // Cargo.lock dependency format: "name" | "name version" | "name version (source)"
                    let mut parts = dep_spec.split_whitespace();
                    let Some(dep_name) = parts.next() else {
                        continue;
                    };
                    let dep_ver = parts.next();
                    if let Some(candidates) = by_name.get(dep_name) {
                        let target = if let Some(ver) = dep_ver {
                            candidates
                                .iter()
                                .find(|(v, _)| v == ver)
                                .or_else(|| candidates.first())
                        } else {
                            candidates.first()
                        };
                        if let Some((_, target_id)) = target {
                            if is_workspace {
                                workspace_direct_targets.insert(target_id.clone());
                            }
                            inventory.edges.push(DependencyEdge {
                                from: comp_id.clone(),
                                to: target_id.clone(),
                                scope: DependencyScope::Runtime,
                            });
                        }
                    }
                }
            }

            // Mark direct dependencies precisely via workspace member edges when available,
            // falling back to manifest name matching when Cargo.lock has no workspace entries.
            for comp in &mut inventory.components {
                if comp.package.source == PackageSource::Workspace {
                    continue;
                }
                comp.direct = if !workspace_direct_targets.is_empty() {
                    workspace_direct_targets.contains(&comp.id)
                } else {
                    direct_dep_names.contains(&comp.package.name)
                };
            }

            inventory.completeness = InventoryCompleteness::Resolved;
        }

        Ok(inventory)
    }
}

fn find_cargo_lock(project: &ProjectContext) -> Option<PathBuf> {
    let local = project.root.join("Cargo.lock");
    if local.exists() {
        return Some(local);
    }
    if let Some(ref ws_root) = project.roots.workspace_root {
        let ws_lock = ws_root.join("Cargo.lock");
        if ws_lock.exists() {
            return Some(ws_lock);
        }
    }
    None
}

fn parse_manifest_deps(
    doc: &toml::Value,
    owner: &ComponentId,
    eco: &EcosystemId,
    workspace_deps: Option<&toml::map::Map<String, toml::Value>>,
    ev: &crate::inspection::evidence::EvidenceId,
    declarations: &mut Vec<DependencyDeclaration>,
    direct_names: &mut BTreeSet<String>,
) {
    let sections = [
        ("dependencies", DependencyScope::Runtime, None),
        ("dev-dependencies", DependencyScope::Dev, None),
        ("build-dependencies", DependencyScope::Build, None),
    ];

    for (section, scope, platform) in sections {
        if let Some(table) = doc.get(section).and_then(|v| v.as_table()) {
            collect_dep_table(
                table,
                owner,
                eco,
                scope,
                platform,
                workspace_deps,
                ev,
                declarations,
                direct_names,
            );
        }
    }

    // Platform-specific `[target.<cfg>.dependencies]`
    if let Some(targets) = doc.get("target").and_then(|v| v.as_table()) {
        for (cfg, cfg_val) in targets {
            for (section, scope) in [
                ("dependencies", DependencyScope::Runtime),
                ("dev-dependencies", DependencyScope::Dev),
                ("build-dependencies", DependencyScope::Build),
            ] {
                if let Some(table) = cfg_val.get(section).and_then(|v| v.as_table()) {
                    collect_dep_table(
                        table,
                        owner,
                        eco,
                        scope,
                        Some(cfg.clone()),
                        workspace_deps,
                        ev,
                        declarations,
                        direct_names,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_dep_table(
    table: &toml::map::Map<String, toml::Value>,
    owner: &ComponentId,
    eco: &EcosystemId,
    default_scope: DependencyScope,
    platform: Option<String>,
    workspace_deps: Option<&toml::map::Map<String, toml::Value>>,
    ev: &crate::inspection::evidence::EvidenceId,
    declarations: &mut Vec<DependencyDeclaration>,
    direct_names: &mut BTreeSet<String>,
) {
    for (key, val) in table {
        let mut req: Option<String> = None;
        let mut features: Vec<String> = Vec::new();
        let mut scope = default_scope;
        let mut actual_name = key.clone();
        let mut alias_of: Option<String> = None;
        let mut source = PackageSource::Registry(RegistryIdentity::public("https://crates.io"));

        match val {
            toml::Value::String(s) => {
                req = Some(s.clone());
            }
            toml::Value::Table(t) => {
                if let Some(pkg) = t.get("package").and_then(|v| v.as_str()) {
                    alias_of = Some(pkg.to_string());
                    actual_name = pkg.to_string();
                }
                if t.get("optional").and_then(|v| v.as_bool()) == Some(true) {
                    scope = DependencyScope::Optional;
                }
                if let Some(feats) = t.get("features").and_then(|v| v.as_array()) {
                    features = feats
                        .iter()
                        .filter_map(|f| f.as_str().map(str::to_string))
                        .collect();
                }

                // Resolve workspace inheritance if `workspace = true`
                let effective_table = if t.get("workspace").and_then(|v| v.as_bool()) == Some(true)
                {
                    workspace_deps.and_then(|ws| ws.get(key))
                } else {
                    None
                };

                if let Some(ws_val) = effective_table {
                    match ws_val {
                        toml::Value::String(s) => req = Some(s.clone()),
                        toml::Value::Table(wt) => {
                            extract_source_and_req(wt, &mut req, &mut source);
                        }
                        _ => {}
                    }
                } else {
                    extract_source_and_req(t, &mut req, &mut source);
                }
            }
            _ => {}
        }

        direct_names.insert(actual_name.clone());
        let identity = PackageIdentity::new(eco.clone(), actual_name, None, source);
        declarations.push(DependencyDeclaration {
            owner: owner.clone(),
            package: identity,
            requirement: req,
            scope,
            platform: platform.clone(),
            features,
            alias_of,
            evidence: ev.clone(),
        });
    }
}

fn extract_source_and_req(
    t: &toml::map::Map<String, toml::Value>,
    req: &mut Option<String>,
    source: &mut PackageSource,
) {
    if let Some(v) = t.get("version").and_then(|v| v.as_str()) {
        *req = Some(v.to_string());
    }
    if let Some(path) = t.get("path").and_then(|v| v.as_str()) {
        *source = PackageSource::LocalPath {
            path: PathBuf::from(path),
        };
    } else if let Some(git) = t.get("git").and_then(|v| v.as_str()) {
        let reference = t
            .get("branch")
            .or_else(|| t.get("tag"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let revision = t
            .get("rev")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        *source = PackageSource::Git(GitSource {
            url: git.to_string(),
            reference,
            revision,
        });
    } else if let Some(reg) = t.get("registry").and_then(|v| v.as_str()) {
        *source = PackageSource::Registry(RegistryIdentity::alternative(reg));
    }
}

/// Checks if a Cargo.toml manifest is syntactically valid (used for quick validation).
pub fn validate_cargo_manifest(path: &Path) -> Result<(), String> {
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    toml::from_str::<toml::Value>(&raw)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
