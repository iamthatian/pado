//! Native Swift Package Manager (`Package.swift` + `Package.resolved`) extractor.
//!
//! Preserves Git repository URLs and revisions from `Package.resolved` v1/v2/v3.

use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyEdge, DependencyInventory, DependencyScope, EcosystemCapabilities,
    ExtractionDiagnostic, ExtractorDescriptor, GitSource, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, ResolvedComponent, SupportLevel,
};

pub struct SwiftExtractor;

impl InventoryExtractor for SwiftExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "swift-native",
            name: "SwiftPM Package.swift / Package.resolved extractor",
            ecosystems: &["swift"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if find_package_resolved(&project.root).is_some() {
            SupportLevel::Full
        } else if project.entries.contains("Package.swift") {
            SupportLevel::Partial
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: false,
            resolved_inventory: true,
            dependency_graph: false,
            version_comparison: true,
            update_candidates: false,
            advisories: true,
            licensing: false,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::SWIFT);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let owner = ComponentId::new(format!("swift:workspace:{}", project.name));
        let resolved_path = find_package_resolved(&project.root);

        if let Some(resolved_path) = resolved_path {
            let raw = fs::read_to_string(&resolved_path)
                .map_err(|e| format!("failed to read Package.resolved: {e}"))?;
            let doc: serde_json::Value = match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(resolved_path),
                        message: format!("invalid Package.resolved: {e}"),
                        is_error: true,
                    });
                    inventory.completeness = InventoryCompleteness::Partial;
                    return Ok(inventory);
                }
            };

            let format_version = doc
                .get("version")
                .and_then(|v| v.as_u64())
                .map(|v| v.to_string());
            let lock_ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: resolved_path.clone(),
                    format_version,
                },
                None,
            );

            // v2/v3 have top-level `pins`; v1 has `object.pins`
            let pins = doc
                .get("pins")
                .or_else(|| doc.get("object").and_then(|o| o.get("pins")))
                .and_then(|p| p.as_array())
                .cloned()
                .unwrap_or_default();

            for pin in pins {
                let name = pin
                    .get("identity")
                    .or_else(|| pin.get("package"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                let url = pin
                    .get("location")
                    .or_else(|| pin.get("repositoryURL"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let state = pin.get("state");
                let version = state
                    .and_then(|s| s.get("version"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let revision = state
                    .and_then(|s| s.get("revision"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let branch = state
                    .and_then(|s| s.get("branch"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);

                let source = PackageSource::Git(GitSource {
                    url: url.to_string(),
                    reference: branch,
                    revision: revision.clone(),
                });

                if version.is_none() && revision.is_some() {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "swift.revision_pin".to_string(),
                        path: Some(resolved_path.clone()),
                        message: format!(
                            "Swift package '{name}' is pinned by Git revision/branch without a semantic version"
                        ),
                        is_error: false,
                    });
                }

                let ver_label = version
                    .as_deref()
                    .or(revision.as_deref())
                    .unwrap_or("unknown");
                let comp_id = ComponentId::new(format!("swift:{name}@{ver_label}"));
                let identity = PackageIdentity::new(eco.clone(), name, version, source);

                inventory.components.push(ResolvedComponent {
                    id: comp_id.clone(),
                    package: identity,
                    checksum: revision,
                    licenses: Vec::new(),
                    direct: true,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![lock_ev.clone()],
                });
                inventory.edges.push(DependencyEdge {
                    from: owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            }

            inventory.completeness = InventoryCompleteness::Resolved;
        }

        Ok(inventory)
    }
}

fn find_package_resolved(root: &std::path::Path) -> Option<std::path::PathBuf> {
    let direct = root.join("Package.resolved");
    if direct.is_file() {
        return Some(direct);
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("xcworkspace") {
                let candidate = p.join("xcshareddata/swiftpm/Package.resolved");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            if p.extension().and_then(|e| e.to_str()) == Some("xcodeproj") {
                let candidate = p.join("project.xcworkspace/xcshareddata/swiftpm/Package.resolved");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}
