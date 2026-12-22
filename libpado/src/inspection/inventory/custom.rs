//! Configurable structured dependency extractors (JSON, TOML, YAML).
//!
//! Allows projects to declare custom dependency files in configuration without
//! modifying Rust source code. Supports dot-separated field/collection paths.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::inspection::context::EcosystemId;
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    GitSource, InventoryCompleteness, PackageIdentity, PackageSource,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomExtractorFields {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomExtractorIdentity {
    #[serde(default)]
    pub kind: ComponentKind,
    #[serde(default)]
    pub ecosystem: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
}

/// Declarative definition for extracting dependencies from structured JSON or TOML files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomExtractorConfig {
    pub id: String,
    pub files: Vec<String>,
    /// `"json"` or `"toml"`.
    pub format: String,
    /// Top-level array key containing dependency entries.
    pub collection: String,
    pub fields: CustomExtractorFields,
    pub identity: CustomExtractorIdentity,
}

impl CustomExtractorConfig {
    /// Extracts declared dependencies from any matching files under `project_root`.
    pub fn extract(
        &self,
        project_root: &Path,
        project_name: &str,
        evidence: &mut EvidenceStore,
    ) -> DependencyInventory {
        let eco = EcosystemId::new(
            self.identity
                .ecosystem
                .as_deref()
                .unwrap_or(&self.id),
        );
        let owner = ComponentId::new(format!("{}:workspace:{project_name}", self.id));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        for rel in &self.files {
            let path = project_root.join(rel);
            if !path.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let parsed: Option<serde_json::Value> = match self.format.to_ascii_lowercase().as_str() {
                "json" => serde_json::from_str(&raw).ok(),
                "toml" => toml::from_str::<toml::Value>(&raw)
                    .ok()
                    .and_then(|v| serde_json::to_value(v).ok()),
                #[cfg(feature = "inventory")]
                "yaml" | "yml" => serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&raw)
                    .ok()
                    .and_then(|v| serde_json::to_value(v).ok()),
                _ => None,
            };
            let Some(doc) = parsed else {
                continue;
            };
            let Some(items) = resolve_dot_path(&doc, &self.collection).and_then(|v| v.as_array()) else {
                continue;
            };
            let ev = evidence.add(EvidenceKind::Manifest { path }, None);
            for item in items {
                let Some(name) = resolve_dot_path(item, &self.fields.name).and_then(|v| v.as_str()) else {
                    continue;
                };
                let version = self
                    .fields
                    .version
                    .as_deref()
                    .and_then(|k| resolve_dot_path(item, k))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let repo = self
                    .fields
                    .repository
                    .as_deref()
                    .and_then(|k| resolve_dot_path(item, k))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let source = match repo {
                    Some(url) => PackageSource::Git(GitSource {
                        url,
                        reference: version.clone(),
                        revision: None,
                    }),
                    None => PackageSource::Unknown,
                };
                inventory.declarations.push(DependencyDeclaration {
                    owner: owner.clone(),
                    package: PackageIdentity::with_kind(
                        self.identity.kind.clone(),
                        eco.clone(),
                        name,
                        None,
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
        inventory
    }
}

fn resolve_dot_path<'a>(root: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut current = root;
    for segment in path.split('.').filter(|s| !s.is_empty()) {
        current = current.get(segment)?;
    }
    Some(current)
}
