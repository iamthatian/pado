//! Structured project dependency inspection driven by extensible ecosystem IDs.

use anyhow::{Context, Result};
use libpado::{DetectorRegistry, RootEntries};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Manifest or toolchain source for a dependency section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DependencySource {
    CargoToml,
    RequirementsTxt,
    PyprojectToml,
    PackageJson,
    GoMod,
    Gemfile,
    ComposerJson,
    Pip,
}

impl DependencySource {
    pub fn label(&self) -> &'static str {
        match self {
            DependencySource::CargoToml => "Cargo.toml",
            DependencySource::RequirementsTxt => "requirements.txt",
            DependencySource::PyprojectToml => "pyproject.toml",
            DependencySource::PackageJson => "package.json",
            DependencySource::GoMod => "go.mod",
            DependencySource::Gemfile => "Gemfile",
            DependencySource::ComposerJson => "composer.json",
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
    let det = DetectorRegistry::builtin().detect_from_entries(root, entries);
    let mut sections = Vec::new();

    if det.has_ecosystem("cargo") && entries.contains_file("Cargo.toml") {
        let contents = std::fs::read_to_string(root.join("Cargo.toml"))?;
        let dep_entries = parse_cargo_deps(&contents);
        sections.push(DependencySection {
            ecosystem: "rust".to_string(),
            source: DependencySource::CargoToml,
            entries: dep_entries,
            hint: None,
        });
    }

    if det.has_ecosystem("node") && entries.contains_file("package.json") {
        let contents = std::fs::read_to_string(root.join("package.json"))?;
        let dep_entries = parse_package_json_deps(&contents);
        let hint = if dep_entries.is_empty() {
            Some("Run `npm list`, `pnpm list`, or `yarn list` to view dependencies".to_string())
        } else {
            None
        };
        sections.push(DependencySection {
            ecosystem: "node".to_string(),
            source: DependencySource::PackageJson,
            entries: dep_entries,
            hint,
        });
    }

    if det.has_ecosystem("python")
        || det.has_ecosystem("uv")
        || det.has_ecosystem("poetry")
        || det.has_ecosystem("pdm")
        || det.has_ecosystem("hatch")
        || det.has_ecosystem("pipenv")
    {
        if entries.contains_file("requirements.txt") {
            let contents = std::fs::read_to_string(root.join("requirements.txt"))?;
            let dep_entries: Vec<String> = contents
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(str::to_string)
                .collect();
            sections.push(DependencySection {
                ecosystem: "python".to_string(),
                source: DependencySource::RequirementsTxt,
                entries: dep_entries,
                hint: None,
            });
        } else if entries.contains_file("pyproject.toml") {
            let contents = std::fs::read_to_string(root.join("pyproject.toml"))?;
            let dep_entries = parse_pyproject_deps(&contents);
            sections.push(DependencySection {
                ecosystem: "python".to_string(),
                source: DependencySource::PyprojectToml,
                entries: dep_entries,
                hint: None,
            });
        } else {
            sections.push(DependencySection {
                ecosystem: "python".to_string(),
                source: DependencySource::Pip,
                entries: Vec::new(),
                hint: Some("Run `pip list` to see installed packages".to_string()),
            });
        }
    }

    if det.has_ecosystem("go") && entries.contains_file("go.mod") {
        let contents = std::fs::read_to_string(root.join("go.mod"))?;
        let dep_entries = parse_go_mod_deps(&contents);
        sections.push(DependencySection {
            ecosystem: "go".to_string(),
            source: DependencySource::GoMod,
            entries: dep_entries,
            hint: None,
        });
    }

    if det.has_ecosystem("bundler") && entries.contains_file("Gemfile") {
        let contents = std::fs::read_to_string(root.join("Gemfile"))?;
        let dep_entries = parse_gemfile_deps(&contents);
        sections.push(DependencySection {
            ecosystem: "ruby".to_string(),
            source: DependencySource::Gemfile,
            entries: dep_entries,
            hint: None,
        });
    }

    if det.has_ecosystem("composer") && entries.contains_file("composer.json") {
        let contents = std::fs::read_to_string(root.join("composer.json"))?;
        let dep_entries = parse_composer_deps(&contents);
        sections.push(DependencySection {
            ecosystem: "php".to_string(),
            source: DependencySource::ComposerJson,
            entries: dep_entries,
            hint: None,
        });
    }

    Ok(DependencyReport {
        root: root.to_path_buf(),
        sections,
    })
}

fn parse_cargo_deps(contents: &str) -> Vec<String> {
    if let Ok(val) = toml::from_str::<toml::Value>(contents)
        && let Some(deps) = val.get("dependencies").and_then(|v| v.as_table())
    {
        return deps
            .iter()
            .map(|(k, v)| match v {
                toml::Value::String(ver) => format!("{k} = \"{ver}\""),
                toml::Value::Table(t) => {
                    if let Some(ver) = t.get("version").and_then(|x| x.as_str()) {
                        format!("{k} = \"{ver}\"")
                    } else if t.get("workspace").and_then(|x| x.as_bool()) == Some(true) {
                        format!("{k} (workspace)")
                    } else {
                        k.clone()
                    }
                }
                _ => k.clone(),
            })
            .collect();
    }
    Vec::new()
}

fn parse_package_json_deps(contents: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for section in ["dependencies", "devDependencies"] {
        if let Some(obj) = val.get(section).and_then(|v| v.as_object()) {
            for (k, v) in obj {
                let suffix = if section == "devDependencies" {
                    " (dev)"
                } else {
                    ""
                };
                if let Some(ver) = v.as_str() {
                    out.push(format!("{k}@{ver}{suffix}"));
                } else {
                    out.push(format!("{k}{suffix}"));
                }
            }
        }
    }
    out
}

fn parse_pyproject_deps(contents: &str) -> Vec<String> {
    let Ok(val) = toml::from_str::<toml::Value>(contents) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(arr) = val
        .get("project")
        .and_then(|p| p.get("dependencies"))
        .and_then(|d| d.as_array())
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                out.push(s.to_string());
            }
        }
    }
    if let Some(tbl) = val
        .get("tool")
        .and_then(|t| t.get("poetry"))
        .and_then(|p| p.get("dependencies"))
        .and_then(|d| d.as_table())
    {
        for (k, v) in tbl {
            if k == "python" {
                continue;
            }
            if let Some(ver) = v.as_str() {
                out.push(format!("{k} {ver}"));
            } else {
                out.push(k.clone());
            }
        }
    }
    out
}

fn parse_go_mod_deps(contents: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_require = false;
    for raw in contents.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("require") && line.contains('(') {
            in_require = true;
            continue;
        }
        if in_require {
            if line.starts_with(')') {
                in_require = false;
                continue;
            }
            out.push(line.to_string());
        } else if let Some(rest) = line.strip_prefix("require ") {
            out.push(rest.trim().to_string());
        }
    }
    out
}

fn parse_gemfile_deps(contents: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in contents.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("gem ") {
            let name = rest
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('\'')
                .trim_matches('"');
            if !name.is_empty() {
                out.push(name.to_string());
            }
        }
    }
    out
}

fn parse_composer_deps(contents: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(obj) = val.get("require").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(ver) = v.as_str() {
                out.push(format!("{k}: {ver}"));
            } else {
                out.push(k.clone());
            }
        }
    }
    out
}
