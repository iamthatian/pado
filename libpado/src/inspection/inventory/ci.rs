//! Static CI dependency extractor (`.github/workflows/*.yml`, `.pre-commit-config.yaml`).
//!
//! Identifies GitHub Actions (`uses: owner/repo@ref`), reusable workflows, and pre-commit
//! hook repositories, distinguishing immutable commit-SHA pins from mutable tags/branches.

use std::fs;
use std::path::Path;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, ResolvedComponent,
    SupportLevel,
};

pub struct CiActionsExtractor;

impl InventoryExtractor for CiActionsExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "ci-actions-native",
            name: "CI dependencies (GitHub Actions workflows, pre-commit hooks)",
            ecosystems: &["github-actions"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        let workflows_dir = project.root.join(".github").join("workflows");
        let has_workflows = workflows_dir.is_dir();
        let has_precommit = project.root.join(".pre-commit-config.yaml").is_file()
            || project.root.join(".pre-commit-config.yml").is_file();
        if has_workflows || has_precommit {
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
        let eco = EcosystemId::new(EcosystemId::GITHUB_ACTIONS);
        let owner = ComponentId::new(format!("ci:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let workflows_dir = project.root.join(".github").join("workflows");
        if workflows_dir.is_dir()
            && let Ok(entries) = fs::read_dir(&workflows_dir)
        {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_yaml = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml")
                    });
                if is_yaml && path.is_file() {
                    extract_workflow(&path, &owner, &eco, evidence, &mut inventory);
                }
            }
        }

        for name in &[".pre-commit-config.yaml", ".pre-commit-config.yml"] {
            let path = project.root.join(name);
            if path.is_file() {
                extract_precommit(&path, &owner, &eco, evidence, &mut inventory);
            }
        }

        Ok(inventory)
    }
}

fn extract_workflow(
    path: &Path,
    owner: &ComponentId,
    eco: &EcosystemId,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let ev = evidence.add(
        EvidenceKind::Manifest {
            path: path.to_path_buf(),
        },
        None,
    );

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim();
        let Some(rest) = cleaned.strip_prefix("uses:") else {
            continue;
        };
        let value = rest
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim_matches('\'');
        if value.is_empty() || value.starts_with("./") {
            continue;
        }
        if let Some(img) = value.strip_prefix("docker://") {
            let identity = PackageIdentity::with_kind(
                ComponentKind::ContainerImage,
                EcosystemId::new(EcosystemId::DOCKER),
                img,
                None,
                PackageSource::Unknown,
            );
            inventory.components.push(ResolvedComponent {
                id: ComponentId::new(format!("ci-docker:{img}")),
                package: identity,
                checksum: None,
                licenses: Vec::new(),
                direct: true,
                workspace_member: None,
                install_path: None,
                evidence: vec![ev.clone()],
            });
            continue;
        }

        let (action_path, git_ref) = match value.split_once('@') {
            Some((lhs, rhs)) => (lhs.trim(), Some(rhs.trim())),
            None => (value, None),
        };
        let mut parts = action_path.split('/');
        let (Some(gh_owner), Some(gh_repo)) = (parts.next(), parts.next()) else {
            continue;
        };
        let repo_url = format!("https://github.com/{gh_owner}/{gh_repo}");
        let is_sha = git_ref.is_some_and(is_commit_sha);

        if !is_sha {
            inventory.diagnostics.push(ExtractionDiagnostic {
                rule_id: "ci.unpinned_action".to_string(),
                path: Some(path.to_path_buf()),
                message: format!(
                    "GitHub Action '{value}' is not pinned to an immutable commit SHA"
                ),
                is_error: false,
            });
        }

        let source = PackageSource::Git(GitSource {
            url: repo_url,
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
            action_path,
            git_ref.map(str::to_string),
            source,
        );
        let comp_id = ComponentId::new(format!(
            "ci-action:{action_path}@{}",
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
}

fn extract_precommit(
    path: &Path,
    owner: &ComponentId,
    eco: &EcosystemId,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let ev = evidence.add(
        EvidenceKind::Manifest {
            path: path.to_path_buf(),
        },
        None,
    );

    let mut current_repo: Option<String> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim();
        if let Some(rest) = cleaned.strip_prefix("repo:") {
            let repo = rest
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if repo != "local" && repo != "meta" && !repo.is_empty() {
                current_repo = Some(repo.to_string());
            } else {
                current_repo = None;
            }
        } else if let Some(rest) = cleaned.strip_prefix("rev:")
            && let Some(repo) = current_repo.take()
        {
            let rev = rest
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            let is_sha = is_commit_sha(rev);
            let identity = PackageIdentity::with_kind(
                ComponentKind::CiAction,
                eco.clone(),
                &repo,
                if rev.is_empty() {
                    None
                } else {
                    Some(rev.to_string())
                },
                PackageSource::Git(GitSource {
                    url: repo.clone(),
                    reference: if is_sha { None } else { Some(rev.to_string()) },
                    revision: if is_sha { Some(rev.to_string()) } else { None },
                }),
            );
            let comp_id = ComponentId::new(format!("pre-commit:{repo}@{rev}"));
            inventory.declarations.push(DependencyDeclaration {
                owner: owner.clone(),
                package: identity.clone(),
                requirement: Some(rev.to_string()),
                scope: DependencyScope::Dev,
                platform: None,
                features: Vec::new(),
                alias_of: None,
                evidence: ev.clone(),
            });
            inventory.components.push(ResolvedComponent {
                id: comp_id,
                package: identity,
                checksum: if is_sha { Some(rev.to_string()) } else { None },
                licenses: Vec::new(),
                direct: true,
                workspace_member: None,
                install_path: None,
                evidence: vec![ev.clone()],
            });
        }
    }
}

pub(crate) fn is_commit_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
