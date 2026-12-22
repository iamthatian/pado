//! Static container/OCI image extractor (`Dockerfile`, `Containerfile`, Compose, Dev Containers).
//!
//! Does NOT pull images or scan layers. Delegates vulnerability scanning to Trivy/Grype/OSV-Scanner.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent,
    SupportLevel,
};

const DOCKER_FILES: &[&str] = &["Dockerfile", "Containerfile"];
const COMPOSE_FILES: &[&str] = &[
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

pub struct ContainerExtractor;

impl InventoryExtractor for ContainerExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "containers-native",
            name: "Container/OCI (Dockerfile, Containerfile, Compose, devcontainer.json)",
            ecosystems: &["docker"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        let has_docker = DOCKER_FILES.iter().any(|f| project.entries.contains(f));
        let has_compose = COMPOSE_FILES.iter().any(|f| project.entries.contains(f));
        let has_devcontainer = project
            .root
            .join(".devcontainer")
            .join("devcontainer.json")
            .exists();
        if has_docker || has_compose || has_devcontainer {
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
        let eco = EcosystemId::new(EcosystemId::DOCKER);
        let owner = ComponentId::new(format!("docker:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        for file in DOCKER_FILES {
            let path = project.root.join(file);
            if path.is_file() {
                extract_dockerfile(&path, &owner, &eco, evidence, &mut inventory);
            }
        }

        for file in COMPOSE_FILES {
            let path = project.root.join(file);
            if path.is_file() {
                extract_compose_file(&path, &owner, &eco, evidence, &mut inventory);
            }
        }

        let devcontainer = project.root.join(".devcontainer").join("devcontainer.json");
        if devcontainer.is_file() {
            extract_devcontainer(&devcontainer, &owner, &eco, evidence, &mut inventory);
        }

        if inventory
            .components
            .iter()
            .any(|c| c.checksum.is_some())
            && inventory
                .components
                .iter()
                .all(|c| c.checksum.is_some())
        {
            inventory.completeness = InventoryCompleteness::Resolved;
        }

        Ok(inventory)
    }
}

fn extract_dockerfile(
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

    let mut stage_aliases: BTreeSet<String> = BTreeSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut tokens = trimmed.split_whitespace();
        let Some(instr) = tokens.next() else {
            continue;
        };
        if !instr.eq_ignore_ascii_case("FROM") {
            continue;
        }

        let mut image_ref = None;
        let mut expect_alias = false;
        for tok in tokens {
            if tok.starts_with('#') {
                break;
            }
            if expect_alias {
                stage_aliases.insert(tok.to_ascii_lowercase());
                break;
            }
            if tok.starts_with("--") {
                continue;
            }
            if image_ref.is_none() {
                image_ref = Some(tok);
            } else if tok.eq_ignore_ascii_case("AS") {
                expect_alias = true;
            }
        }

        let Some(raw_ref) = image_ref else {
            continue;
        };
        if raw_ref.eq_ignore_ascii_case("scratch")
            || stage_aliases.contains(&raw_ref.to_ascii_lowercase())
        {
            continue;
        }

        record_image(raw_ref, path, owner, eco, &ev, inventory);
    }
}

fn extract_compose_file(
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
        if let Some(rest) = trimmed.strip_prefix("image:") {
            let val = rest
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !val.is_empty() {
                record_image(val, path, owner, eco, &ev, inventory);
            }
        }
    }
}

fn extract_devcontainer(
    path: &Path,
    owner: &ComponentId,
    eco: &EcosystemId,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    // Strip simple `//` line comments for JSONC devcontainer files
    let stripped: String = raw
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("//") {
                ""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&stripped) else {
        return;
    };
    let ev = evidence.add(
        EvidenceKind::Manifest {
            path: path.to_path_buf(),
        },
        None,
    );
    if let Some(img) = doc.get("image").and_then(|v| v.as_str()) {
        record_image(img, path, owner, eco, &ev, inventory);
    }
}

fn record_image(
    raw_ref: &str,
    path: &Path,
    owner: &ComponentId,
    eco: &EcosystemId,
    ev: &crate::inspection::evidence::EvidenceId,
    inventory: &mut DependencyInventory,
) {
    let has_build_arg = raw_ref.contains('$');
    let (name_and_tag, digest) = match raw_ref.split_once('@') {
        Some((lhs, d)) => (lhs, Some(d.to_string())),
        None => (raw_ref, None),
    };

    // Careful: registry host may contain a port (`localhost:5000/app:tag`).
    let (name, tag) = match name_and_tag.rsplit_once(':') {
        Some((lhs, rhs)) if !rhs.contains('/') => (lhs, Some(rhs.to_string())),
        _ => (name_and_tag, None),
    };

    let registry_url = infer_oci_registry(name);
    let source = if has_build_arg {
        inventory.diagnostics.push(ExtractionDiagnostic {
            rule_id: "container.unresolved_arg".to_string(),
            path: Some(path.to_path_buf()),
            message: format!("container image '{raw_ref}' contains an unresolved build argument"),
            is_error: false,
        });
        PackageSource::Unknown
    } else {
        PackageSource::Registry(RegistryIdentity::public(registry_url))
    };

    if digest.is_none() && !has_build_arg {
        match tag.as_deref() {
            None | Some("latest") => {
                inventory.diagnostics.push(ExtractionDiagnostic {
                    rule_id: "container.unpinned".to_string(),
                    path: Some(path.to_path_buf()),
                    message: format!("container image '{raw_ref}' uses an unpinned or :latest tag"),
                    is_error: false,
                });
            }
            Some(_) => {}
        }
    }

    let version = tag.clone().or_else(|| digest.clone());
    let identity = PackageIdentity::with_kind(
        ComponentKind::ContainerImage,
        eco.clone(),
        name,
        version.clone(),
        source,
    );
    let comp_id = ComponentId::new(format!(
        "container:{}@{}",
        name,
        digest
            .as_deref()
            .or(tag.as_deref())
            .unwrap_or("untagged")
    ));

    inventory.declarations.push(DependencyDeclaration {
        owner: owner.clone(),
        package: identity.clone(),
        requirement: Some(raw_ref.to_string()),
        scope: DependencyScope::Build,
        platform: None,
        features: Vec::new(),
        alias_of: None,
        evidence: ev.clone(),
    });
    inventory.components.push(ResolvedComponent {
        id: comp_id,
        package: identity,
        checksum: digest,
        licenses: Vec::new(),
        direct: true,
        workspace_member: None,
        install_path: None,
        evidence: vec![ev.clone()],
    });
}

fn infer_oci_registry(image: &str) -> String {
    if let Some((first, _)) = image.split_once('/')
        && (first.contains('.') || first.contains(':') || first == "localhost")
    {
        return format!("https://{first}");
    }
    "https://registry-1.docker.io".to_string()
}
