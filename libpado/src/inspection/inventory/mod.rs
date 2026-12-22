//! Canonical dependency inventory, PURL normalization, graph queries, and native extractors.

pub mod ansible;
pub mod bazel;
pub mod cargo;
pub mod ci;
pub mod conda;
pub mod containers;
pub mod custom;
pub mod devbox;
pub mod git_deps;
pub mod gitlab_ci;
pub mod go;
pub mod infra;
pub mod javascript;
pub mod jvm_dotnet;
pub mod k8s;
pub mod native;
pub mod paket;
pub mod python;
pub mod sbom;
pub mod scripting;
pub mod swift;
pub mod zig;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceId, EvidenceStore};

/// Package URL (`pkg:<type>/[<namespace>/]<name>[@<version>]`) per the PURL specification.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PackageUrl(String);

impl PackageUrl {
    /// Builds a specification-compliant normalized PURL from ecosystem, package name, and optional version.
    pub fn build(ecosystem: &EcosystemId, name: &str, version: Option<&str>) -> Self {
        let purl_type = ecosystem.purl_type();
        let (namespace, pkg_name): (Option<String>, String) = match purl_type {
            "npm" if name.starts_with('@') => match name.split_once('/') {
                Some((scope, pkg)) => (Some(scope.to_string()), pkg.to_string()),
                None => (None, name.to_string()),
            },
            "maven" => match name.split_once(':') {
                Some((group, artifact)) => (Some(group.to_string()), artifact.to_string()),
                None => (None, name.to_string()),
            },
            "composer" => match name.split_once('/') {
                Some((vendor, pkg)) => {
                    (Some(vendor.to_ascii_lowercase()), pkg.to_ascii_lowercase())
                }
                None => (None, name.to_ascii_lowercase()),
            },
            "golang" => match name.rsplit_once('/') {
                Some((ns, pkg)) if !ns.is_empty() && !pkg.is_empty() => {
                    (Some(ns.to_string()), pkg.to_string())
                }
                _ => (None, name.to_string()),
            },
            "pypi" => (None, name.to_ascii_lowercase().replace('_', "-")),
            _ => (None, name.to_string()),
        };

        if let Ok(mut purl) = packageurl::PackageUrl::new(purl_type, pkg_name.as_str()) {
            if let Some(ref ns) = namespace {
                let _ = purl.with_namespace(ns.as_str());
            }
            if let Some(ver) = version.filter(|v| !v.is_empty()) {
                let _ = purl.with_version(ver);
            }
            return Self(purl.to_string());
        }

        // Fallback if type or name contains characters outside strict PURL grammar
        let mut s = match namespace {
            Some(ns) => format!("pkg:{purl_type}/{ns}/{pkg_name}"),
            None => format!("pkg:{purl_type}/{pkg_name}"),
        };
        if let Some(ver) = version.filter(|v| !v.is_empty()) {
            s.push('@');
            s.push_str(ver);
        }
        Self(s)
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        packageurl::PackageUrl::from_str(trimmed)
            .ok()
            .map(|p| Self(p.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the PURL without `@version`, useful for package-level deduplication.
    pub fn without_version(&self) -> &str {
        self.0.split('@').next().unwrap_or(&self.0)
    }
}

impl fmt::Display for PackageUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Registry provenance for a package.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegistryIdentity {
    pub url: String,
    pub is_default_public: bool,
}

impl RegistryIdentity {
    pub fn public(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            is_default_public: true,
        }
    }

    pub fn alternative(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            is_default_public: false,
        }
    }
}

/// Git repository provenance for a package.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GitSource {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// Where a package originates from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PackageSource {
    Registry(RegistryIdentity),
    Git(GitSource),
    LocalPath { path: PathBuf },
    Workspace,
    Unknown,
}

impl PackageSource {
    /// Returns `true` only when the package is known to come from a standard public registry.
    ///
    /// Used by the privacy boundary to prevent private, local, workspace, alternative-registry,
    /// or Git package identities from being leaked to public metadata providers.
    pub fn is_public_registry(&self) -> bool {
        matches!(self, PackageSource::Registry(r) if r.is_default_public)
    }
}

