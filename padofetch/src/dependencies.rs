//! Structured project dependency inspection backed by [`libpado::inspection`].
//!
//! Preserves the existing `padofetch` library types (`DependencyReport`,
//! `DependencySection`, `DependencySource`) as a compatibility wrapper over
//! `libpado::inspection::inventory`.

use anyhow::{Context, Result};
use libpado::RootEntries;
use libpado::inspection::{
    EvidenceStore, ProjectContext, extract_project_inventory,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Manifest or toolchain source for a dependency section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DependencySource {
    CargoToml,
    RequirementsTxt,
    PackageJson,
    Pip,
}

impl DependencySource {
    pub fn label(&self) -> &'static str {
        match self {
            DependencySource::CargoToml => "Cargo.toml",
            DependencySource::RequirementsTxt => "requirements.txt",
            DependencySource::PackageJson => "package.json",
            DependencySource::Pip => "pip",
        }
    }
}

/// Dependencies discovered for a single ecosystem/manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DependencySection {
    pub ecosystem: String,
    pub source: DependencySource,
    pub entries: Vec<String>,
    pub hint: Option<String>,
}

/// Structured dependency report for a project root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DependencyReport {
    pub root: PathBuf,
    pub sections: Vec<DependencySection>,
}

/// Scans `root` and extracts structured dependency information via `libpado::inspection`.
pub fn inspect_dependencies(root: &Path) -> Result<DependencyReport> {
    let entries = RootEntries::scan(root).context("failed to read project root")?;
    inspect_dependencies_with_entries(root, &entries)
}

/// Extracts structured dependency information using `libpado::inspection`'s canonical inventory.
pub fn inspect_dependencies_with_entries(
    root: &Path,
    entries: &RootEntries,
) -> Result<DependencyReport> {
    let ctx = ProjectContext::discover(root).context("failed to inspect project context")?;
    let mut evidence = EvidenceStore::new();
    let inventory = extract_project_inventory(&ctx, &mut evidence);

    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for decl in &inventory.declarations {
        let entry = match &decl.requirement {
            Some(req) if decl.package.ecosystem.as_str() == "pypi" => {
                format!("{}{}", decl.package.name, req)
            }
            Some(req) => format!("{} = \"{}\"", decl.package.name, req),
            None => decl.package.name.clone(),
        };
        grouped
            .entry(decl.package.ecosystem.as_str().to_string())
            .or_default()
            .push(entry);
    }

    let mut sections = Vec::new();
    for (eco, items) in grouped {
        let (ecosystem_label, source, hint) = match eco.as_str() {
            "cargo" => ("rust".to_string(), DependencySource::CargoToml, None),
            "npm" | "pnpm" | "yarn" | "bun" => {
                ("node".to_string(), DependencySource::PackageJson, None)
            }
            "pypi" => {
                let src = if entries.contains("requirements.txt") {
                    DependencySource::RequirementsTxt
                } else {
                    DependencySource::Pip
                };
                ("python".to_string(), src, None)
            }
            other => (other.to_string(), DependencySource::PackageJson, None),
        };
        sections.push(DependencySection {
            ecosystem: ecosystem_label,
            source,
            entries: items,
            hint,
        });
    }

    Ok(DependencyReport {
        root: root.to_path_buf(),
        sections,
    })
}
