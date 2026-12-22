//! Canonical dependency inventory, PURL normalization, graph queries, and native extractors.

pub mod cargo;
pub mod go;
pub mod javascript;
pub mod python;
pub mod sbom;
pub mod swift;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::PathBuf;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceId, EvidenceStore};

/// Package URL (`pkg:<type>/[<namespace>/]<name>[@<version>]`) per the PURL specification.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PackageUrl(String);

impl PackageUrl {
    /// Builds a normalized PURL from ecosystem, package name, and optional version.
    pub fn build(ecosystem: &EcosystemId, name: &str, version: Option<&str>) -> Self {
        let purl_type = ecosystem.purl_type();
        let encoded_name = match purl_type {
            "npm" if name.starts_with('@') => {
                if let Some((scope, pkg)) = name.split_once('/') {
                    format!("%40{}/{}", &scope[1..], pkg)
                } else {
                    name.replace('@', "%40")
                }
            }
            "pypi" => name.to_ascii_lowercase().replace('_', "-"),
            _ => name.to_string(),
        };

        let mut s = format!("pkg:{purl_type}/{encoded_name}");
        if let Some(ver) = version.filter(|v| !v.is_empty()) {
            s.push('@');
            s.push_str(ver);
        }
        Self(s)
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.starts_with("pkg:") && trimmed.contains('/') {
            Some(Self(trimmed.to_string()))
        } else {
            None
        }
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

/// Normalized identity of a package independent of graph position.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageIdentity {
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
                    || self.components.iter().any(|c| {
                        &c.id == current && c.package.source == PackageSource::Workspace
                    });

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
        for eco in other.ecosystems {
            if !self.ecosystems.contains(&eco) {
                self.ecosystems.push(eco);
            }
        }
        self.declarations.extend(other.declarations);
        self.components.extend(other.components);
        self.edges.extend(other.edges);
        self.diagnostics.extend(other.diagnostics);

        self.completeness = match (self.completeness, other.completeness) {
            (a, b) if a == b => a,
            (InventoryCompleteness::Partial, other) if self.components.is_empty() && self.declarations.is_empty() => other,
            (InventoryCompleteness::Resolved, InventoryCompleteness::Resolved) => {
                InventoryCompleteness::Resolved
            }
            _ => InventoryCompleteness::Partial,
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
    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String>;
}

/// Runs all matching built-in native extractors for `project` and merges their inventories.
pub fn extract_project_inventory(
    project: &ProjectContext,
    evidence: &mut EvidenceStore,
) -> DependencyInventory {
    let extractors: Vec<Box<dyn InventoryExtractor>> = vec![
        Box::new(cargo::CargoExtractor),
        Box::new(javascript::JavaScriptExtractor),
        Box::new(python::PythonExtractor),
        Box::new(go::GoExtractor),
        Box::new(swift::SwiftExtractor),
    ];

    let mut combined = DependencyInventory::default();
    let mut matched_any = false;
    let mut all_resolved = true;
    let mut all_declared = true;

    for ext in extractors {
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
