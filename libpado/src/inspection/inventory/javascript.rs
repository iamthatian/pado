//! Native JavaScript/TypeScript dependency extractor for npm, pnpm, Yarn, and Bun.
//!
//! Preserves installation paths, aliases (`npm:pkg@ver`), peer/optional/dev scopes,
//! workspace links, and scoped package PURLs (`%40scope/name`).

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

pub struct JavaScriptExtractor;

impl InventoryExtractor for JavaScriptExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "js-native",
            name: "JavaScript/TypeScript (npm, pnpm, Yarn, Bun) native extractor",
            ecosystems: &["npm", "pnpm", "yarn", "bun"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        let has_manifest = project.entries.contains("package.json");
        let has_lock = project.entries.contains("package-lock.json")
            || project.entries.contains("npm-shrinkwrap.json")
            || project.entries.contains("pnpm-lock.yaml")
            || project.entries.contains("yarn.lock")
            || project.entries.contains("bun.lock");

        if has_manifest && has_lock {
            SupportLevel::Full
        } else if has_manifest || has_lock {
            SupportLevel::Partial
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
        let eco = if project.entries.contains("pnpm-lock.yaml") {
            EcosystemId::new(EcosystemId::PNPM)
        } else if project.entries.contains("yarn.lock") {
            EcosystemId::new(EcosystemId::YARN)
        } else if project.entries.contains("bun.lock") {
            EcosystemId::new(EcosystemId::BUN)
        } else {
            EcosystemId::new(EcosystemId::NPM)
        };

        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let mut direct_names: BTreeSet<String> = BTreeSet::new();
        let pkg_json_path = project.root.join("package.json");
        let mut root_owner = ComponentId::new(format!("npm:workspace:{}", project.name));

        if pkg_json_path.exists() {
            let ev = evidence.add(
                EvidenceKind::Manifest {
                    path: pkg_json_path.clone(),
                },
                None,
            );
            let raw = fs::read_to_string(&pkg_json_path)
                .map_err(|e| format!("failed to read package.json: {e}"))?;
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(doc) => {
                    if let Some(name) = doc.get("name").and_then(|v| v.as_str()) {
                        root_owner = ComponentId::new(format!("npm:workspace:{name}"));
                    }
                    parse_package_json_deps(
                        &doc,
                        &root_owner,
                        &eco,
                        &ev,
                        &mut inventory.declarations,
                        &mut direct_names,
                    );
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(pkg_json_path),
                        message: format!("invalid package.json: {e}"),
                        is_error: true,
                    });
                    inventory.completeness = InventoryCompleteness::Partial;
                    return Ok(inventory);
                }
            }
        }

        // 1. npm package-lock.json / npm-shrinkwrap.json
        let npm_lock = if project.entries.contains("npm-shrinkwrap.json") {
            Some(project.root.join("npm-shrinkwrap.json"))
        } else if project.entries.contains("package-lock.json") {
            Some(project.root.join("package-lock.json"))
        } else {
            None
        };

        if let Some(lock_path) = npm_lock {
            parse_npm_lockfile(
                &lock_path,
                &eco,
                &root_owner,
                &direct_names,
                evidence,
                &mut inventory,
            )?;
            return Ok(inventory);
        }

        // 2. pnpm-lock.yaml
        #[cfg(feature = "inventory")]
        if project.entries.contains("pnpm-lock.yaml") {
            let lock_path = project.root.join("pnpm-lock.yaml");
            let npmrc = read_npmrc_registries(&project.root);
            parse_pnpm_lockfile(
                &lock_path,
                &npmrc,
                &eco,
                &root_owner,
                &direct_names,
                evidence,
                &mut inventory,
            )?;
            return Ok(inventory);
        }

        // 3. yarn.lock
        if project.entries.contains("yarn.lock") {
            let lock_path = project.root.join("yarn.lock");
            parse_yarn_lockfile(
                &lock_path,
                &eco,
                &root_owner,
                &direct_names,
                evidence,
                &mut inventory,
            )?;
            return Ok(inventory);
        }

        // 4. bun.lock (JSONC text lockfile) or bun.lockb (binary lockfile)
        if project.entries.contains("bun.lock") {
            let lock_path = project.root.join("bun.lock");
            let npmrc = read_npmrc_registries(&project.root);
            parse_bun_lockfile(
                &lock_path,
                &npmrc,
                &eco,
                &root_owner,
                &direct_names,
                evidence,
                &mut inventory,
            )?;
            return Ok(inventory);
        } else if project.entries.contains("bun.lockb") {
            inventory.diagnostics.push(ExtractionDiagnostic {
                rule_id: "lockfile.unsupported_format".to_string(),
                path: Some(project.root.join("bun.lockb")),
                message: "Binary bun.lockb detected; migrate to text bun.lock (`bun install --save-text-lockfile`) for native inspection.".to_string(),
                is_error: false,
            });
            inventory.completeness = InventoryCompleteness::Partial;
        }

        Ok(inventory)
    }
}

