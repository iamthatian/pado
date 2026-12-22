//! Native Kubernetes and Kustomize extractors.
//!
//! Reuses the shared container image model from [`crate::inspection::inventory::containers`]
//! and `ComponentKind::HelmChart` rather than introducing redundant identities.
//!
//! Kubernetes YAML files lack unique filenames, so `KubernetesExtractor` only inspects
//! conventional manifest directories (`k8s/`, `kubernetes/`, `manifests/`, `deploy/`) and
//! root YAML files that pass strict structural validation (`apiVersion`, `kind`, `metadata`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceId, EvidenceKind, EvidenceStore};
use crate::inspection::inventory::containers::record_image;
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity,
    ResolvedComponent, SupportLevel,
};

const K8S_DIRS: &[&str] = &["k8s", "kubernetes", "manifests", "deploy", "deployments"];
const KUSTOMIZATION_FILES: &[&str] = &["kustomization.yaml", "kustomization.yml", "Kustomization"];
const K8S_KINDS: &[&str] = &[
    "Pod",
    "Deployment",
    "StatefulSet",
    "DaemonSet",
    "ReplicaSet",
    "Job",
    "CronJob",
    "Service",
    "Ingress",
    "ConfigMap",
    "Secret",
    "ServiceAccount",
    "Role",
    "ClusterRole",
    "RoleBinding",
    "ClusterRoleBinding",
    "NetworkPolicy",
    "PersistentVolumeClaim",
    "HorizontalPodAutoscaler",
    "CustomResourceDefinition",
    "List",
];

fn is_yaml_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
}