/// High-level category of a software component tracked in a [`DependencyInventory`].
///
/// Allows Pado to model container images, CI actions, Git submodules, toolchains,
/// system packages, and infrastructure dependencies as first-class components
/// alongside conventional language packages.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComponentKind {
    #[default]
    Package,
    ContainerImage,
    GitRepository,
    CiAction,
    Toolchain,
    SystemPackage,
    InfrastructureProvider,
    InfrastructureModule,
    HelmChart,
    ExternalArtifact,
    Custom(String),
}

impl ComponentKind {
    pub fn as_str(&self) -> &str {
        match self {
            ComponentKind::Package => "package",
            ComponentKind::ContainerImage => "container-image",
            ComponentKind::GitRepository => "git-repository",
            ComponentKind::CiAction => "ci-action",
            ComponentKind::Toolchain => "toolchain",
            ComponentKind::SystemPackage => "system-package",
            ComponentKind::InfrastructureProvider => "infrastructure-provider",
            ComponentKind::InfrastructureModule => "infrastructure-module",
            ComponentKind::HelmChart => "helm-chart",
            ComponentKind::ExternalArtifact => "external-artifact",
            ComponentKind::Custom(s) => s.as_str(),
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "package" | "pkg" | "library" => Self::Package,
            "container-image" | "container" | "image" | "docker" | "oci" => Self::ContainerImage,
            "git-repository" | "git" | "submodule" | "repo" => Self::GitRepository,
            "ci-action" | "ci" | "action" | "workflow" => Self::CiAction,
            "toolchain" | "tool" => Self::Toolchain,
            "system-package" | "system" | "os" => Self::SystemPackage,
            "infrastructure-provider" | "infra-provider" => Self::InfrastructureProvider,
            "infrastructure-module" | "infra-module" => Self::InfrastructureModule,
            "helm-chart" | "helm" | "chart" => Self::HelmChart,
            "external-artifact" | "artifact" => Self::ExternalArtifact,
            other => Self::Custom(other.to_string()),
        }
    }
}

impl fmt::Display for ComponentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Capabilities supported by an ecosystem or extractor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EcosystemCapabilities {
    pub recognition: bool,
    pub declarations: bool,
    pub resolved_inventory: bool,
    pub dependency_graph: bool,
    pub version_comparison: bool,
    pub update_candidates: bool,
    pub advisories: bool,
    pub licensing: bool,
    pub lifecycle: bool,
}

/// Normalized identity of a package independent of graph position.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageIdentity {
    #[serde(default)]
    pub kind: ComponentKind,
    pub ecosystem: EcosystemId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purl: Option<PackageUrl>,
    pub source: PackageSource,
}

impl PackageIdentity {
    pub fn new(
        ecosystem: EcosystemId,
        name: impl Into<String>,
        version: Option<String>,
        source: PackageSource,
    ) -> Self {
        let name = name.into();
        let purl = Some(PackageUrl::build(&ecosystem, &name, version.as_deref()));
        Self {
            kind: ComponentKind::Package,
            ecosystem,
            name,
            version,
            purl,
            source,
        }
    }

    /// Constructs a component identity of an explicit [`ComponentKind`].
    ///
    /// Only emits a `pkg:` PURL automatically for conventional packages.
    pub fn with_kind(
        kind: ComponentKind,
        ecosystem: EcosystemId,
        name: impl Into<String>,
        version: Option<String>,
        source: PackageSource,
    ) -> Self {
        let name = name.into();
        let purl = if kind == ComponentKind::Package {
            Some(PackageUrl::build(&ecosystem, &name, version.as_deref()))
        } else {
            None
        };
        Self {
            kind,
            ecosystem,
            name,
            version,
            purl,
            source,
        }
    }
}

