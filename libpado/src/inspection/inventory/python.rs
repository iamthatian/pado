//! Native Python dependency extractor (`pyproject.toml`, `uv.lock`, `poetry.lock`,
//! `Pipfile.lock`, and `requirements.txt`).
//!
//! Distinguishes version requirements from resolved versions and preserves platform markers.

use std::collections::BTreeSet;
use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent,
    SupportLevel,
};

pub struct PythonExtractor;

impl InventoryExtractor for PythonExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "python-native",
            name: "Python (pyproject.toml, uv.lock, poetry.lock, Pipfile.lock, requirements.txt)",
            ecosystems: &["pypi"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        let has_lock = project.entries.contains("uv.lock")
            || project.entries.contains("poetry.lock")
            || project.entries.contains("Pipfile.lock")
            || project.entries.contains("pylock.toml");
        let has_manifest = project.entries.contains("pyproject.toml")
            || project.entries.contains("requirements.txt")
            || project.entries.contains("pixi.toml")
            || project.entries.contains("environment.yml")
            || project.entries.contains("environment.yaml");

        if has_lock {
            SupportLevel::Full
        } else if has_manifest {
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
        let eco = EcosystemId::new(EcosystemId::PYPI);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let mut direct_names: BTreeSet<String> = BTreeSet::new();
        let owner = ComponentId::new(format!("pypi:workspace:{}", project.name));

        // 1. pyproject.toml declarations
        let pyproject_path = project.root.join("pyproject.toml");
        if pyproject_path.exists() {
            let ev = evidence.add(
                EvidenceKind::Manifest {
                    path: pyproject_path.clone(),
                },
                None,
            );
            let raw = fs::read_to_string(&pyproject_path)
                .map_err(|e| format!("failed to read pyproject.toml: {e}"))?;
            match toml::from_str::<toml::Value>(&raw) {
                Ok(doc) => {
                    // PEP 621 `[project].dependencies`
                    if let Some(deps) = doc
                        .get("project")
                        .and_then(|p| p.get("dependencies"))
                        .and_then(|d| d.as_array())
                    {
                        for item in deps.iter().filter_map(|v| v.as_str()) {
                            if let Some(decl) = parse_pep508_requirement(
                                item,
                                &owner,
                                &eco,
                                DependencyScope::Runtime,
                                &ev,
                            ) {
                                direct_names.insert(normalize_pypi_name(&decl.package.name));
                                inventory.declarations.push(decl);
                            }
                        }
                    }
                    // PEP 621 `[project.optional-dependencies]`
                    if let Some(opt_table) = doc
                        .get("project")
                        .and_then(|p| p.get("optional-dependencies"))
                        .and_then(|d| d.as_table())
                    {
                        for (_group, arr) in opt_table {
                            if let Some(items) = arr.as_array() {
                                for item in items.iter().filter_map(|v| v.as_str()) {
                                    if let Some(decl) = parse_pep508_requirement(
                                        item,
                                        &owner,
                                        &eco,
                                        DependencyScope::Optional,
                                        &ev,
                                    ) {
                                        direct_names
                                            .insert(normalize_pypi_name(&decl.package.name));
                                        inventory.declarations.push(decl);
                                    }
                                }
                            }
                        }
                    }
                    // Poetry `[tool.poetry.dependencies]`
                    if let Some(poetry_deps) = doc
                        .get("tool")
                        .and_then(|t| t.get("poetry"))
                        .and_then(|p| p.get("dependencies"))
                        .and_then(|d| d.as_table())
                    {
                        for (name, val) in poetry_deps {
                            if name.eq_ignore_ascii_case("python") {
                                continue;
                            }
                            let req = val.as_str().map(str::to_string).or_else(|| {
                                val.get("version")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string)
                            });
                            direct_names.insert(normalize_pypi_name(name));
                            inventory.declarations.push(DependencyDeclaration {
                                owner: owner.clone(),
                                package: PackageIdentity::new(
                                    eco.clone(),
                                    name,
                                    None,
                                    PackageSource::Registry(RegistryIdentity::public(
                                        "https://pypi.org",
                                    )),
                                ),
                                requirement: req,
                                scope: DependencyScope::Runtime,
                                platform: None,
                                features: Vec::new(),
                                alias_of: None,
                                evidence: ev.clone(),
                            });
                        }
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(pyproject_path),
                        message: format!("invalid pyproject.toml: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        // 2. requirements.txt
        let req_path = project.root.join("requirements.txt");
        if req_path.exists() {
            let ev = evidence.add(
                EvidenceKind::Manifest {
                    path: req_path.clone(),
                },
                None,
            );
            let raw = fs::read_to_string(&req_path)
                .map_err(|e| format!("failed to read requirements.txt: {e}"))?;
            let mut all_pinned = true;
            let mut count = 0usize;
            for line in raw.lines() {
                let trimmed = line.split('#').next().unwrap_or("").trim();
                if trimmed.is_empty() || trimmed.starts_with('-') {
                    continue;
                }
                if let Some(decl) =
                    parse_pep508_requirement(trimmed, &owner, &eco, DependencyScope::Runtime, &ev)
                {
                    count += 1;
                    let norm_name = normalize_pypi_name(&decl.package.name);
                    direct_names.insert(norm_name);
                    // Only treat exact `==` pins as resolved components
                    if let Some(pinned) = decl
                        .requirement
                        .as_deref()
                        .and_then(|r| r.strip_prefix("=="))
                        .map(str::trim)
                        .filter(|v| !v.is_empty() && !v.contains(','))
                    {
                        let comp_id =
                            ComponentId::new(format!("pypi:{}@{pinned}", decl.package.name));
                        inventory.components.push(ResolvedComponent {
                            id: comp_id.clone(),
                            package: PackageIdentity::new(
                                eco.clone(),
                                &decl.package.name,
                                Some(pinned.to_string()),
                                decl.package.source.clone(),
                            ),
                            checksum: None,
                            licenses: Vec::new(),
                            direct: true,
                            workspace_member: None,
                            install_path: None,
                            evidence: vec![ev.clone()],
                        });
                        inventory.edges.push(DependencyEdge {
                            from: owner.clone(),
                            to: comp_id,
                            scope: DependencyScope::Runtime,
                        });
                    } else {
                        all_pinned = false;
                    }
                    inventory.declarations.push(decl);
                }
            }
            if count > 0
                && all_pinned
                && !project.entries.contains("uv.lock")
                && !project.entries.contains("poetry.lock")
            {
                inventory.completeness = InventoryCompleteness::Resolved;
            }
        }

        // 3. pylock.toml (PEP 751 standardized lockfile)
        let pylock_path = project.root.join("pylock.toml");
        if pylock_path.is_file()
            && let Ok(raw) = fs::read_to_string(&pylock_path)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
            && let Some(packages) = doc.get("packages").and_then(|v| v.as_array())
        {
            let lock_ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: pylock_path,
                    format_version: doc
                        .get("lock-version")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                },
                None,
            );
            inventory.components.clear();
            inventory.edges.clear();
            for pkg in packages {
                let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let version = pkg
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let is_direct = direct_names.contains(&normalize_pypi_name(name));
                let ver_label = version.as_deref().unwrap_or("unknown");
                let comp_id = ComponentId::new(format!("pypi:{name}@{ver_label}"));
                let identity = PackageIdentity::new(
                    eco.clone(),
                    name,
                    version,
                    PackageSource::Registry(RegistryIdentity::public("https://pypi.org")),
                );
                inventory.components.push(ResolvedComponent {
                    id: comp_id.clone(),
                    package: identity,
                    checksum: None,
                    licenses: Vec::new(),
                    direct: is_direct,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![lock_ev.clone()],
                });
                if is_direct {
                    inventory.edges.push(DependencyEdge {
                        from: owner.clone(),
                        to: comp_id,
                        scope: DependencyScope::Runtime,
                    });
                }
            }
            inventory.completeness = InventoryCompleteness::Resolved;
        }

        // 4. uv.lock or poetry.lock (both TOML `[[package]]`)
        for lock_name in ["uv.lock", "poetry.lock"] {
            let lock_path = project.root.join(lock_name);
            if !lock_path.exists() {
                continue;
            }
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read {lock_name}: {e}"))?;
            let doc: toml::Value = match toml::from_str(&raw) {
                Ok(v) => v,
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(lock_path),
                        message: format!("invalid {lock_name}: {e}"),
                        is_error: true,
                    });
                    continue;
                }
            };
            let lock_ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: doc
                        .get("version")
                        .and_then(|v| v.as_integer())
                        .map(|v| v.to_string()),
                },
                None,
            );

            if let Some(packages) = doc.get("package").and_then(|v| v.as_array()) {
                // Replace any requirements.txt pinned approximations with authoritative lockfile
                inventory.components.clear();
                inventory.edges.clear();

                for pkg in packages {
                    let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let version = pkg
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let source = classify_python_lock_source(pkg);
                    let comp_id = ComponentId::new(format!(
                        "pypi:{name}@{}",
                        version.as_deref().unwrap_or("unknown")
                    ));
                    let is_direct = direct_names.contains(&normalize_pypi_name(name));
                    let identity = PackageIdentity::new(eco.clone(), name, version, source);
                    inventory.components.push(ResolvedComponent {
                        id: comp_id.clone(),
                        package: identity,
                        checksum: None,
                        licenses: Vec::new(),
                        direct: is_direct,
                        workspace_member: None,
                        install_path: None,
                        evidence: vec![lock_ev.clone()],
                    });
                    if is_direct {
                        inventory.edges.push(DependencyEdge {
                            from: owner.clone(),
                            to: comp_id,
                            scope: DependencyScope::Runtime,
                        });
                    }
                }
                inventory.completeness = InventoryCompleteness::Resolved;
                return Ok(inventory);
            }
        }

        // 4. Pipfile.lock (JSON)
        let pipfile_lock = project.root.join("Pipfile.lock");
        if pipfile_lock.exists() {
            let raw = fs::read_to_string(&pipfile_lock)
                .map_err(|e| format!("failed to read Pipfile.lock: {e}"))?;
            if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw) {
                let lock_ev = evidence.add(
                    EvidenceKind::Lockfile {
                        path: pipfile_lock,
                        format_version: None,
                    },
                    None,
                );
                for (section, scope) in [
                    ("default", DependencyScope::Runtime),
                    ("develop", DependencyScope::Dev),
                ] {
                    if let Some(map) = doc.get(section).and_then(|v| v.as_object()) {
                        for (name, val) in map {
                            let ver = val
                                .get("version")
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim_start_matches("==").to_string());
                            let comp_id = ComponentId::new(format!(
                                "pypi:{name}@{}",
                                ver.as_deref().unwrap_or("unknown")
                            ));
                            let identity = PackageIdentity::new(
                                eco.clone(),
                                name,
                                ver,
                                PackageSource::Registry(RegistryIdentity::public(
                                    "https://pypi.org",
                                )),
                            );
                            inventory.components.push(ResolvedComponent {
                                id: comp_id.clone(),
                                package: identity,
                                checksum: None,
                                licenses: Vec::new(),
                                direct: direct_names.contains(&normalize_pypi_name(name)),
                                workspace_member: None,
                                install_path: None,
                                evidence: vec![lock_ev.clone()],
                            });
                            inventory.edges.push(DependencyEdge {
                                from: owner.clone(),
                                to: comp_id,
                                scope,
                            });
                        }
                    }
                }
                inventory.completeness = InventoryCompleteness::Resolved;
            }
        }

        Ok(inventory)
    }
}