fn parse_package_json_deps(
    doc: &serde_json::Value,
    owner: &ComponentId,
    eco: &EcosystemId,
    ev: &crate::inspection::evidence::EvidenceId,
    declarations: &mut Vec<DependencyDeclaration>,
    direct_names: &mut BTreeSet<String>,
) {
    let sections = [
        ("dependencies", DependencyScope::Runtime),
        ("devDependencies", DependencyScope::Dev),
        ("optionalDependencies", DependencyScope::Optional),
        ("peerDependencies", DependencyScope::Peer),
    ];

    for (key, scope) in sections {
        let Some(map) = doc.get(key).and_then(|v| v.as_object()) else {
            continue;
        };
        for (dep_name, ver_val) in map {
            let req = ver_val.as_str().map(str::to_string);
            let (actual_name, alias_of, effective_req, source) =
                classify_npm_spec(dep_name, req.as_deref());

            direct_names.insert(actual_name.clone());
            let identity = PackageIdentity::new(eco.clone(), actual_name, None, source);
            declarations.push(DependencyDeclaration {
                owner: owner.clone(),
                package: identity,
                requirement: effective_req,
                scope,
                platform: None,
                features: Vec::new(),
                alias_of,
                evidence: ev.clone(),
            });
        }
    }
}

fn classify_npm_spec(
    dep_name: &str,
    req: Option<&str>,
) -> (String, Option<String>, Option<String>, PackageSource) {
    let Some(spec) = req else {
        return (
            dep_name.to_string(),
            None,
            None,
            PackageSource::Registry(RegistryIdentity::public("https://registry.npmjs.org")),
        );
    };

    if let Some(rest) = spec.strip_prefix("npm:") {
        // Alias format: npm:@scope/pkg@^1.0.0 or npm:pkg@1.2.3
        let (target_name, target_ver) = split_npm_name_version(rest);
        return (
            target_name.to_string(),
            Some(dep_name.to_string()),
            target_ver.map(str::to_string),
            PackageSource::Registry(RegistryIdentity::public("https://registry.npmjs.org")),
        );
    }
    if spec.starts_with("workspace:") {
        return (
            dep_name.to_string(),
            None,
            Some(spec.to_string()),
            PackageSource::Workspace,
        );
    }
    if let Some(path) = spec
        .strip_prefix("file:")
        .or_else(|| spec.strip_prefix("link:"))
    {
        return (
            dep_name.to_string(),
            None,
            Some(spec.to_string()),
            PackageSource::LocalPath {
                path: PathBuf::from(path),
            },
        );
    }
    if spec.starts_with("git+") || spec.starts_with("github:") || spec.contains(".git") {
        return (
            dep_name.to_string(),
            None,
            Some(spec.to_string()),
            PackageSource::Git(GitSource {
                url: spec.to_string(),
                reference: None,
                revision: None,
            }),
        );
    }

    (
        dep_name.to_string(),
        None,
        Some(spec.to_string()),
        PackageSource::Registry(RegistryIdentity::public("https://registry.npmjs.org")),
    )
}

fn split_npm_name_version(spec: &str) -> (&str, Option<&str>) {
    if let Some(after_at) = spec.strip_prefix('@') {
        if let Some(idx) = after_at.find('@') {
            let split = idx + 1;
            return (&spec[..split], Some(&spec[split + 1..]));
        }
        return (spec, None);
    }
    match spec.split_once('@') {
        Some((n, v)) => (n, Some(v)),
        None => (spec, None),
    }
}

