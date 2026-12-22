//! CycloneDX JSON and SPDX JSON SBOM import and export.
//!
//! Provides an ecosystem-agnostic escape hatch so any project with a bespoke
//! build system or external cataloger (e.g. Syft) can interoperate cleanly with Pado.

use std::fs;
use std::path::Path;

use crate::inspection::context::EcosystemId;
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyEdge, DependencyInventory, DependencyScope, InventoryCompleteness,
    PackageIdentity, PackageSource, PackageUrl, RegistryIdentity, ResolvedComponent,
};

/// Imports a CycloneDX JSON or SPDX JSON SBOM file into a canonical [`DependencyInventory`].
pub fn import_sbom_file(
    path: &Path,
    evidence: &mut EvidenceStore,
) -> Result<DependencyInventory, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("failed to read SBOM: {e}"))?;
    import_sbom_str(&raw, path, evidence)
}

/// Imports a CycloneDX JSON or SPDX JSON SBOM string into a canonical [`DependencyInventory`].
pub fn import_sbom_str(
    raw: &str,
    source_path: &Path,
    evidence: &mut EvidenceStore,
) -> Result<DependencyInventory, String> {
    let doc: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid SBOM JSON: {e}"))?;

    if doc.get("bomFormat").and_then(|v| v.as_str()) == Some("CycloneDX") {
        let ev = evidence.add(
            EvidenceKind::Sbom {
                path: source_path.to_path_buf(),
                format: "cyclonedx".to_string(),
            },
            None,
        );
        return parse_cyclonedx(&doc, &ev);
    }

    if doc.get("spdxVersion").is_some() {
        let ev = evidence.add(
            EvidenceKind::Sbom {
                path: source_path.to_path_buf(),
                format: "spdx".to_string(),
            },
            None,
        );
        return parse_spdx(&doc, &ev);
    }

    Err("unrecognized SBOM format: expected CycloneDX JSON (bomFormat=CycloneDX) or SPDX JSON (spdxVersion)".to_string())
}

fn parse_cyclonedx(
    doc: &serde_json::Value,
    ev: &crate::inspection::evidence::EvidenceId,
) -> Result<DependencyInventory, String> {
    let mut inventory = DependencyInventory {
        completeness: InventoryCompleteness::Resolved,
        ..Default::default()
    };

    if let Some(components) = doc.get("components").and_then(|v| v.as_array()) {
        for comp in components {
            let Some(name) = comp.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let version = comp
                .get("version")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let purl_str = comp.get("purl").and_then(|v| v.as_str());
            let eco = purl_str
                .and_then(ecosystem_from_purl)
                .unwrap_or_else(|| EcosystemId::new(EcosystemId::UNKNOWN));

            if !inventory.ecosystems.contains(&eco) {
                inventory.ecosystems.push(eco.clone());
            }

            let bom_ref = comp
                .get("bom-ref")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    format!(
                        "cdx:{}:{}@{}",
                        eco,
                        name,
                        version.as_deref().unwrap_or("unknown")
                    )
                });

            let licenses: Vec<String> = comp
                .get("licenses")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|entry| {
                            entry
                                .get("expression")
                                .and_then(|v| v.as_str())
                                .or_else(|| {
                                    entry
                                        .get("license")
                                        .and_then(|l| l.get("id").or_else(|| l.get("name")))
                                        .and_then(|v| v.as_str())
                                })
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();

            let mut identity = PackageIdentity::new(
                eco,
                name,
                version,
                if purl_str.is_some() {
                    PackageSource::Registry(RegistryIdentity::public("sbom"))
                } else {
                    PackageSource::Unknown
                },
            );
            if let Some(p) = purl_str.and_then(PackageUrl::parse) {
                identity.purl = Some(p);
            }

            inventory.components.push(ResolvedComponent {
                id: ComponentId::new(bom_ref),
                package: identity,
                checksum: None,
                licenses,
                direct: true,
                workspace_member: None,
                install_path: None,
                evidence: vec![ev.clone()],
            });
        }
    }

    if let Some(deps) = doc.get("dependencies").and_then(|v| v.as_array()) {
        for dep in deps {
            let Some(from) = dep.get("ref").and_then(|v| v.as_str()) else {
                continue;
            };
            if let Some(targets) = dep.get("dependsOn").and_then(|v| v.as_array()) {
                for to in targets.iter().filter_map(|v| v.as_str()) {
                    inventory.edges.push(DependencyEdge {
                        from: ComponentId::new(from),
                        to: ComponentId::new(to),
                        scope: DependencyScope::Runtime,
                    });
                }
            }
        }
    }

    Ok(inventory)
}