fn classify_python_lock_source(pkg: &toml::Value) -> PackageSource {
    if let Some(src) = pkg.get("source").and_then(|v| v.as_table()) {
        if src.get("editable").is_some() || src.get("virtual").is_some() {
            return PackageSource::Workspace;
        }
        if let Some(reg) = src.get("registry").and_then(|v| v.as_str()) {
            if reg.contains("pypi.org") {
                return PackageSource::Registry(RegistryIdentity::public(reg));
            }
            return PackageSource::Registry(RegistryIdentity::alternative(reg));
        }
        if let Some(git) = src.get("git").and_then(|v| v.as_str()) {
            return PackageSource::Git(crate::inspection::inventory::GitSource {
                url: git.to_string(),
                reference: None,
                revision: None,
            });
        }
    }
    PackageSource::Registry(RegistryIdentity::public("https://pypi.org"))
}

fn normalize_pypi_name(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace(['_', '.'], "-")
}

/// Parses a PEP 508 requirement string (e.g. `requests[security]>=2.31; python_version >= "3.10"`).
fn parse_pep508_requirement(
    raw: &str,
    owner: &ComponentId,
    eco: &EcosystemId,
    scope: DependencyScope,
    ev: &crate::inspection::evidence::EvidenceId,
) -> Option<DependencyDeclaration> {
    let (spec_part, marker) = match raw.split_once(';') {
        Some((s, m)) => (s.trim(), Some(m.trim().to_string())),
        None => (raw.trim(), None),
    };
    if spec_part.is_empty() {
        return None;
    }

    // Split name[extras] from version specifier
    let mut name_end = spec_part.len();
    for (idx, ch) in spec_part.char_indices() {
        if matches!(ch, '=' | '<' | '>' | '!' | '~' | '[' | ' ' | '@') {
            name_end = idx;
            break;
        }
    }
    let name = spec_part[..name_end].trim();
    if name.is_empty() {
        return None;
    }

    let rest = spec_part[name_end..].trim();
    let (features, req_str) = if let Some(after_open) = rest.strip_prefix('[') {
        if let Some((inside, after_close)) = after_open.split_once(']') {
            let feats = inside
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            (feats, after_close.trim())
        } else {
            (Vec::new(), rest)
        }
    } else {
        (Vec::new(), rest)
    };

    let requirement = if req_str.is_empty() {
        None
    } else {
        Some(req_str.to_string())
    };

    Some(DependencyDeclaration {
        owner: owner.clone(),
        package: PackageIdentity::new(
            eco.clone(),
            name,
            None,
            PackageSource::Registry(RegistryIdentity::public("https://pypi.org")),
        ),
        requirement,
        scope,
        platform: marker,
        features,
        alias_of: None,
        evidence: ev.clone(),
    })
}
