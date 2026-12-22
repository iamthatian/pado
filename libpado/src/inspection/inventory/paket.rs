//! Native Paket dependency extractor (`paket.dependencies`, `paket.lock`).
//!
//! Emits NuGet packages under `EcosystemId::NUGET` so resolved Paket inventories
//! integrate cleanly with existing NuGet advisory and metadata providers.

use std::collections::BTreeSet;
use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, GitSource, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent,
    SupportLevel,
};

pub struct PaketExtractor;

impl InventoryExtractor for PaketExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "paket-native",
            name: "Paket (.NET paket.dependencies, paket.lock)",
            ecosystems: &["nuget"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("paket.lock") {
            SupportLevel::Full
        } else if project.entries.contains("paket.dependencies") {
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
        let eco = EcosystemId::new(EcosystemId::NUGET);
        let owner = ComponentId::new(format!("paket:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let mut direct_names: BTreeSet<String> = BTreeSet::new();
        let mut has_private_source = false;

        // 1. paket.dependencies
        let deps_path = project.root.join("paket.dependencies");
        if deps_path.is_file() {
            let raw = fs::read_to_string(&deps_path)
                .map_err(|e| format!("failed to read paket.dependencies: {e}"))?;
            let ev = evidence.add(EvidenceKind::Manifest { path: deps_path }, None);
            let mut scope = DependencyScope::Runtime;

            // First pass: inspect sources so private feeds never leak to public lookups
            for line in raw.lines() {
                let t = line.split("//").next().unwrap_or("").trim();
                if let Some(rest) = t.strip_prefix("source ") {
                    let src_url = rest.trim().trim_matches('"');
                    if !is_public_nuget_source(src_url) {
                        has_private_source = true;
                    }
                }
            }

            let default_source = if has_private_source {
                PackageSource::Unknown
            } else {
                PackageSource::Registry(RegistryIdentity::public(
                    "https://api.nuget.org/v3/index.json",
                ))
            };

            for line in raw.lines() {
                let t = line.split("//").next().unwrap_or("").trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if let Some(group) = t.strip_prefix("group ") {
                    let g = group.trim().to_ascii_lowercase();
                    scope = if matches!(g.as_str(), "test" | "tests" | "dev" | "build") {
                        DependencyScope::Dev
                    } else {
                        DependencyScope::Runtime
                    };
                    continue;
                }
                if let Some(rest) = t.strip_prefix("nuget ") {
                    let mut parts = rest.split_whitespace();
                    if let Some(name) = parts.next() {
                        let req = parts.collect::<Vec<_>>().join(" ");
                        direct_names.insert(name.to_ascii_lowercase());
                        inventory.declarations.push(DependencyDeclaration {
                            owner: owner.clone(),
                            package: PackageIdentity::new(
                                eco.clone(),
                                name,
                                None,
                                default_source.clone(),
                            ),
                            requirement: if req.is_empty() { None } else { Some(req) },
                            scope,
                            platform: None,
                            features: Vec::new(),
                            alias_of: None,
                            evidence: ev.clone(),
                        });
                    }
                } else if let Some(rest) = t.strip_prefix("github ") {
                    let mut parts = rest.split_whitespace();
                    if let Some(repo) = parts.next() {
                        let reference = parts.next().map(str::to_string);
                        let git_url = format!(
                            "https://github.com/{}",
                            repo.split(':').next().unwrap_or(repo)
                        );
                        inventory.declarations.push(DependencyDeclaration {
                            owner: owner.clone(),
                            package: PackageIdentity::new(
                                eco.clone(),
                                repo,
                                None,
                                PackageSource::Git(GitSource {
                                    url: git_url,
                                    reference: reference.clone(),
                                    revision: None,
                                }),
                            ),
                            requirement: reference,
                            scope,
                            platform: None,
                            features: Vec::new(),
                            alias_of: None,
                            evidence: ev.clone(),
                        });
                    }
                }
            }
        }

        // 2. paket.lock
        let lock_path = project.root.join("paket.lock");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read paket.lock: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: None,
                },
                None,
            );
            let mut in_nuget = false;
            let mut current_source = if has_private_source {
                PackageSource::Unknown
            } else {
                PackageSource::Registry(RegistryIdentity::public(
                    "https://api.nuget.org/v3/index.json",
                ))
            };
            let mut scope = DependencyScope::Runtime;
            let mut seen: BTreeSet<(String, String)> = BTreeSet::new();

            for line in raw.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed == "NUGET" {
                    in_nuget = true;
                    continue;
                }
                if trimmed.starts_with("GROUP ") {
                    in_nuget = false;
                    let g = trimmed
                        .trim_start_matches("GROUP ")
                        .trim()
                        .to_ascii_lowercase();
                    scope = if matches!(g.as_str(), "test" | "tests" | "dev" | "build") {
                        DependencyScope::Dev
                    } else {
                        DependencyScope::Runtime
                    };
                    continue;
                }
                if !line.starts_with(' ') && !line.starts_with('\t') {
                    in_nuget = false;
                    continue;
                }
                if !in_nuget {
                    continue;
                }
                let indent = line.len() - line.trim_start().len();
                if let Some(rest) = trimmed.strip_prefix("remote:") {
                    let remote = rest.trim();
                    current_source = if is_public_nuget_source(remote) {
                        PackageSource::Registry(RegistryIdentity::public(remote))
                    } else {
                        PackageSource::Registry(RegistryIdentity::alternative(remote))
                    };
                    continue;
                }
                // Direct/resolved entries sit at indent 4: `    Newtonsoft.Json (13.0.3)`
                // Transitive requirements sit deeper at indent >= 6.
                if indent == 4
                    && let Some((name, ver)) = parse_paket_lock_entry(trimmed)
                    && seen.insert((name.to_ascii_lowercase(), ver.clone()))
                {
                    let direct = direct_names.is_empty()
                        || direct_names.contains(&name.to_ascii_lowercase());
                    let comp_id = ComponentId::new(format!("nuget:{name}@{ver}"));
                    inventory.components.push(ResolvedComponent {
                        id: comp_id.clone(),
                        package: PackageIdentity::new(
                            eco.clone(),
                            &name,
                            Some(ver),
                            current_source.clone(),
                        ),
                        checksum: None,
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
                            scope,
                        });
                    }
                }
            }

            if !seen.is_empty() {
                inventory.completeness = InventoryCompleteness::Resolved;
            }
        }

        Ok(inventory)
    }
}

fn is_public_nuget_source(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if let Ok(parsed) = url::Url::parse(&lower)
        && let Some(host) = parsed.host_str()
    {
        return matches!(host, "api.nuget.org" | "www.nuget.org" | "nuget.org");
    }
    false
}

fn parse_paket_lock_entry(line: &str) -> Option<(String, String)> {
    let (name_part, rest) = line.split_once(" (")?;
    let name = name_part.trim();
    let version = rest.split(')').next()?.trim();
    if name.is_empty() || version.is_empty() || version.starts_with('>') || version.starts_with('<')
    {
        return None;
    }
    Some((name.to_string(), version.to_string()))
}