/// Unique node identifier in a dependency graph.
///
/// Distinct from PURL so the same package appearing in multiple workspaces,
/// installation paths, feature sets, or source contexts retains separate nodes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComponentId(pub String);

impl ComponentId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl fmt::Display for ComponentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Role/scope of a dependency relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DependencyScope {
    Runtime,
    Dev,
    Build,
    Optional,
    Peer,
    Workspace,
    Unknown,
}

/// What a manifest declares it requires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyDeclaration {
    pub owner: ComponentId,
    pub package: PackageIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    pub scope: DependencyScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias_of: Option<String>,
    pub evidence: EvidenceId,
}

/// A concrete component selected by a lockfile, resolver, or SBOM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedComponent {
    pub id: ComponentId,
    pub package: PackageIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub licenses: Vec<String>,
    #[serde(default)]
    pub direct: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_member: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<EvidenceId>,
}

/// Directed edge from one component to a dependency component.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DependencyEdge {
    pub from: ComponentId,
    pub to: ComponentId,
    pub scope: DependencyScope,
}

/// Explicitly describes what a [`DependencyInventory`] represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InventoryCompleteness {
    /// Manifest requirements only.
    Declared,
    /// Selected versions from a lockfile or resolver.
    Resolved,
    /// Components observed in an installed environment.
    Installed,
    /// Components observed in a compiled artifact.
    Built,
    /// Some packages, versions, or relationships are unavailable.
    #[default]
    Partial,
}

/// Non-fatal issue encountered while extracting a dependency inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionDiagnostic {
    pub rule_id: String,
    pub path: Option<PathBuf>,
    pub message: String,
    pub is_error: bool,
}

/// Canonical dependency inventory for a project or workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyInventory {
    pub completeness: InventoryCompleteness,
    #[serde(default)]
    pub ecosystems: Vec<EcosystemId>,
    #[serde(default)]
    pub declarations: Vec<DependencyDeclaration>,
    #[serde(default)]
    pub components: Vec<ResolvedComponent>,
    #[serde(default)]
    pub edges: Vec<DependencyEdge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<ExtractionDiagnostic>,
}

impl DependencyInventory {
    pub fn is_empty(&self) -> bool {
        self.declarations.is_empty() && self.components.is_empty()
    }

    pub fn direct_components(&self) -> Vec<&ResolvedComponent> {
        self.components.iter().filter(|c| c.direct).collect()
    }

    pub fn components_of_kind(&self, kind: &ComponentKind) -> Vec<&ResolvedComponent> {
        self.components
            .iter()
            .filter(|c| &c.package.kind == kind)
            .collect()
    }

