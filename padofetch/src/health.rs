//! Structured project health inspection backed by [`libpado::inspection`].
//!
//! Preserves backwards compatibility for `padofetch` library consumers while
//! eliminating misleading default violations (e.g. missing `node_modules`,
//! `.venv`, `.gitignore`, VCS, or `LICENSE`).

use anyhow::{Context, Result};
use libpado::RootEntries;
use libpado::inspection::{
    HealthConfig, InMemoryCache, InspectionOptions, NetworkMode, NoopTransport, Severity,
    inspect_project_health,
};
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
        self.checks.iter().filter(|c| c.status == HealthStatus::Ok)
    }

    /// Returns checks with [`HealthStatus::Warning`] or [`HealthStatus::Error`].
    pub fn issues(&self) -> impl Iterator<Item = &HealthCheck> {
        self.checks.iter().filter(|c| c.status != HealthStatus::Ok)
    }

    /// Returns `true` when no warnings or errors were recorded.
    pub fn is_healthy(&self) -> bool {
        self.issues().next().is_none()
    }
}

/// Scans `root` and produces a structured [`HealthReport`] via `libpado::inspection`.
pub fn check_health(root: &Path) -> Result<HealthReport> {
    let entries = RootEntries::scan(root).context("failed to read project root")?;
    Ok(check_health_with_entries(root, &entries))
}

/// Produces a structured [`HealthReport`] delegating to `libpado::inspection`.
pub fn check_health_with_entries(root: &Path, entries: &RootEntries) -> HealthReport {
    let opts = InspectionOptions {
        network_mode: NetworkMode::Local,
        include_vcs_status: false,
        ..Default::default()
    };
    let config = HealthConfig::default();
    let transport = NoopTransport;
    let cache = InMemoryCache::new();

    let mut checks = Vec::new();

    // Positive factual observations (never turning absent optional files into default errors)
    if let Some(vcs_kind) = libpado::vcs::detect_from_entries(entries) {
        checks.push(HealthCheck {
            status: HealthStatus::Ok,
            message: format!("{} repository", vcs_kind.display_name()),
        });
    } else if libpado::vcs::has_any_vcs_marker(entries) {
        checks.push(HealthCheck {
            status: HealthStatus::Ok,
            message: "Version control repository".to_string(),
        });
    }

    if entries.contains("README.md") || entries.contains("README") {
        checks.push(HealthCheck {
            status: HealthStatus::Ok,
            message: "README present".to_string(),
        });
    }

    if let Ok(out) = inspect_project_health(root, &config, &opts, &transport, &cache) {
        for finding in out.report.active_findings(None) {
            let status = match finding.severity {
                Severity::Error => HealthStatus::Error,
                Severity::Warning => HealthStatus::Warning,
                Severity::Info => HealthStatus::Ok,
            };
            checks.push(HealthCheck {
                status,
                message: finding.message.clone(),
            });
        }

        return HealthReport {
            root: out.report.project.root,
            name: out.report.project.name,
            project_types: out
                .report
                .project
                .ecosystems
                .iter()
                .map(|e| e.as_str().to_string())
                .collect(),
            checks,
        };
    }

    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();

    HealthReport {
        root: root.to_path_buf(),
        name,
        project_types: Vec::new(),
        checks,
    }
}
