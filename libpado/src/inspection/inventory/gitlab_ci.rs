//! Native GitLab CI dependency extractor (`.gitlab-ci.yml`).
//!
//! Extracts external `include:` entries (remote, project, component, template)
//! using `ComponentKind::CiAction` / `PackageSource::Git`, and container images
//! from `image:` and `services:` reusing the shared container image model.

use std::collections::BTreeSet;
use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceId, EvidenceKind, EvidenceStore};
use crate::inspection::inventory::ci::is_commit_sha;
use crate::inspection::inventory::containers::record_image;
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, ResolvedComponent,
    SupportLevel,
};

pub struct GitLabCiExtractor;

impl InventoryExtractor for GitLabCiExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "gitlab-ci-native",
            name: "GitLab CI (.gitlab-ci.yml includes, components, images)",
            ecosystems: &["gitlab-ci", "docker"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains(".gitlab-ci.yml") {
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
        let gl_eco = EcosystemId::new(EcosystemId::GITLAB_CI);
        let docker_eco = EcosystemId::new(EcosystemId::DOCKER);
        let owner = ComponentId::new(format!("gitlab-ci:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![gl_eco.clone()],
            ..Default::default()
        };

        let path = project.root.join(".gitlab-ci.yml");
        if !path.is_file() {
            return Ok(inventory);
        }
        let raw =
            fs::read_to_string(&path).map_err(|e| format!("failed to read .gitlab-ci.yml: {e}"))?;
        let doc: serde_yaml_ng::Value = match serde_yaml_ng::from_str(&raw) {
            Ok(v) => v,
            Err(e) => {
                inventory.diagnostics.push(ExtractionDiagnostic {
                    rule_id: "manifest.invalid".to_string(),
                    path: Some(path),
                    message: format!("invalid .gitlab-ci.yml: {e}"),
                    is_error: true,
                });
                return Ok(inventory);
            }
        };
        let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);

        // 1. External `include:` references
        if let Some(includes) = doc.get("include") {
            let items: Vec<&serde_yaml_ng::Value> = match includes {
                serde_yaml_ng::Value::Sequence(seq) => seq.iter().collect(),
                serde_yaml_ng::Value::Mapping(_) | serde_yaml_ng::Value::String(_) => {
                    vec![includes]
                }
                _ => Vec::new(),
            };
            for item in items {
                extract_include(item, &owner, &gl_eco, &path, &ev, &mut inventory);
            }
        }

        // 2. Container images from `image:` and `services:` across default/jobs
        let mut seen_images = BTreeSet::new();
        collect_gitlab_images(&doc, &mut seen_images);
        for img in seen_images {
            if !inventory.ecosystems.contains(&docker_eco) {
                inventory.ecosystems.push(docker_eco.clone());
            }
            record_image(&img, &path, &owner, &docker_eco, &ev, &mut inventory);
        }

        Ok(inventory)
    }
}