    pub fn component_kind_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for c in &self.components {
            *counts.entry(c.package.kind.to_string()).or_insert(0) += 1;
        }
        counts
    }

    pub fn transitive_components(&self) -> Vec<&ResolvedComponent> {
        self.components
            .iter()
            .filter(|c| !c.direct && c.package.source != PackageSource::Workspace)
            .collect()
    }

    /// Finds dependency paths explaining why `target_name` (name or PURL) is in the graph.
    pub fn why(&self, target_name: &str) -> Vec<Vec<String>> {
        let needle = target_name.trim().to_ascii_lowercase();
        let target_ids: Vec<&ComponentId> = self
            .components
            .iter()
            .filter(|c| {
                c.package.name.to_ascii_lowercase() == needle
                    || c.package
                        .purl
                        .as_ref()
                        .is_some_and(|p| p.as_str().to_ascii_lowercase().contains(&needle))
            })
            .map(|c| &c.id)
            .collect();

        if target_ids.is_empty() {
            return Vec::new();
        }

        // Build reverse adjacency list: child -> parents
        let mut reverse: BTreeMap<&ComponentId, Vec<&ComponentId>> = BTreeMap::new();
        let mut has_incoming: BTreeSet<&ComponentId> = BTreeSet::new();
        for edge in &self.edges {
            reverse.entry(&edge.to).or_default().push(&edge.from);
            has_incoming.insert(&edge.to);
        }

        let label_of = |id: &ComponentId| -> String {
            self.components
                .iter()
                .find(|c| &c.id == id)
                .map(|c| match &c.package.version {
                    Some(v) => format!("{}@{}", c.package.name, v),
                    None => c.package.name.clone(),
                })
                .unwrap_or_else(|| id.0.clone())
        };

        let mut paths: Vec<Vec<String>> = Vec::new();
        for target in target_ids {
            let mut queue: VecDeque<Vec<&ComponentId>> = VecDeque::new();
            queue.push_back(vec![target]);

            while let Some(chain) = queue.pop_front() {
                if paths.len() >= 16 {
                    break;
                }
                let current = *chain.last().unwrap();
                let parents = reverse.get(current);
                let is_root = parents.is_none_or(|p| p.is_empty())
                    || self
                        .components
                        .iter()
                        .any(|c| &c.id == current && c.package.source == PackageSource::Workspace);

                if is_root || chain.len() >= 12 {
                    let mut forward: Vec<String> =
                        chain.iter().rev().map(|id| label_of(id)).collect();
                    if !forward.is_empty() && !paths.contains(&forward) {
                        paths.push(std::mem::take(&mut forward));
                    }
                    continue;
                }

                if let Some(parents) = parents {
                    for parent in parents {
                        if !chain.contains(parent) {
                            let mut next = chain.clone();
                            next.push(parent);
                            queue.push_back(next);
                        }
                    }
                }
            }
        }
        paths
    }

    /// Merges another inventory into `self`, preserving distinct component IDs and updating completeness.
    pub fn merge(&mut self, other: DependencyInventory) {
        let self_was_empty = self.components.is_empty() && self.declarations.is_empty();
        let other_completeness = other.completeness;
        for eco in other.ecosystems {
            if !self.ecosystems.contains(&eco) {
                self.ecosystems.push(eco);
            }
        }
        self.declarations.extend(other.declarations);
        self.components.extend(other.components);
        self.edges.extend(other.edges);
        self.diagnostics.extend(other.diagnostics);

        self.completeness = if self_was_empty {
            other_completeness
        } else {
            match (self.completeness, other_completeness) {
                (a, b) if a == b => a,
                _ => InventoryCompleteness::Partial,
            }
        };
    }
}

/// Level of support an [`InventoryExtractor`] reports for a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SupportLevel {
    None,
    Partial,
    Full,
}

/// Metadata describing an [`InventoryExtractor`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractorDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub ecosystems: &'static [&'static str],
}

/// Contract implemented by native and external dependency inventory extractors.
pub trait InventoryExtractor {
    fn descriptor(&self) -> ExtractorDescriptor;
    fn supports(&self, project: &ProjectContext) -> SupportLevel;
    fn capabilities(&self) -> EcosystemCapabilities {
        // Capabilities default to unsupported and must be explicitly enabled by tested extractors.
        EcosystemCapabilities::default()
    }
    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String>;
}

/// Returns the authoritative list of all built-in inventory extractors.
pub fn builtin_extractors() -> Vec<Box<dyn InventoryExtractor>> {
    vec![
        Box::new(cargo::CargoExtractor),
        Box::new(javascript::JavaScriptExtractor),
        Box::new(python::PythonExtractor),
        Box::new(go::GoExtractor),
        Box::new(swift::SwiftExtractor),
        Box::new(jvm_dotnet::NuGetExtractor),
        Box::new(jvm_dotnet::MavenExtractor),
        Box::new(jvm_dotnet::GradleExtractor),
        Box::new(scripting::RubyExtractor),
        Box::new(scripting::PhpExtractor),
        Box::new(scripting::DartExtractor),
        Box::new(scripting::BeamExtractor),
        Box::new(scripting::CocoaPodsExtractor),
        Box::new(scripting::DenoExtractor),
        Box::new(containers::ContainerExtractor),
        Box::new(ci::CiActionsExtractor),
        Box::new(git_deps::GitModulesExtractor),
        Box::new(native::VcpkgExtractor),
        Box::new(native::ConanExtractor),
        Box::new(native::CMakeExtractor),
        Box::new(native::MesonExtractor),
        Box::new(infra::TerraformExtractor),
        Box::new(infra::HelmExtractor),
        Box::new(infra::NixExtractor),
        Box::new(infra::HomebrewExtractor),
        Box::new(conda::CondaExtractor),
        Box::new(conda::PixiExtractor),
        Box::new(bazel::BazelExtractor),
        Box::new(zig::ZigExtractor),
        Box::new(paket::PaketExtractor),
        Box::new(k8s::KubernetesExtractor),
        Box::new(k8s::KustomizeExtractor),
        Box::new(gitlab_ci::GitLabCiExtractor),
        Box::new(ansible::AnsibleGalaxyExtractor),
        Box::new(devbox::DevboxExtractor),
    ]
}

