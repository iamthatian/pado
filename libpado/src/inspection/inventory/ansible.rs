//! Native Ansible Galaxy extractor (`requirements.yml`, `requirements.yaml`, `galaxy.yml`).
//!
//! Structurally validates `requirements.yml` for `roles:` / `collections:` mappings so
//! generic YAML files with the same name are ignored.

use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity,
    SupportLevel,
};

const REQ_FILES: &[&str] = &["requirements.yml", "requirements.yaml"];

pub struct AnsibleGalaxyExtractor;

impl InventoryExtractor for AnsibleGalaxyExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "ansible-galaxy-native",
            name: "Ansible Galaxy (requirements.yml, galaxy.yml)",
            ecosystems: &["ansible"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("galaxy.yml") {
            return SupportLevel::Partial;
        }
        for file in REQ_FILES {
            if project.entries.contains(file)
                && let Ok(raw) = fs::read_to_string(project.root.join(file))
                && let Ok(doc) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&raw)
                && is_ansible_requirements(&doc)
            {
                return SupportLevel::Partial;
            }
        }
        SupportLevel::None
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: true,
            resolved_inventory: false,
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
        let eco = EcosystemId::new(EcosystemId::ANSIBLE);
        let owner = ComponentId::new(format!("ansible:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        for file in REQ_FILES {
            let path = project.root.join(file);
            if !path.is_file() {
                continue;
            }
            let raw =
                fs::read_to_string(&path).map_err(|e| format!("failed to read {file}: {e}"))?;
            let doc: serde_yaml_ng::Value = match serde_yaml_ng::from_str(&raw) {
                Ok(v) => v,
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(path),
                        message: format!("invalid {file}: {e}"),
                        is_error: true,
                    });
                    continue;
                }
            };
            if !is_ansible_requirements(&doc) {
                continue;
            }
            let ev = evidence.add(EvidenceKind::Manifest { path }, None);

            for section in ["collections", "roles"] {
                if let Some(items) = doc.get(section).and_then(|v| v.as_sequence()) {
                    for item in items {
                        let (name, version, source_url, dep_type) = match item {
                            serde_yaml_ng::Value::String(s) => (s.clone(), None, None, None),
                            serde_yaml_ng::Value::Mapping(_) => {
                                let Some(n) = item.get("name").and_then(|v| v.as_str()) else {
                                    continue;
                                };
                                let v = item
                                    .get("version")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string);
                                let s = item
                                    .get("source")
                                    .or_else(|| item.get("src"))
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string);
                                let t = item
                                    .get("type")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string);
                                (n.to_string(), v, s, t)
                            }
                            _ => continue,
                        };
                        let source = classify_ansible_source(
                            source_url.as_deref(),
                            dep_type.as_deref(),
                            version.as_deref(),
                        );
                        inventory.declarations.push(DependencyDeclaration {
                            owner: owner.clone(),
                            package: PackageIdentity::new(eco.clone(), name, None, source),
                            requirement: version,
                            scope: DependencyScope::Runtime,
                            platform: None,
                            features: Vec::new(),
                            alias_of: None,
                            evidence: ev.clone(),
                        });
                    }
                }
            }
        }

        let galaxy_path = project.root.join("galaxy.yml");
        if galaxy_path.is_file() {
            let raw = fs::read_to_string(&galaxy_path)
                .map_err(|e| format!("failed to read galaxy.yml: {e}"))?;
            match serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&raw) {
                Ok(doc) => {
                    let ev = evidence.add(EvidenceKind::Manifest { path: galaxy_path }, None);
                    if let Some(deps) = doc.get("dependencies").and_then(|v| v.as_mapping()) {
                        for (k, v) in deps {
                            let Some(name) = k.as_str() else {
                                continue;
                            };
                            let req = v.as_str().map(str::to_string);
                            inventory.declarations.push(DependencyDeclaration {
                                owner: owner.clone(),
                                package: PackageIdentity::new(
                                    eco.clone(),
                                    name,
                                    None,
                                    PackageSource::Registry(RegistryIdentity::public(
                                        "https://galaxy.ansible.com",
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
                        path: Some(galaxy_path),
                        message: format!("invalid galaxy.yml: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        Ok(inventory)
    }
}

fn is_ansible_requirements(doc: &serde_yaml_ng::Value) -> bool {
    doc.get("collections")
        .and_then(|v| v.as_sequence())
        .is_some()
        || doc.get("roles").and_then(|v| v.as_sequence()).is_some()
}

fn classify_ansible_source(
    src: Option<&str>,
    dep_type: Option<&str>,
    version: Option<&str>,
) -> PackageSource {
    if dep_type.is_some_and(|t| t.eq_ignore_ascii_case("git")) {
        return match src {
            Some(url) => PackageSource::Git(GitSource {
                url: url.to_string(),
                reference: version.map(str::to_string),
                revision: None,
            }),
            None => PackageSource::Unknown,
        };
    }
    if let Some(url) = src {
        if url.starts_with("git+") || url.ends_with(".git") {
            return PackageSource::Git(GitSource {
                url: url.to_string(),
                reference: version.map(str::to_string),
                revision: None,
            });
        }
        if url.contains("galaxy.ansible.com") {
            return PackageSource::Registry(RegistryIdentity::public(url));
        }
        return PackageSource::Registry(RegistryIdentity::alternative(url));
    }
    PackageSource::Registry(RegistryIdentity::public("https://galaxy.ansible.com"))
}