fn parse_npm_lockfile(
    lock_path: &PathBuf,
    eco: &EcosystemId,
    root_owner: &ComponentId,
    direct_names: &BTreeSet<String>,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) -> Result<(), String> {
    let raw = fs::read_to_string(lock_path)
        .map_err(|e| format!("failed to read {}: {e}", lock_path.display()))?;
    let doc: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            inventory.diagnostics.push(ExtractionDiagnostic {
                rule_id: "manifest.invalid".to_string(),
                path: Some(lock_path.clone()),
                message: format!("invalid package-lock.json: {e}"),
                is_error: true,
            });
            inventory.completeness = InventoryCompleteness::Partial;
            return Ok(());
        }
    };

    let lock_ver = doc
        .get("lockfileVersion")
        .and_then(|v| v.as_u64())
        .map(|v| v.to_string());
    let lock_ev = evidence.add(
        EvidenceKind::Lockfile {
            path: lock_path.clone(),
            format_version: lock_ver,
        },
        None,
    );

    // v2 / v3 `packages` table preserves exact installation paths
    if let Some(packages) = doc.get("packages").and_then(|v| v.as_object()) {
        for (install_key, entry) in packages {
            if install_key.is_empty() {
                continue; // root project itself
            }
            let version = entry
                .get("version")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let is_link = entry.get("link").and_then(|v| v.as_bool()).unwrap_or(false);
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| name_from_node_modules_path(install_key));

            let resolved_url = entry.get("resolved").and_then(|v| v.as_str());
            let source = if is_link {
                PackageSource::Workspace
            } else if let Some(url) = resolved_url {
                classify_npm_resolved_url(url)
            } else {
                PackageSource::Unknown
            };

            let checksum = entry
                .get("integrity")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let licenses: Vec<String> = entry
                .get("license")
                .and_then(|v| v.as_str())
                .map(|l| vec![l.to_string()])
                .unwrap_or_default();

            let comp_id = ComponentId::new(format!(
                "npm:{install_key}@{}",
                version.as_deref().unwrap_or("unknown")
            ));
            let is_top_level = !install_key
                .strip_prefix("node_modules/")
                .unwrap_or(install_key)
                .contains("node_modules/");
            let is_direct = is_top_level && direct_names.contains(&name);

            let identity = PackageIdentity::new(eco.clone(), &name, version, source);
            inventory.components.push(ResolvedComponent {
                id: comp_id.clone(),
                package: identity,
                checksum,
                licenses,
                direct: is_direct,
                workspace_member: if is_link { Some(name) } else { None },
                install_path: Some(PathBuf::from(install_key)),
                evidence: vec![lock_ev.clone()],
            });

            if is_direct {
                inventory.edges.push(DependencyEdge {
                    from: root_owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            }
        }
        inventory.completeness = InventoryCompleteness::Resolved;
        return Ok(());
    }

    // v1 fallback (`dependencies` object)
    if let Some(deps) = doc.get("dependencies").and_then(|v| v.as_object()) {
        for (name, entry) in deps {
            let version = entry
                .get("version")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let source = entry
                .get("resolved")
                .and_then(|v| v.as_str())
                .map(classify_npm_resolved_url)
                .unwrap_or(PackageSource::Unknown);
            let checksum = entry
                .get("integrity")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let comp_id = ComponentId::new(format!(
                "npm:{name}@{}",
                version.as_deref().unwrap_or("unknown")
            ));
            let is_direct = direct_names.contains(name);
            let identity = PackageIdentity::new(eco.clone(), name, version, source);
            inventory.components.push(ResolvedComponent {
                id: comp_id.clone(),
                package: identity,
                checksum,
                licenses: Vec::new(),
                direct: is_direct,
                workspace_member: None,
                install_path: Some(PathBuf::from(format!("node_modules/{name}"))),
                evidence: vec![lock_ev.clone()],
            });
            if is_direct {
                inventory.edges.push(DependencyEdge {
                    from: root_owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            }
        }
        inventory.completeness = InventoryCompleteness::Resolved;
    }

    Ok(())
}

fn name_from_node_modules_path(path: &str) -> String {
    if let Some(idx) = path.rfind("node_modules/") {
        path[idx + "node_modules/".len()..].to_string()
    } else {
        path.to_string()
    }
}

fn classify_npm_resolved_url(url: &str) -> PackageSource {
    if url.starts_with("https://registry.npmjs.org/")
        || url.starts_with("https://registry.yarnpkg.com/")
    {
        PackageSource::Registry(RegistryIdentity::public("https://registry.npmjs.org"))
    } else if url.starts_with("git+") || url.ends_with(".git") {
        PackageSource::Git(GitSource {
            url: url.to_string(),
            reference: None,
            revision: None,
        })
    } else if url.starts_with("file:") {
        PackageSource::LocalPath {
            path: PathBuf::from(url.trim_start_matches("file:")),
        }
    } else if url.starts_with("http://") || url.starts_with("https://") {
        PackageSource::Registry(RegistryIdentity::alternative(url))
    } else {
        PackageSource::Unknown
    }
}

#[derive(Debug, Default)]
struct NpmrcRegistries {
    default_registry: Option<String>,
    scoped_registries: BTreeMap<String, String>,
}

impl NpmrcRegistries {
    fn registry_for(&self, pkg_name: &str) -> Option<&str> {
        if let Some(scope) = pkg_name.split('/').next()
            && scope.starts_with('@')
            && let Some(url) = self.scoped_registries.get(scope)
        {
            return Some(url.as_str());
        }
        self.default_registry.as_deref()
    }
}

fn read_npmrc_registries(root: &Path) -> NpmrcRegistries {
    let mut cfg = NpmrcRegistries::default();
    let npmrc_path = root.join(".npmrc");
    let Ok(raw) = fs::read_to_string(npmrc_path) else {
        return cfg;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if val.is_empty() {
            continue;
        }
        if key == "registry" {
            cfg.default_registry = Some(val);
        } else if let Some(scope) = key.strip_suffix(":registry")
            && scope.starts_with('@')
        {
            cfg.scoped_registries.insert(scope.to_string(), val);
        }
    }
    cfg
}

fn is_public_npm_registry_url(url: &str) -> bool {
    let norm = url.trim().trim_end_matches('/');
    norm.eq_ignore_ascii_case("https://registry.npmjs.org")
        || norm.eq_ignore_ascii_case("https://registry.yarnpkg.com")
}

#[cfg(feature = "inventory")]
fn parse_pnpm_lockfile(
    lock_path: &PathBuf,
    npmrc: &NpmrcRegistries,
    eco: &EcosystemId,
    root_owner: &ComponentId,
    direct_names: &BTreeSet<String>,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) -> Result<(), String> {
    let raw =
        fs::read_to_string(lock_path).map_err(|e| format!("failed to read pnpm-lock.yaml: {e}"))?;
    let doc: serde_yaml_ng::Value = match serde_yaml_ng::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            inventory.diagnostics.push(ExtractionDiagnostic {
                rule_id: "manifest.invalid".to_string(),
                path: Some(lock_path.clone()),
                message: format!("invalid pnpm-lock.yaml: {e}"),
                is_error: true,
            });
            inventory.completeness = InventoryCompleteness::Partial;
            return Ok(());
        }
    };

    let lock_ver = doc.get("lockfileVersion").and_then(|v| {
        v.as_str()
            .map(str::to_string)
            .or_else(|| v.as_f64().map(|f| f.to_string()))
    });
    let lock_ev = evidence.add(
        EvidenceKind::Lockfile {
            path: lock_path.clone(),
            format_version: lock_ver,
        },
        None,
    );

    if let Some(packages) = doc.get("packages").and_then(|v| v.as_mapping()) {
        for (k, v) in packages {
            let Some(key_str) = k.as_str() else {
                continue;
            };
            // pnpm v6/v9 keys look like "/react@19.0.0" or "react@19.0.0(peer@1.0.0)" or "@types/node@22.0.0"
            let cleaned = key_str.trim_start_matches('/');
            let without_peers = cleaned.split('(').next().unwrap_or(cleaned);
            let (name, version) = split_npm_name_version(without_peers);
            let version = version.map(str::to_string);
            let resolution = v.get("resolution");
            let checksum = resolution
                .and_then(|r| r.get("integrity"))
                .and_then(|i| i.as_str())
                .map(str::to_string);
            let tarball = resolution
                .and_then(|r| r.get("tarball"))
                .and_then(|t| t.as_str());
            let res_type = resolution
                .and_then(|r| r.get("type"))
                .and_then(|t| t.as_str());
            let res_repo = resolution
                .and_then(|r| r.get("repo"))
                .and_then(|t| t.as_str());
            let res_dir = resolution
                .and_then(|r| r.get("directory"))
                .and_then(|t| t.as_str());

            // Require positive provenance evidence: inspect tarball, directory/git type, and .npmrc
            // before ever attributing a package to the public npm registry.
            let source = if let Some(tb) = tarball {
                classify_npm_resolved_url(tb)
            } else if res_type == Some("directory") || res_dir.is_some() {
                PackageSource::LocalPath {
                    path: PathBuf::from(res_dir.unwrap_or(".")),
                }
            } else if res_type == Some("git") || res_repo.is_some() {
                PackageSource::Git(GitSource {
                    url: res_repo.unwrap_or("").to_string(),
                    reference: None,
                    revision: resolution
                        .and_then(|r| r.get("commit"))
                        .and_then(|c| c.as_str())
                        .map(str::to_string),
                })
            } else if let Some(configured_reg) = npmrc.registry_for(name) {
                if is_public_npm_registry_url(configured_reg) && checksum.is_some() {
                    PackageSource::Registry(RegistryIdentity::public("https://registry.npmjs.org"))
                } else {
                    PackageSource::Registry(RegistryIdentity::alternative(configured_reg))
                }
            } else {
                // Without a resolved tarball URL or explicit public registry declaration,
                // do not assume public registry origin (protects private/scoped packages).
                PackageSource::Unknown
            };

            let comp_id = ComponentId::new(format!("pnpm:{cleaned}"));
            let is_direct = direct_names.contains(name);
            let identity = PackageIdentity::new(eco.clone(), name, version, source);
            inventory.components.push(ResolvedComponent {
                id: comp_id.clone(),
                package: identity,
                checksum,
                licenses: Vec::new(),
                direct: is_direct,
                workspace_member: None,
                install_path: None,
                evidence: vec![lock_ev.clone()],
            });
            if is_direct {
                inventory.edges.push(DependencyEdge {
                    from: root_owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            }
        }
        inventory.completeness = InventoryCompleteness::Resolved;
    }

    Ok(())
}

fn parse_yarn_lockfile(
    lock_path: &PathBuf,
    eco: &EcosystemId,
    root_owner: &ComponentId,
    direct_names: &BTreeSet<String>,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) -> Result<(), String> {
    let raw =
        fs::read_to_string(lock_path).map_err(|e| format!("failed to read yarn.lock: {e}"))?;
    let lock_ev = evidence.add(
        EvidenceKind::Lockfile {
            path: lock_path.clone(),
            format_version: Some(
                if raw.contains("__metadata:") {
                    "berry"
                } else {
                    "v1"
                }
                .to_string(),
            ),
        },
        None,
    );

    let mut current_name: Option<String> = None;
    let mut current_ver: Option<String> = None;
    let mut current_resolved: Option<String> = None;
    let mut current_integrity: Option<String> = None;
    let mut seen: BTreeSet<String> = BTreeSet::new();

    let flush = |name: &mut Option<String>,
                 ver: &mut Option<String>,
                 resolved: &mut Option<String>,
                 integrity: &mut Option<String>,
                 seen: &mut BTreeSet<String>,
                 inventory: &mut DependencyInventory| {
        if let (Some(n), Some(v)) = (name.take(), ver.take()) {
            let key = format!("{n}@{v}");
            if seen.insert(key.clone()) {
                let source = resolved
                    .take()
                    .as_deref()
                    .map(classify_npm_resolved_url)
                    .unwrap_or(PackageSource::Unknown);
                let comp_id = ComponentId::new(format!("yarn:{key}"));
                let is_direct = direct_names.contains(&n);
                let identity = PackageIdentity::new(eco.clone(), &n, Some(v), source);
                inventory.components.push(ResolvedComponent {
                    id: comp_id.clone(),
                    package: identity,
                    checksum: integrity.take(),
                    licenses: Vec::new(),
                    direct: is_direct,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![lock_ev.clone()],
                });
                if is_direct {
                    inventory.edges.push(DependencyEdge {
                        from: root_owner.clone(),
                        to: comp_id,
                        scope: DependencyScope::Runtime,
                    });
                }
            }
        }
        *resolved = None;
        *integrity = None;
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') && trimmed.ends_with(':') {
            flush(
                &mut current_name,
                &mut current_ver,
                &mut current_resolved,
                &mut current_integrity,
                &mut seen,
                inventory,
            );
            if trimmed == "__metadata:" {
                continue;
            }
            let first_spec = trimmed
                .trim_end_matches(':')
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"');
            // Strip Berry `@npm:` protocol marker if present
            let normalized = first_spec.replace("@npm:", "@");
            let (pkg_name, _) = split_npm_name_version(&normalized);
            if !pkg_name.is_empty() {
                current_name = Some(pkg_name.to_string());
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("version:")
            .or_else(|| trimmed.strip_prefix("version "))
        {
            current_ver = Some(rest.trim().trim_matches('"').to_string());
        } else if let Some(rest) = trimmed
            .strip_prefix("resolved:")
            .or_else(|| trimmed.strip_prefix("resolved "))
        {
            current_resolved = Some(rest.trim().trim_matches('"').to_string());
        } else if let Some(rest) = trimmed
            .strip_prefix("integrity:")
            .or_else(|| trimmed.strip_prefix("integrity "))
        {
            current_integrity = Some(rest.trim().trim_matches('"').to_string());
        }
    }

    flush(
        &mut current_name,
        &mut current_ver,
        &mut current_resolved,
        &mut current_integrity,
        &mut seen,
        inventory,
    );

    if !inventory.components.is_empty() {
        inventory.completeness = InventoryCompleteness::Resolved;
    }
    Ok(())
}

fn parse_bun_lockfile(
    lock_path: &PathBuf,
    npmrc: &NpmrcRegistries,
    eco: &EcosystemId,
    root_owner: &ComponentId,
    direct_names: &BTreeSet<String>,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) -> Result<(), String> {
    let raw = fs::read_to_string(lock_path).map_err(|e| format!("failed to read bun.lock: {e}"))?;
    let stripped = strip_trailing_commas(&raw);
    let doc: serde_json::Value = match serde_json::from_str(&stripped) {
        Ok(v) => v,
        Err(e) => {
            inventory.diagnostics.push(ExtractionDiagnostic {
                rule_id: "manifest.invalid".to_string(),
                path: Some(lock_path.clone()),
                message: format!("invalid bun.lock: {e}"),
                is_error: true,
            });
            inventory.completeness = InventoryCompleteness::Partial;
            return Ok(());
        }
    };

    let lock_ver = doc
        .get("lockfileVersion")
        .and_then(|v| v.as_u64())
        .map(|v| v.to_string());
    let lock_ev = evidence.add(
        EvidenceKind::Lockfile {
            path: lock_path.clone(),
            format_version: lock_ver,
        },
        None,
    );

    if let Some(packages) = doc.get("packages").and_then(|v| v.as_object()) {
        for (pkg_key, tuple) in packages {
            let Some(arr) = tuple.as_array() else {
                continue;
            };
            let Some(id_str) = arr.first().and_then(|v| v.as_str()) else {
                continue;
            };
            let (name, version) = split_npm_name_version(id_str);
            let explicit_reg = arr
                .get(1)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty());
            let checksum = arr.get(3).and_then(|v| v.as_str()).map(str::to_string);
            let source = if let Some(reg) = explicit_reg {
                classify_npm_resolved_url(reg)
            } else if let Some(configured_reg) = npmrc.registry_for(name) {
                if is_public_npm_registry_url(configured_reg) {
                    PackageSource::Registry(RegistryIdentity::public("https://registry.npmjs.org"))
                } else {
                    PackageSource::Registry(RegistryIdentity::alternative(configured_reg))
                }
            } else {
                PackageSource::Unknown
            };
            let comp_id = ComponentId::new(format!("bun:{pkg_key}:{id_str}"));
            let is_direct = direct_names.contains(name);
            let identity =
                PackageIdentity::new(eco.clone(), name, version.map(str::to_string), source);
            inventory.components.push(ResolvedComponent {
                id: comp_id.clone(),
                package: identity,
                checksum,
                licenses: Vec::new(),
                direct: is_direct,
                workspace_member: None,
                install_path: None,
                evidence: vec![lock_ev.clone()],
            });
            if is_direct {
                inventory.edges.push(DependencyEdge {
                    from: root_owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            }
        }
        inventory.completeness = InventoryCompleteness::Resolved;
    }

    Ok(())
}

/// Removes trailing commas before `}` or `]` so Bun's JSONC lockfile parses with `serde_json`.
fn strip_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escape = false;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && matches!(bytes[j] as char, '}' | ']') {
                i += 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}
