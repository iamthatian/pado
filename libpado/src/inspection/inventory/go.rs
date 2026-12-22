//! Native Go (`go.mod`, `go.work`) dependency extractor.
//!
//! Deliberately does NOT treat `go.sum` as a lockfile because `go.sum` contains
//! historical checksums for modules that may not be selected by the build graph.

use std::fs;
use std::path::PathBuf;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, InventoryCompleteness, InventoryExtractor,
    PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent, SupportLevel,
};

pub struct GoExtractor;

impl InventoryExtractor for GoExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "go-native",
            name: "Go native go.mod / go.work extractor",
            ecosystems: &["go"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("go.mod") {
            SupportLevel::Full
        } else if project.entries.contains("go.work") {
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
        let eco = EcosystemId::new(EcosystemId::GO);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let go_mod_path = project.root.join("go.mod");
        if !go_mod_path.exists() {
            inventory.completeness = InventoryCompleteness::Partial;
            return Ok(inventory);
        }

        let raw = fs::read_to_string(&go_mod_path)
            .map_err(|e| format!("failed to read go.mod: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Manifest {
                path: go_mod_path,
            },
            None,
        );

        let mut module_name = project.name.clone();
        let mut in_require_block = false;
        let mut in_replace_block = false;
        let mut in_exclude_block = false;
        let mut local_replaces: Vec<(String, String)> = Vec::new();
        let mut excluded_modules: Vec<(String, Option<String>)> = Vec::new();
        let mut requires: Vec<(String, String, bool)> = Vec::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("module ") {
                module_name = rest
                    .split_whitespace()
                    .next()
                    .unwrap_or(&module_name)
                    .to_string();
                continue;
            }
            if trimmed == "require (" {
                in_require_block = true;
                continue;
            }
            if trimmed == "replace (" {
                in_replace_block = true;
                continue;
            }
            if trimmed == "exclude (" {
                in_exclude_block = true;
                continue;
            }
            if trimmed == ")" {
                in_require_block = false;
                in_replace_block = false;
                in_exclude_block = false;
                continue;
            }

            if in_exclude_block || trimmed.starts_with("exclude ") {
                let body = trimmed.strip_prefix("exclude ").unwrap_or(trimmed);
                let code_part = body.split("//").next().unwrap_or("").trim();
                let mut parts = code_part.split_whitespace();
                if let Some(mod_path) = parts.next() {
                    let ver = parts.next().map(str::to_string);
                    excluded_modules.push((mod_path.to_string(), ver));
                }
                continue;
            }

            if in_replace_block || trimmed.starts_with("replace ") {
                let body = trimmed.strip_prefix("replace ").unwrap_or(trimmed);
                let code_part = body.split("//").next().unwrap_or("").trim();
                if let Some((lhs, rhs)) = code_part.split_once("=>") {
                    let mod_path = lhs.split_whitespace().next().unwrap_or("").to_string();
                    let target = rhs.split_whitespace().next().unwrap_or("").to_string();
                    if !mod_path.is_empty() && !target.is_empty() {
                        local_replaces.push((mod_path, target));
                    }
                }
                continue;
            }

            if in_require_block || trimmed.starts_with("require ") {
                let body = trimmed.strip_prefix("require ").unwrap_or(trimmed);
                let is_indirect = body.contains("// indirect");
                let code_part = body.split("//").next().unwrap_or("").trim();
                let mut parts = code_part.split_whitespace();
                let Some(mod_path) = parts.next() else {
                    continue;
                };
                let Some(version) = parts.next() else {
                    continue;
                };
                requires.push((mod_path.to_string(), version.to_string(), is_indirect));
            }
        }

        // Apply replace directives from go.work when present
        let go_work_path = project.root.join("go.work");
        if go_work_path.is_file()
            && let Ok(work_raw) = fs::read_to_string(&go_work_path)
        {
            let mut in_work_replace = false;
            for line in work_raw.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with("//") {
                    continue;
                }
                if trimmed == "replace (" {
                    in_work_replace = true;
                    continue;
                }
                if trimmed == ")" {
                    in_work_replace = false;
                    continue;
                }
                if in_work_replace || trimmed.starts_with("replace ") {
                    let body = trimmed.strip_prefix("replace ").unwrap_or(trimmed);
                    let code_part = body.split("//").next().unwrap_or("").trim();
                    if let Some((lhs, rhs)) = code_part.split_once("=>") {
                        let mod_path = lhs.split_whitespace().next().unwrap_or("").to_string();
                        let target = rhs.split_whitespace().next().unwrap_or("").to_string();
                        if !mod_path.is_empty() && !target.is_empty() {
                            local_replaces.push((mod_path, target));
                        }
                    }
                }
            }
        }

        let owner = ComponentId::new(format!("go:workspace:{module_name}"));
        for (mod_path, version, is_indirect) in requires {
            if excluded_modules
                .iter()
                .any(|(m, v)| m == &mod_path && v.as_deref().is_none_or(|ev_v| ev_v == version))
            {
                continue;
            }
            let source = if let Some((_, target)) =
                local_replaces.iter().rev().find(|(m, _)| m == &mod_path)
            {
                if target.starts_with('.') || target.starts_with('/') {
                    PackageSource::LocalPath {
                        path: PathBuf::from(target),
                    }
                } else {
                    PackageSource::Registry(RegistryIdentity::alternative(format!(
                        "replace:{target}"
                    )))
                }
            } else {
                PackageSource::Registry(RegistryIdentity::public("https://proxy.golang.org"))
            };

            let identity =
                PackageIdentity::new(eco.clone(), &mod_path, Some(version.clone()), source);
            let comp_id = ComponentId::new(format!("go:{mod_path}@{version}"));

            if !is_indirect {
                inventory.declarations.push(DependencyDeclaration {
                    owner: owner.clone(),
                    package: identity.clone(),
                    requirement: Some(version.clone()),
                    scope: DependencyScope::Runtime,
                    platform: None,
                    features: Vec::new(),
                    alias_of: None,
                    evidence: ev.clone(),
                });
            }

            inventory.components.push(ResolvedComponent {
                id: comp_id.clone(),
                package: identity,
                checksum: None,
                licenses: Vec::new(),
                direct: !is_indirect,
                workspace_member: None,
                install_path: None,
                evidence: vec![ev.clone()],
            });

            if !is_indirect {
                inventory.edges.push(DependencyEdge {
                    from: owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            }
        }

        Ok(inventory)
    }
}