fn extract_include(
    item: &serde_yaml_ng::Value,
    owner: &ComponentId,
    eco: &EcosystemId,
    path: &std::path::Path,
    ev: &EvidenceId,
    inventory: &mut DependencyInventory,
) {
    if let Some(s) = item.as_str() {
        let t = s.trim();
        if t.starts_with("http://") || t.starts_with("https://") {
            record_ci_ref(t, t, None, owner, eco, path, ev, inventory);
        }
        return;
    }

    if let Some(remote) = item.get("remote").and_then(|v| v.as_str()) {
        record_ci_ref(remote, remote, None, owner, eco, path, ev, inventory);
    }
    if let Some(project) = item.get("project").and_then(|v| v.as_str()) {
        let git_ref = item
            .get("ref")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let repo_url = format!("https://gitlab.com/{project}");
        record_ci_ref(project, &repo_url, git_ref, owner, eco, path, ev, inventory);
    }
    if let Some(component) = item.get("component").and_then(|v| v.as_str()) {
        let (name_part, git_ref) = match component.rsplit_once('@') {
            Some((lhs, rhs)) => (lhs.trim(), Some(rhs.trim())),
            None => (component.trim(), None),
        };
        let repo_url = if name_part.starts_with("http://") || name_part.starts_with("https://") {
            name_part.to_string()
        } else {
            format!("https://{name_part}")
        };
        record_ci_ref(
            name_part, &repo_url, git_ref, owner, eco, path, ev, inventory,
        );
    }
    if let Some(template) = item.get("template").and_then(|v| v.as_str()) {
        let identity = PackageIdentity::with_kind(
            ComponentKind::CiAction,
            eco.clone(),
            template,
            None,
            PackageSource::Unknown,
        );
        inventory.declarations.push(DependencyDeclaration {
            owner: owner.clone(),
            package: identity,
            requirement: None,
            scope: DependencyScope::Build,
            platform: None,
            features: Vec::new(),
            alias_of: None,
            evidence: ev.clone(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn record_ci_ref(
    name: &str,
    repo_url: &str,
    git_ref: Option<&str>,
    owner: &ComponentId,
    eco: &EcosystemId,
    path: &std::path::Path,
    ev: &EvidenceId,
    inventory: &mut DependencyInventory,
) {
    let is_sha = git_ref.is_some_and(is_commit_sha);
    if !is_sha {
        inventory.diagnostics.push(ExtractionDiagnostic {
            rule_id: "ci.unpinned_include".to_string(),
            path: Some(path.to_path_buf()),
            message: format!("GitLab CI include '{name}' is not pinned to an immutable commit SHA"),
            is_error: false,
        });
    }
    let source = PackageSource::Git(GitSource {
        url: repo_url.to_string(),
        reference: if is_sha {
            None
        } else {
            git_ref.map(str::to_string)
        },
        revision: if is_sha {
            git_ref.map(str::to_string)
        } else {
            None
        },
    });
    let identity = PackageIdentity::with_kind(
        ComponentKind::CiAction,
        eco.clone(),
        name,
        git_ref.map(str::to_string),
        source,
    );
    let comp_id = ComponentId::new(format!(
        "gitlab-ci:{name}@{}",
        git_ref.unwrap_or("unpinned")
    ));
    inventory.declarations.push(DependencyDeclaration {
        owner: owner.clone(),
        package: identity.clone(),
        requirement: git_ref.map(str::to_string),
        scope: DependencyScope::Build,
        platform: None,
        features: Vec::new(),
        alias_of: None,
        evidence: ev.clone(),
    });
    inventory.components.push(ResolvedComponent {
        id: comp_id,
        package: identity,
        checksum: if is_sha {
            git_ref.map(str::to_string)
        } else {
            None
        },
        licenses: Vec::new(),
        direct: true,
        workspace_member: None,
        install_path: None,
        evidence: vec![ev.clone()],
    });
}

fn collect_gitlab_images(val: &serde_yaml_ng::Value, images: &mut BTreeSet<String>) {
    let Some(root_map) = val.as_mapping() else {
        return;
    };
    for (_key, entry) in root_map {
        extract_image_value(entry, images);
        if let Some(map) = entry.as_mapping() {
            if let Some(img) = map.get(serde_yaml_ng::Value::String("image".to_string())) {
                extract_image_value(img, images);
            }
            if let Some(serde_yaml_ng::Value::Sequence(services)) =
                map.get(serde_yaml_ng::Value::String("services".to_string()))
            {
                for svc in services {
                    extract_image_value(svc, images);
                }
            }
        }
    }
    if let Some(top_img) = root_map.get(serde_yaml_ng::Value::String("image".to_string())) {
        extract_image_value(top_img, images);
    }
    if let Some(serde_yaml_ng::Value::Sequence(services)) =
        root_map.get(serde_yaml_ng::Value::String("services".to_string()))
    {
        for svc in services {
            extract_image_value(svc, images);
        }
    }
}

fn extract_image_value(val: &serde_yaml_ng::Value, images: &mut BTreeSet<String>) {
    // Only extract from strings inside `image:` / `services:` (ignore arbitrary top-level strings)
    if let Some(s) = val.as_str() {
        let t = s.trim();
        if !t.is_empty() && !t.starts_with('$') {
            images.insert(t.to_string());
        }
    } else if let Some(name) = val.get("name").and_then(|v| v.as_str()) {
        let t = name.trim();
        if !t.is_empty() && !t.starts_with('$') {
            images.insert(t.to_string());
        }
    }
}
