//! Native Devbox dependency extractor (`devbox.json`, `devbox.lock`).
//!
//! Extracts declared development environment packages and resolved Nix/Devbox store hashes.

use std::collections::BTreeSet;
use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyEdge, DependencyInventory,
    DependencyScope, EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, ResolvedComponent,
    SupportLevel,
};

pub struct DevboxExtractor;

impl InventoryExtractor for DevboxExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "devbox-native",
            name: "Devbox (devbox.json, devbox.lock)",
            ecosystems: &["devbox"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("devbox.lock") {
            SupportLevel::Full
        } else if project.entries.contains("devbox.json") {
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
            dependency_graph: false,
            version_comparison: false,
            update_candidates: false,
            advisories: false,
            licensing: false,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::DEVBOX);
        let owner = ComponentId::new(format!("devbox:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let mut direct_names: BTreeSet<String> = BTreeSet::new();

        // 1. devbox.json
        let manifest_path = project.root.join("devbox.json");
        if manifest_path.is_file() {
            let raw = fs::read_to_string(&manifest_path)
                .map_err(|e| format!("failed to read devbox.json: {e}"))?;
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(doc) => {
                    let ev = evidence.add(
                        EvidenceKind::Manifest {
                            path: manifest_path,
                        },
                        None,
                    );
                    if let Some(packages) = doc.get("packages") {
                        if let Some(arr) = packages.as_array() {
                            for item in arr.iter().filter_map(|v| v.as_str()) {
                                let (name, req) = split_devbox_spec(item);
                                direct_names.insert(name.clone());
                                inventory.declarations.push(DependencyDeclaration {
                                    owner: owner.clone(),
                                    package: PackageIdentity::with_kind(
                                        ComponentKind::SystemPackage,
                                        eco.clone(),
                                        name,
                                        None,
                                        PackageSource::Unknown,
                                    ),
                                    requirement: req,
                                    scope: DependencyScope::Dev,
                                    platform: None,
                                    features: Vec::new(),
                                    alias_of: None,
                                    evidence: ev.clone(),
                                });
                            }
                        } else if let Some(map) = packages.as_object() {
                            for (name, val) in map {
                                let req = val.as_str().map(str::to_string).or_else(|| {
                                    val.get("version")
                                        .and_then(|v| v.as_str())
                                        .map(str::to_string)
                                });
                                direct_names.insert(name.clone());
                                inventory.declarations.push(DependencyDeclaration {
                                    owner: owner.clone(),
                                    package: PackageIdentity::with_kind(
                                        ComponentKind::SystemPackage,
                                        eco.clone(),
                                        name,
                                        None,
                                        PackageSource::Unknown,
                                    ),
                                    requirement: req,
                                    scope: DependencyScope::Dev,
                                    platform: None,
                                    features: Vec::new(),
                                    alias_of: None,
                                    evidence: ev.clone(),
                                });
                            }
                        }
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(manifest_path),
                        message: format!("invalid devbox.json: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        // 2. devbox.lock
        let lock_path = project.root.join("devbox.lock");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read devbox.lock: {e}"))?;
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(doc) => {
                    let ev = evidence.add(
                        EvidenceKind::Lockfile {
                            path: lock_path,
                            format_version: doc
                                .get("lockfile_version")
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                        },
                        None,
                    );
                    if let Some(packages) = doc.get("packages").and_then(|v| v.as_object()) {
                        for (spec, entry) in packages {
                            let (name, spec_ver) = split_devbox_spec(spec);
                            let version = entry
                                .get("version")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .or(spec_ver);
                            let checksum = entry
                                .get("store_path")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .or_else(|| {
                                    entry
                                        .get("systems")
                                        .and_then(|v| v.as_object())
                                        .and_then(|m| m.values().next())
                                        .and_then(|s| s.get("store_path"))
                                        .and_then(|v| v.as_str())
                                        .map(str::to_string)
                                });
                            let ver_label = version.as_deref().unwrap_or("unknown");
                            let comp_id = ComponentId::new(format!("devbox:{name}@{ver_label}"));
                            let direct = direct_names.is_empty() || direct_names.contains(&name);
                            inventory.components.push(ResolvedComponent {
                                id: comp_id.clone(),
                                package: PackageIdentity::with_kind(
                                    ComponentKind::SystemPackage,
                                    eco.clone(),
                                    &name,
                                    version,
                                    PackageSource::Unknown,
                                ),
                                checksum,
                                licenses: Vec::new(),
                                direct,
                                workspace_member: None,
                                install_path: None,
                                evidence: vec![ev.clone()],
                            });
                            if direct {
                                inventory.edges.push(DependencyEdge {
                                    from: owner.clone(),
                                    to: comp_id,
                                    scope: DependencyScope::Dev,
                                });
                            }
                        }
                        if !inventory.components.is_empty() {
                            inventory.completeness = InventoryCompleteness::Resolved;
                        }
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(lock_path),
                        message: format!("invalid devbox.lock: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        Ok(inventory)
    }
}

fn split_devbox_spec(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    match trimmed.rsplit_once('@') {
        Some((name, ver)) if !name.is_empty() && !ver.is_empty() => {
            (name.to_string(), Some(ver.to_string()))
        }
        _ => (trimmed.to_string(), None),
    }
}