fn parse_spdx(
    doc: &serde_json::Value,
    ev: &crate::inspection::evidence::EvidenceId,
) -> Result<DependencyInventory, String> {
    let mut inventory = DependencyInventory {
        completeness: InventoryCompleteness::Resolved,
        ..Default::default()
    };

    if let Some(packages) = doc.get("packages").and_then(|v| v.as_array()) {
        for pkg in packages {
            let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let version = pkg
                .get("versionInfo")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let spdx_id = pkg
                .get("SPDXID")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("spdx:{name}"));

            let purl_str = pkg
                .get("externalRefs")
                .and_then(|v| v.as_array())
                .and_then(|refs| {
                    refs.iter().find_map(|r| {
                        if r.get("referenceType").and_then(|t| t.as_str()) == Some("purl") {
                            r.get("referenceLocator").and_then(|l| l.as_str())
                        } else {
                            None
                        }
                    })
                });

            let eco = purl_str
                .and_then(ecosystem_from_purl)
                .unwrap_or_else(|| EcosystemId::new(EcosystemId::UNKNOWN));
            if !inventory.ecosystems.contains(&eco) {
                inventory.ecosystems.push(eco.clone());
            }

            let mut licenses = Vec::new();
            for field in ["licenseConcluded", "licenseDeclared"] {
                if let Some(lic) = pkg.get(field).and_then(|v| v.as_str())
                    && !lic.eq_ignore_ascii_case("NOASSERTION")
                    && !lic.eq_ignore_ascii_case("NONE")
                {
                    licenses.push(lic.to_string());
                    break;
                }
            }

            let mut identity = PackageIdentity::new(eco, name, version, PackageSource::Unknown);
            if let Some(p) = purl_str.and_then(PackageUrl::parse) {
                identity.purl = Some(p);
            }

            inventory.components.push(ResolvedComponent {
                id: ComponentId::new(spdx_id),
                package: identity,
                checksum: None,
                licenses,
                direct: true,
                workspace_member: None,
                install_path: None,
                evidence: vec![ev.clone()],
            });
        }
    }

    Ok(inventory)
}

fn ecosystem_from_purl(purl: &str) -> Option<EcosystemId> {
    let rest = purl.strip_prefix("pkg:")?;
    let (ptype, _) = rest.split_once('/')?;
    Some(EcosystemId::new(ptype))
}

/// Exports a [`DependencyInventory`] as CycloneDX 1.5 JSON.
pub fn export_cyclonedx(project_name: &str, inventory: &DependencyInventory) -> serde_json::Value {
    let components: Vec<serde_json::Value> = inventory
        .components
        .iter()
        .map(|c| {
            let mut obj = serde_json::json!({
                "type": "library",
                "bom-ref": c.id.0,
                "name": c.package.name,
            });
            if let Some(ref v) = c.package.version {
                obj["version"] = serde_json::json!(v);
            }
            if let Some(ref p) = c.package.purl {
                obj["purl"] = serde_json::json!(p.as_str());
            }
            if !c.licenses.is_empty() {
                obj["licenses"] = serde_json::json!(
                    c.licenses
                        .iter()
                        .map(|l| serde_json::json!({ "expression": l }))
                        .collect::<Vec<_>>()
                );
            }
            obj
        })
        .collect();

    let mut dep_map: std::collections::BTreeMap<&str, Vec<&str>> =
        std::collections::BTreeMap::new();
    for edge in &inventory.edges {
        dep_map
            .entry(edge.from.0.as_str())
            .or_default()
            .push(edge.to.0.as_str());
    }
    let dependencies: Vec<serde_json::Value> = dep_map
        .into_iter()
        .map(|(from, targets)| {
            serde_json::json!({
                "ref": from,
                "dependsOn": targets,
            })
        })
        .collect();

    serde_json::json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "timestamp": chrono::Utc::now().to_rfc3339(),
            "component": {
                "type": "application",
                "name": project_name,
            }
        },
        "components": components,
        "dependencies": dependencies,
    })
}

/// Exports a [`DependencyInventory`] as SPDX 2.3 JSON.
pub fn export_spdx(project_name: &str, inventory: &DependencyInventory) -> serde_json::Value {
    let packages: Vec<serde_json::Value> = inventory
        .components
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let mut pkg = serde_json::json!({
                "SPDXID": format!("SPDXRef-Package-{}", idx + 1),
                "name": c.package.name,
                "downloadLocation": "NOASSERTION",
                "licenseDeclared": c.licenses.first().cloned().unwrap_or_else(|| "NOASSERTION".to_string()),
            });
            if let Some(ref v) = c.package.version {
                pkg["versionInfo"] = serde_json::json!(v);
            }
            if let Some(ref p) = c.package.purl {
                pkg["externalRefs"] = serde_json::json!([{
                    "referenceCategory": "PACKAGE-MANAGER",
                    "referenceType": "purl",
                    "referenceLocator": p.as_str(),
                }]);
            }
            pkg
        })
        .collect();

    serde_json::json!({
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": project_name,
        "creationInfo": {
            "created": chrono::Utc::now().to_rfc3339(),
            "creators": ["Tool: pado"],
        },
        "packages": packages,
    })
}