/// Runs all matching built-in native extractors for `project` (and any declared workspace
/// members) and merges their inventories consistently.
pub fn extract_project_inventory(
    project: &ProjectContext,
    evidence: &mut EvidenceStore,
) -> DependencyInventory {
    let extractors = builtin_extractors();

    let mut combined = DependencyInventory::default();
    let mut matched_any = false;
    let mut all_resolved = true;
    let mut all_declared = true;

    for ext in &extractors {
        if ext.supports(project) == SupportLevel::None {
            continue;
        }
        matched_any = true;
        match ext.extract(project, evidence) {
            Ok(inv) => {
                if inv.completeness != InventoryCompleteness::Resolved {
                    all_resolved = false;
                }
                if inv.completeness != InventoryCompleteness::Declared {
                    all_declared = false;
                }
                combined.merge(inv);
            }
            Err(err) => {
                all_resolved = false;
                all_declared = false;
                combined.diagnostics.push(ExtractionDiagnostic {
                    rule_id: "manifest.invalid".to_string(),
                    path: Some(project.root.clone()),
                    message: format!("{} extractor failed: {}", ext.descriptor().id, err),
                    is_error: true,
                });
            }
        }
    }

    // Consistently inspect declared workspace members across all non-Cargo ecosystems
    // (CargoExtractor already inspects Cargo workspace members with root Cargo.lock inheritance).
    if let Some(ref ws) = project.workspace {
        for member in &ws.declared_members {
            if member.path == project.root || !member.path.is_dir() {
                continue;
            }
            let Ok(member_ctx) = ProjectContext::discover(&member.path) else {
                continue;
            };
            for ext in &extractors {
                if ext.descriptor().id == "cargo-native" {
                    continue;
                }
                if ext.supports(&member_ctx) == SupportLevel::None {
                    continue;
                }
                matched_any = true;
                match ext.extract(&member_ctx, evidence) {
                    Ok(mut inv) => {
                        for comp in &mut inv.components {
                            if comp.workspace_member.is_none() {
                                comp.workspace_member = Some(member.name.clone());
                            }
                        }
                        if inv.completeness != InventoryCompleteness::Resolved {
                            all_resolved = false;
                        }
                        if inv.completeness != InventoryCompleteness::Declared {
                            all_declared = false;
                        }
                        combined.merge(inv);
                    }
                    Err(err) => {
                        all_resolved = false;
                        all_declared = false;
                        combined.diagnostics.push(ExtractionDiagnostic {
                            rule_id: "manifest.invalid".to_string(),
                            path: Some(member.path.clone()),
                            message: format!(
                                "{} extractor failed for workspace member '{}': {}",
                                ext.descriptor().id,
                                member.name,
                                err
                            ),
                            is_error: true,
                        });
                    }
                }
            }
        }
    }

    combined.completeness = if !matched_any {
        InventoryCompleteness::Partial
    } else if all_resolved {
        InventoryCompleteness::Resolved
    } else if all_declared {
        InventoryCompleteness::Declared
    } else {
        InventoryCompleteness::Partial
    };

    combined
}