fn candidate_k8s_files(project: &ProjectContext) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for dir_name in K8S_DIRS {
        let dir = project.root.join(dir_name);
        if dir.is_dir()
            && let Ok(entries) = fs::read_dir(&dir)
        {
            for entry in entries.flatten() {
                let p = entry.path();
                if is_yaml_file(&p) {
                    candidates.push(p);
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir(&project.root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if is_yaml_file(&p) {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                // Skip well-known non-Kubernetes YAML configs
                if matches!(
                    name.as_str(),
                    "compose.yaml"
                        | "compose.yml"
                        | "docker-compose.yaml"
                        | "docker-compose.yml"
                        | ".gitlab-ci.yml"
                        | ".pre-commit-config.yaml"
                        | ".pre-commit-config.yml"
                        | "environment.yml"
                        | "environment.yaml"
                        | "conda-lock.yml"
                        | "conda-lock.yaml"
                        | "pixi.lock"
                        | "chart.yaml"
                        | "kustomization.yaml"
                        | "kustomization.yml"
                        | "requirements.yml"
                        | "requirements.yaml"
                        | "galaxy.yml"
                        | "pnpm-workspace.yaml"
                        | "pnpm-lock.yaml"
                        | "pubspec.yaml"
                ) {
                    continue;
                }
                candidates.push(p);
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    candidates
}

fn is_kubernetes_document(doc: &serde_yaml_ng::Value) -> Option<(String, String)> {
    let api_version = doc.get("apiVersion").and_then(|v| v.as_str())?.trim();
    let kind = doc.get("kind").and_then(|v| v.as_str())?.trim();
    if api_version.is_empty() || kind.is_empty() {
        return None;
    }
    let has_metadata = doc.get("metadata").and_then(|v| v.as_mapping()).is_some();
    let known_kind = K8S_KINDS.iter().any(|k| k.eq_ignore_ascii_case(kind));
    if has_metadata && (known_kind || api_version.contains('/')) {
        Some((api_version.to_string(), kind.to_string()))
    } else {
        None
    }
}

fn parse_yaml_documents(raw: &str) -> Vec<serde_yaml_ng::Value> {
    use serde::Deserialize;
    let mut docs = Vec::new();
    for doc in serde_yaml_ng::Deserializer::from_str(raw) {
        if let Ok(val) = serde_yaml_ng::Value::deserialize(doc)
            && val.is_mapping()
        {
            docs.push(val);
        }
    }
    docs
}

fn collect_container_images(val: &serde_yaml_ng::Value, images: &mut BTreeSet<String>) {
    match val {
        serde_yaml_ng::Value::Mapping(map) => {
            for container_key in ["containers", "initContainers", "ephemeralContainers"] {
                if let Some(serde_yaml_ng::Value::Sequence(items)) =
                    map.get(serde_yaml_ng::Value::String(container_key.to_string()))
                {
                    for item in items {
                        if let Some(img) = item.get("image").and_then(|v| v.as_str()) {
                            let trimmed = img.trim();
                            if !trimmed.is_empty() {
                                images.insert(trimmed.to_string());
                            }
                        }
                    }
                }
            }
            for (_k, v) in map {
                collect_container_images(v, images);
            }
        }
        serde_yaml_ng::Value::Sequence(seq) => {
            for item in seq {
                collect_container_images(item, images);
            }
        }
        _ => {}
    }
}

pub struct KubernetesExtractor;

impl InventoryExtractor for KubernetesExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "kubernetes-native",
            name: "Kubernetes manifests (container images & API versions)",
            ecosystems: &["kubernetes", "docker"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        for path in candidate_k8s_files(project) {
            if let Ok(raw) = fs::read_to_string(&path)
                && raw.contains("apiVersion:")
                && raw.contains("kind:")
                && parse_yaml_documents(&raw)
                    .iter()
                    .any(|doc| is_kubernetes_document(doc).is_some())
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
        let docker_eco = EcosystemId::new(EcosystemId::DOCKER);
        let k8s_eco = EcosystemId::new(EcosystemId::KUBERNETES);
        let owner = ComponentId::new(format!("k8s:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![k8s_eco.clone()],
            ..Default::default()
        };
        let mut seen_images: BTreeSet<String> = BTreeSet::new();
        let mut seen_apis: BTreeSet<String> = BTreeSet::new();

        for path in candidate_k8s_files(project) {
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            if !raw.contains("apiVersion:") || !raw.contains("kind:") {
                continue;
            }
            let docs = parse_yaml_documents(&raw);
            let k8s_docs: Vec<(&serde_yaml_ng::Value, String, String)> = docs
                .iter()
                .filter_map(|d| is_kubernetes_document(d).map(|(api, kind)| (d, api, kind)))
                .collect();
            if k8s_docs.is_empty() {
                continue;
            }
            let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);

            for (doc, api_version, kind) in k8s_docs {
                let api_key = format!("{kind}:{api_version}");
                if seen_apis.insert(api_key.clone()) {
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: PackageIdentity::with_kind(
                            ComponentKind::InfrastructureModule,
                            k8s_eco.clone(),
                            kind.clone(),
                            Some(api_version.clone()),
                            PackageSource::Unknown,
                        ),
                        requirement: Some(api_version.clone()),
                        scope: DependencyScope::Runtime,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev.clone(),
                    });
                }

                let mut images = BTreeSet::new();
                collect_container_images(doc, &mut images);
                for img in images {
                    if seen_images.insert(img.clone()) {
                        if !inventory.ecosystems.contains(&docker_eco) {
                            inventory.ecosystems.push(docker_eco.clone());
                        }
                        record_image(&img, &path, &owner, &docker_eco, &ev, &mut inventory);
                    }
                }
            }
        }

        Ok(inventory)
    }
}

pub struct KustomizeExtractor;

impl InventoryExtractor for KustomizeExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "kustomize-native",
            name: "Kustomize (kustomization.yaml)",
            ecosystems: &["kustomize", "docker", "helm"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if KUSTOMIZATION_FILES
            .iter()
            .any(|f| project.entries.contains(f))
        {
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
        let kust_eco = EcosystemId::new(EcosystemId::KUSTOMIZE);
        let docker_eco = EcosystemId::new(EcosystemId::DOCKER);
        let helm_eco = EcosystemId::new("helm");
        let owner = ComponentId::new(format!("kustomize:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![kust_eco.clone()],
            ..Default::default()
        };

        for file in KUSTOMIZATION_FILES {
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
            let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);

            // 1. Remote bases / resources / components
            for field in ["bases", "resources", "components"] {
                if let Some(items) = doc.get(field).and_then(|v| v.as_sequence()) {
                    for entry in items.iter().filter_map(|v| v.as_str()) {
                        let t = entry.trim();
                        if !is_remote_kustomize_ref(t) {
                            continue;
                        }
                        record_remote_kustomize_ref(t, &owner, &kust_eco, &ev, &mut inventory);
                    }
                }
            }

            // 2. `images:` overrides (reuses shared container image model)
            if let Some(images) = doc.get("images").and_then(|v| v.as_sequence()) {
                for item in images {
                    let img_name = item
                        .get("newName")
                        .or_else(|| item.get("name"))
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let Some(name) = img_name else {
                        continue;
                    };
                    let digest = item
                        .get("digest")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let tag = item
                        .get("newTag")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let full_ref = if let Some(d) = digest {
                        format!("{name}@{d}")
                    } else if let Some(t) = tag {
                        format!("{name}:{t}")
                    } else {
                        name.to_string()
                    };
                    if !inventory.ecosystems.contains(&docker_eco) {
                        inventory.ecosystems.push(docker_eco.clone());
                    }
                    record_image(&full_ref, &path, &owner, &docker_eco, &ev, &mut inventory);
                }
            }

            // 3. `helmCharts:` references (reuses `ComponentKind::HelmChart`)
            if let Some(charts) = doc.get("helmCharts").and_then(|v| v.as_sequence()) {
                for chart in charts {
                    let Some(name) = chart.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let version = chart
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let repo = chart
                        .get("repo")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let source = match repo {
                        Some(url) => PackageSource::Registry(RegistryIdentity::alternative(url)),
                        None => PackageSource::Unknown,
                    };
                    if !inventory.ecosystems.contains(&helm_eco) {
                        inventory.ecosystems.push(helm_eco.clone());
                    }
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: PackageIdentity::with_kind(
                            ComponentKind::HelmChart,
                            helm_eco.clone(),
                            name,
                            version.clone(),
                            source,
                        ),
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

        Ok(inventory)
    }
}

fn is_remote_kustomize_ref(s: &str) -> bool {
    s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("git::")
        || s.starts_with("ssh://")
        || s.starts_with("github.com/")
        || s.starts_with("gitlab.com/")
        || s.starts_with("bitbucket.org/")
}

fn record_remote_kustomize_ref(
    raw: &str,
    owner: &ComponentId,
    eco: &EcosystemId,
    ev: &EvidenceId,
    inventory: &mut DependencyInventory,
) {
    let reference = raw
        .split_once("ref=")
        .map(|(_, r)| r.split('&').next().unwrap_or(r).trim().to_string())
        .filter(|r| !r.is_empty());
    let base_url = raw.split('?').next().unwrap_or(raw).to_string();
    let source = PackageSource::Git(GitSource {
        url: base_url.clone(),
        reference: reference.clone(),
        revision: None,
    });
    let identity = PackageIdentity::with_kind(
        ComponentKind::GitRepository,
        eco.clone(),
        &base_url,
        reference.clone(),
        source,
    );
    let comp_id = ComponentId::new(format!(
        "kustomize-ref:{base_url}@{}",
        reference.as_deref().unwrap_or("unpinned")
    ));
    inventory.declarations.push(DependencyDeclaration {
        owner: owner.clone(),
        package: identity.clone(),
        requirement: reference,
        scope: DependencyScope::Runtime,
        platform: None,
        features: Vec::new(),
        alias_of: None,
        evidence: ev.clone(),
    });
    inventory.components.push(ResolvedComponent {
        id: comp_id,
        package: identity,
        checksum: None,
        licenses: Vec::new(),
        direct: true,
        workspace_member: None,
        install_path: None,
        evidence: vec![ev.clone()],
    });
}
