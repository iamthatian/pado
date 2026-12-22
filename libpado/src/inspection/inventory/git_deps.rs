//! Static Git submodule extractor (`.gitmodules`).

use std::fs;
use std::path::PathBuf;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, GitSource, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, ResolvedComponent, SupportLevel,
};

pub struct GitModulesExtractor;

impl InventoryExtractor for GitModulesExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "git-submodules-native",
            name: "Git submodules (.gitmodules) extractor",
            ecosystems: &["git"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains(".gitmodules") {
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
        let eco = EcosystemId::new(EcosystemId::GIT);
        let owner = ComponentId::new(format!("git:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let path = project.root.join(".gitmodules");
        if !path.is_file() {
            return Ok(inventory);
        }
        let raw =
            fs::read_to_string(&path).map_err(|e| format!("failed to read .gitmodules: {e}"))?;
        let ev = evidence.add(EvidenceKind::Manifest { path }, None);

        let mut name: Option<String> = None;
        let mut sub_path: Option<String> = None;
        let mut url: Option<String> = None;
        let mut branch: Option<String> = None;

        let flush = |inv: &mut DependencyInventory,
                     name: &mut Option<String>,
                     sub_path: &mut Option<String>,
                     url: &mut Option<String>,
                     branch: &mut Option<String>| {
            let (Some(n), Some(u)) = (name.take(), url.take()) else {
                *sub_path = None;
                *branch = None;
                return;
            };
            let p = sub_path.take();
            let b = branch.take();
            let identity = PackageIdentity::with_kind(
                ComponentKind::GitRepository,
                eco.clone(),
                &n,
                b.clone(),
                PackageSource::Git(GitSource {
                    url: u,
                    reference: b,
                    revision: None,
                }),
            );
            let comp_id = ComponentId::new(format!("git-submodule:{n}"));
            inv.declarations.push(DependencyDeclaration {
                owner: owner.clone(),
                package: identity.clone(),
                requirement: None,
                scope: DependencyScope::Runtime,
                platform: None,
                features: Vec::new(),
                alias_of: None,
                evidence: ev.clone(),
            });
            inv.components.push(ResolvedComponent {
                id: comp_id,
                package: identity,
                checksum: None,
                licenses: Vec::new(),
                direct: true,
                workspace_member: None,
                install_path: p.map(PathBuf::from),
                evidence: vec![ev.clone()],
            });
        };

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            if trimmed.starts_with("[submodule ") {
                flush(
                    &mut inventory,
                    &mut name,
                    &mut sub_path,
                    &mut url,
                    &mut branch,
                );
                let inner = trimmed
                    .trim_start_matches("[submodule ")
                    .trim_end_matches(']')
                    .trim()
                    .trim_matches('"');
                name = Some(inner.to_string());
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                match key {
                    "path" => sub_path = Some(val.to_string()),
                    "url" => url = Some(val.to_string()),
                    "branch" => branch = Some(val.to_string()),
                    _ => {}
                }
            }
        }
        flush(
            &mut inventory,
            &mut name,
            &mut sub_path,
            &mut url,
            &mut branch,
        );

        Ok(inventory)
    }
}
