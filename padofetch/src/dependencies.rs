//! Structured project dependency inspection.

use anyhow::{Context, Result};
use libpado::{ProjectType, RootEntries, detect_project_types_from_entries};
use serde::Serialize;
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

/// Scans `root` and extracts structured dependency information.
pub fn inspect_dependencies(root: &Path) -> Result<DependencyReport> {
    let entries = RootEntries::scan(root).context("failed to read project root")?;
    inspect_dependencies_with_entries(root, &entries)
}

/// Extracts structured dependency information using a pre-scanned [`RootEntries`] snapshot.
pub fn inspect_dependencies_with_entries(
    root: &Path,
    entries: &RootEntries,
) -> Result<DependencyReport> {
    let project_types = detect_project_types_from_entries(root, entries);
    let mut sections = Vec::new();

    for project_type in &project_types {
        match project_type {
            ProjectType::Rust => {
                if entries.contains("Cargo.toml") {
                    let cargo_toml = root.join("Cargo.toml");
                    let contents = std::fs::read_to_string(&cargo_toml)?;
                    let mut dep_entries = Vec::new();
                    let mut in_deps = false;
                    for line in contents.lines() {
                        let trimmed = line.trim();
                        if trimmed == "[dependencies]" {
                            in_deps = true;
                            continue;
                        }
                        if trimmed.starts_with('[') && in_deps {
                            break;
                        }
                        if in_deps && !trimmed.is_empty() && !trimmed.starts_with('#') {
                            dep_entries.push(trimmed.to_string());
                        }
                    }
                    sections.push(DependencySection {
                        ecosystem: project_type.as_str().to_string(),
                        source: DependencySource::CargoToml,
                        entries: dep_entries,
                        hint: None,
                    });
                }
            }
            ProjectType::Node => {
                if entries.contains("package.json") {
                    sections.push(DependencySection {
                        ecosystem: project_type.as_str().to_string(),
                        source: DependencySource::PackageJson,
                        entries: Vec::new(),
                        hint: Some(
                            "Run `npm list` or `yarn list` to view dependencies".to_string(),
                        ),
                    });
                }
            }
            ProjectType::Python => {
                if entries.contains("requirements.txt") {
                    let requirements = root.join("requirements.txt");
                    let contents = std::fs::read_to_string(&requirements)?;
                    let dep_entries: Vec<String> = contents
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .map(str::to_string)
                        .collect();
                    sections.push(DependencySection {
                        ecosystem: project_type.as_str().to_string(),
                        source: DependencySource::RequirementsTxt,
                        entries: dep_entries,
                        hint: None,
                    });
                } else {
                    sections.push(DependencySection {
                        ecosystem: project_type.as_str().to_string(),
                        source: DependencySource::Pip,
                        entries: Vec::new(),
                        hint: Some("Run `pip list` to see installed packages".to_string()),
                    });
                }
            }
            _ => {}
        }
    }

    Ok(DependencyReport {
        root: root.to_path_buf(),
        sections,
    })
}
