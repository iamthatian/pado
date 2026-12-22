//! Infrastructure, Nix, and system package extractors:
//! Terraform/OpenTofu (`.terraform.lock.hcl`, `*.tf`), Helm (`Chart.yaml`),
//! Nix (`flake.lock`), and Homebrew (`Brewfile`).

use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, GitSource, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent,
    SupportLevel,
};

pub struct TerraformExtractor;

impl InventoryExtractor for TerraformExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "terraform-native",
            name: "Terraform / OpenTofu (.terraform.lock.hcl)",
            ecosystems: &["terraform"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains(".terraform.lock.hcl") {
            SupportLevel::Full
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
        let eco = EcosystemId::new("terraform");
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let lock_path = project.root.join(".terraform.lock.hcl");
        if !lock_path.is_file() {
            return Ok(inventory);
        }
        let raw = fs::read_to_string(&lock_path)
            .map_err(|e| format!("failed to read .terraform.lock.hcl: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Lockfile {
                path: lock_path,
                format_version: None,
            },
            None,
        );

        let mut current_provider: Option<String> = None;
        for line in raw.lines() {
            let t = line.trim();
            if t.starts_with("provider \"") {
                if let Some(name) = t.split('"').nth(1) {
                    current_provider = Some(name.to_string());
                }
                continue;
            }
            if t == "}" {
                current_provider = None;
                continue;
            }
            if let Some(rest) = t.strip_prefix("version")
                && let Some(ref provider) = current_provider
                && let Some((_, val)) = rest.split_once('=')
            {
                let version = val.trim().trim_matches('"').to_string();
                let id = ComponentId::new(format!("terraform:{provider}@{version}"));
                inventory.components.push(ResolvedComponent {
                    id,
                    package: PackageIdentity::with_kind(
                        ComponentKind::InfrastructureProvider,
                        eco.clone(),
                        provider,
                        Some(version),
                        PackageSource::Registry(RegistryIdentity::public(
                            "https://registry.terraform.io",
                        )),
                    ),
                    checksum: None,
                    licenses: Vec::new(),
                    direct: true,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
            }
        }
        Ok(inventory)
    }
}

pub struct HelmExtractor;

impl InventoryExtractor for HelmExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "helm-native",
            name: "Helm chart dependencies (Chart.yaml)",
            ecosystems: &["helm"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("Chart.yaml") {
            SupportLevel::Partial
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: true,
            resolved_inventory: false,
            dependency_graph: false,
            version_comparison: true,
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
        let eco = EcosystemId::new("helm");
        let owner = ComponentId::new(format!("helm:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let path = project.root.join("Chart.yaml");
        if !path.is_file() {
            return Ok(inventory);
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read Chart.yaml: {e}"))?;
        let ev = evidence.add(EvidenceKind::Manifest { path }, None);

        let mut in_deps = false;
        let mut name: Option<String> = None;
        let mut version: Option<String> = None;
        let mut repo: Option<String> = None;

        let flush = |inv: &mut DependencyInventory,
                     name: &mut Option<String>,
                     ver: &mut Option<String>,
                     repo: &mut Option<String>| {
            if let Some(n) = name.take() {
                let v = ver.take();
                let r = repo.take();
                let source = match r {
                    Some(url) => PackageSource::Registry(RegistryIdentity::alternative(url)),
                    None => PackageSource::Unknown,
                };
                inv.declarations.push(DependencyDeclaration {
                    owner: owner.clone(),
                    package: PackageIdentity::with_kind(
                        ComponentKind::HelmChart,
                        eco.clone(),
                        n,
                        None,
                        source,
                    ),
                    requirement: v,
                    scope: DependencyScope::Runtime,
                    platform: None,
                    features: Vec::new(),
                    alias_of: None,
                    evidence: ev.clone(),
                });
            }
        };

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed == "dependencies:" {
                in_deps = true;
                continue;
            }
            if !in_deps {
                continue;
            }
            if !line.starts_with(' ') && !line.starts_with('-') && !trimmed.is_empty() {
                break;
            }
            let cleaned = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim();
            if cleaned.starts_with("name:") {
                flush(&mut inventory, &mut name, &mut version, &mut repo);
                name = Some(
                    cleaned
                        .trim_start_matches("name:")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'')
                        .to_string(),
                );
            } else if let Some(rest) = cleaned.strip_prefix("version:") {
                version = Some(rest.trim().trim_matches('"').trim_matches('\'').to_string());
            } else if let Some(rest) = cleaned.strip_prefix("repository:") {
                repo = Some(rest.trim().trim_matches('"').trim_matches('\'').to_string());
            }
        }
        flush(&mut inventory, &mut name, &mut version, &mut repo);
        Ok(inventory)
    }
}

pub struct NixExtractor;

impl InventoryExtractor for NixExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "nix-native",
            name: "Nix flakes (flake.lock)",
            ecosystems: &["nix"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("flake.lock") {
            SupportLevel::Full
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
        let eco = EcosystemId::new("nix");
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let path = project.root.join("flake.lock");
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read flake.lock: {e}"))?;
        let doc: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| format!("invalid flake.lock: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Lockfile {
                path,
                format_version: doc
                    .get("version")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.to_string()),
            },
            None,
        );

        if let Some(nodes) = doc.get("nodes").and_then(|v| v.as_object()) {
            for (name, node) in nodes {
                if name == "root" {
                    continue;
                }
                let Some(locked) = node.get("locked") else {
                    continue;
                };
                let rev = locked
                    .get("rev")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let nar_hash = locked
                    .get("narHash")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let url = match locked.get("type").and_then(|v| v.as_str()) {
                    Some("github") => {
                        let o = locked.get("owner").and_then(|v| v.as_str()).unwrap_or("");
                        let r = locked.get("repo").and_then(|v| v.as_str()).unwrap_or("");
                        format!("https://github.com/{o}/{r}")
                    }
                    _ => locked
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                };
                let id = ComponentId::new(format!(
                    "nix:{name}@{}",
                    rev.as_deref().unwrap_or("unknown")
                ));
                inventory.components.push(ResolvedComponent {
                    id,
                    package: PackageIdentity::with_kind(
                        ComponentKind::GitRepository,
                        eco.clone(),
                        name,
                        rev.clone(),
                        PackageSource::Git(GitSource {
                            url,
                            reference: None,
                            revision: rev,
                        }),
                    ),
                    checksum: nar_hash,
                    licenses: Vec::new(),
                    direct: false,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
            }
        }
        Ok(inventory)
    }
}

pub struct HomebrewExtractor;

impl InventoryExtractor for HomebrewExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "homebrew-native",
            name: "Homebrew (Brewfile)",
            ecosystems: &["homebrew"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("Brewfile") {
            SupportLevel::Partial
        } else {
            SupportLevel::None
        }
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
        let eco = EcosystemId::new("homebrew");
        let owner = ComponentId::new(format!("homebrew:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let path = project.root.join("Brewfile");
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read Brewfile: {e}"))?;
        let ev = evidence.add(EvidenceKind::Manifest { path }, None);

        for line in raw.lines() {
            let t = line.trim();
            if t.starts_with('#') {
                continue;
            }
            if t.starts_with("brew ") || t.starts_with("cask ") {
                if let Some(name) = t.split('"').nth(1).or_else(|| t.split('\'').nth(1)) {
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: PackageIdentity::with_kind(
                            ComponentKind::SystemPackage,
                            eco.clone(),
                            name,
                            None,
                            PackageSource::Registry(RegistryIdentity::public(
                                "https://formulae.brew.sh",
                            )),
                        ),
                        requirement: None,
                        scope: DependencyScope::Runtime,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev.clone(),
                    });
                }
            }
        }
        Ok(inventory)
    }
}
