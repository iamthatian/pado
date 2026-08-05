//! Structured project health inspection.

use anyhow::{Context, Result};
use libpado::{ProjectType, RootEntries, detect_project_types_from_entries};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Severity of an individual project health check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
    Warning,
    Error,
}

/// Single health check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HealthCheck {
    pub status: HealthStatus,
    pub message: String,
}

/// Structured project health report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HealthReport {
    pub root: PathBuf,
    pub name: String,
    pub project_types: Vec<String>,
    pub checks: Vec<HealthCheck>,
}

impl HealthReport {
    /// Returns checks with [`HealthStatus::Ok`].
    pub fn ok_checks(&self) -> impl Iterator<Item = &HealthCheck> {
        self.checks
            .iter()
            .filter(|c| c.status == HealthStatus::Ok)
    }

    /// Returns checks with [`HealthStatus::Warning`] or [`HealthStatus::Error`].
    pub fn issues(&self) -> impl Iterator<Item = &HealthCheck> {
        self.checks
            .iter()
            .filter(|c| c.status != HealthStatus::Ok)
    }

    /// Returns `true` when no warnings or errors were recorded.
    pub fn is_healthy(&self) -> bool {
        self.issues().next().is_none()
    }
}

/// Scans `root` and produces a structured [`HealthReport`].
pub fn check_health(root: &Path) -> Result<HealthReport> {
    let entries = RootEntries::scan(root).context("failed to read project root")?;
    Ok(check_health_with_entries(root, &entries))
}

/// Produces a structured [`HealthReport`] from a pre-scanned [`RootEntries`] snapshot.
pub fn check_health_with_entries(root: &Path, entries: &RootEntries) -> HealthReport {
    let project_types = detect_project_types_from_entries(root, entries);
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();

    let mut checks = Vec::new();

    match libpado::vcs::detect_from_entries(entries) {
        Some(vcs_kind) => {
            checks.push(HealthCheck {
                status: HealthStatus::Ok,
                message: format!("{} repository", vcs_kind.display_name()),
            });
        }
        None if libpado::vcs::has_any_vcs_marker(entries) => {
            checks.push(HealthCheck {
                status: HealthStatus::Ok,
                message: "Version control repository".to_string(),
            });
        }
        None => {
            checks.push(HealthCheck {
                status: HealthStatus::Error,
                message: "No version control repository detected".to_string(),
            });
        }
    }

    if entries.contains(".gitignore")
        || entries.contains(".hgignore")
        || entries.contains(".ignore")
    {
        checks.push(HealthCheck {
            status: HealthStatus::Ok,
            message: "Ignore file present".to_string(),
        });
    } else {
        checks.push(HealthCheck {
            status: HealthStatus::Warning,
            message: "No ignore file (.gitignore / .hgignore / .ignore)".to_string(),
        });
    }

    for project_type in &project_types {
        match project_type {
            ProjectType::Rust => {
                if entries.contains("Cargo.lock") {
                    checks.push(HealthCheck {
                        status: HealthStatus::Ok,
                        message: "Cargo.lock present".to_string(),
                    });
                }
                if entries.contains("target") {
                    checks.push(HealthCheck {
                        status: HealthStatus::Ok,
                        message: "target directory exists".to_string(),
                    });
                }
            }
            ProjectType::Node => {
                if entries.contains("node_modules") {
                    checks.push(HealthCheck {
                        status: HealthStatus::Ok,
                        message: "node_modules present".to_string(),
                    });
                } else {
                    checks.push(HealthCheck {
                        status: HealthStatus::Warning,
                        message: "node_modules missing (run npm install?)".to_string(),
                    });
                }
                if entries.contains("package-lock.json") || entries.contains("yarn.lock") {
                    checks.push(HealthCheck {
                        status: HealthStatus::Ok,
                        message: "Lock file present".to_string(),
                    });
                }
            }
            ProjectType::Python => {
                if entries.contains(".venv") || entries.contains("venv") {
                    checks.push(HealthCheck {
                        status: HealthStatus::Ok,
                        message: "Virtual environment found".to_string(),
                    });
                } else {
                    checks.push(HealthCheck {
                        status: HealthStatus::Warning,
                        message: "No virtual environment detected".to_string(),
                    });
                }
            }
            _ => {}
        }
    }

    if entries.contains("README.md") || entries.contains("README") {
        checks.push(HealthCheck {
            status: HealthStatus::Ok,
            message: "README present".to_string(),
        });
    } else {
        checks.push(HealthCheck {
            status: HealthStatus::Warning,
            message: "No README file".to_string(),
        });
    }

    if entries.contains("LICENSE") || entries.contains("LICENSE.md") {
        checks.push(HealthCheck {
            status: HealthStatus::Ok,
            message: "LICENSE present".to_string(),
        });
    } else {
        checks.push(HealthCheck {
            status: HealthStatus::Warning,
            message: "No LICENSE file".to_string(),
        });
    }

    HealthReport {
        root: root.to_path_buf(),
        name,
        project_types: project_types
            .iter()
            .map(|t| t.as_str().to_string())
            .collect(),
        checks,
    }
}
