//! Core data models and structured output contract for Pado project inspection.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::inspection::context::EcosystemId;
use crate::inspection::evidence::{Evidence, EvidenceId};

/// Current schema version for structured inspection reports.
pub const INSPECTION_SCHEMA_VERSION: u32 = 1;

/// Network execution mode governing remote provider access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkMode {
    /// Inspect local data only; do not read or write metadata cache.
    Local,
    /// Inspect local data and read existing metadata cache (default).
    #[default]
    Offline,
    /// Fetch missing or expired metadata from authorized providers.
    Online,
    /// Request fresh metadata from authorized providers, ignoring non-expired cache.
    Refresh,
    /// Plan external operations and report them without performing any network or subprocess I/O.
    DryRun,
}

impl NetworkMode {
    pub fn allows_network(self) -> bool {
        matches!(self, NetworkMode::Online | NetworkMode::Refresh)
    }

    pub fn allows_cache_read(self) -> bool {
        matches!(self, NetworkMode::Offline | NetworkMode::Online)
    }

    pub fn is_dry_run(self) -> bool {
        matches!(self, NetworkMode::DryRun)
    }
}

/// Execution status of an inspection check, provider, or overall run.
///
/// Separate from [`Severity`] so a failed or unreachable provider is never
/// silently converted into zero findings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatus {
    /// Requested inspection completed.
    #[default]
    Complete,
    /// Some requested data was unavailable.
    Partial,
    /// Capability does not support this input.
    Unsupported,
    /// Check is irrelevant to this project.
    NotApplicable,
    /// Policy disabled the check.
    Disabled,
    /// Required authorization is unavailable.
    Unauthorized,
    /// Provider or tool could not be reached.
    Unavailable,
    /// Only expired cached information was available.
    Stale,
    /// Inspection failed due to an error.
    Failed,
}

impl ExecutionStatus {
    pub fn is_complete(self) -> bool {
        matches!(
            self,
            ExecutionStatus::Complete
                | ExecutionStatus::NotApplicable
                | ExecutionStatus::Disabled
        )
    }
}

/// Diagnostic severity for policy-evaluated findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// Functional category of a health check or observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckCategory {
    Identity,
    Configuration,
    Toolchains,
    Lifecycle,
    Dependencies,
    Updates,
    Security,
    Licensing,
    Sources,
    Reproducibility,
    Repository,
    Ci,
    Releases,
    Maintenance,
    Integrity,
    Documentation,
    Environment,
    External,
}

impl CheckCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckCategory::Identity => "identity",
            CheckCategory::Configuration => "configuration",
            CheckCategory::Toolchains => "toolchains",
            CheckCategory::Lifecycle => "lifecycle",
            CheckCategory::Dependencies => "dependencies",
            CheckCategory::Updates => "updates",
            CheckCategory::Security => "security",
            CheckCategory::Licensing => "licensing",
            CheckCategory::Sources => "sources",
            CheckCategory::Reproducibility => "reproducibility",
            CheckCategory::Repository => "repository",
            CheckCategory::Ci => "ci",
            CheckCategory::Releases => "releases",
            CheckCategory::Maintenance => "maintenance",
            CheckCategory::Integrity => "integrity",
            CheckCategory::Documentation => "documentation",
            CheckCategory::Environment => "environment",
            CheckCategory::External => "external",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "identity" => Some(Self::Identity),
            "configuration" | "config" => Some(Self::Configuration),
            "toolchains" | "toolchain" => Some(Self::Toolchains),
            "lifecycle" => Some(Self::Lifecycle),
            "dependencies" | "deps" => Some(Self::Dependencies),
            "updates" | "outdated" => Some(Self::Updates),
            "security" | "audit" | "advisories" => Some(Self::Security),
            "licensing" | "licenses" | "license" => Some(Self::Licensing),
            "sources" => Some(Self::Sources),
            "reproducibility" => Some(Self::Reproducibility),
            "repository" | "repo" | "vcs" => Some(Self::Repository),
            "ci" => Some(Self::Ci),
            "releases" => Some(Self::Releases),
            "maintenance" => Some(Self::Maintenance),
            "integrity" => Some(Self::Integrity),
            "documentation" | "docs" => Some(Self::Documentation),
            "environment" | "env" => Some(Self::Environment),
            "external" | "custom" => Some(Self::External),
            _ => None,
        }
    }
}

/// Identifies the entity an observation or finding applies to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DiagnosticSubject {
    Project {
        name: String,
        root: PathBuf,
    },
    Package {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        purl: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ecosystem: Option<EcosystemId>,
    },
    File {
        path: PathBuf,
    },
    Toolchain {
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        required: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        selected: Option<String>,
    },
    Repository {
        #[serde(skip_serializing_if = "Option::is_none")]
        vcs: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    Custom {
        label: String,
    },
}

/// Factual observation collected during inspection, prior to policy judgment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub id: String,
    pub category: CheckCategory,
    pub subject: DiagnosticSubject,
    pub summary: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<EvidenceId>,
}

/// Policy-derived diagnostic finding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub rule_id: String,
    pub category: CheckCategory,
    pub severity: Severity,
    pub subject: DiagnosticSubject,
    pub message: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub details: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<EvidenceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppressed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppression_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exception_expires: Option<String>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Stable project identity included in every inspection report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef {
    pub name: String,
    pub root: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<PathBuf>,
    #[serde(default)]
    pub ecosystems: Vec<EcosystemId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vcs: Option<String>,
    #[serde(default)]
    pub workspace_members: usize,
}

/// Snapshot metadata recording when and on what inputs an inspection ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotMeta {
    pub inspected_at: DateTime<Utc>,
    pub network_mode: NetworkMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default)]
    pub dirty: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub input_fingerprints: BTreeMap<String, String>,
}

/// Tracks what was and was not inspected so gaps are explicit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageReport {
    pub declared_packages: usize,
    pub resolved_packages: usize,
    pub advisory_checked: usize,
    pub advisory_unchecked: usize,
    pub metadata_checked: usize,
    pub metadata_unchecked: usize,
    pub toolchains_detected: usize,
    pub toolchains_probed: usize,
    #[serde(default)]
    pub unsupported_components: usize,
    #[serde(default)]
    pub unresolved_components: usize,
    #[serde(default)]
    pub skipped_components: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_reasons: Vec<String>,
}

/// Execution state and freshness for an individual provider or adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub status: ExecutionStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<String>,
    #[serde(default)]
    pub requests_made: usize,
    #[serde(default)]
    pub cache_hits: usize,
}

/// Aggregate finding counts and overall status.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportSummary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    pub suppressed: usize,
    pub observations: usize,
    pub status: ExecutionStatus,
}

/// Planned external operation reported in `--dry-run` mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedOperation {
    pub provider: String,
    pub action: String,
    pub target: String,
    pub reason: String,
}

/// Versioned top-level inspection report for a single project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectionReport {
    pub schema_version: u32,
    pub project: ProjectRef,
    pub snapshot: SnapshotMeta,
    #[serde(default)]
    pub observations: Vec<Observation>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    pub coverage: CoverageReport,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planned_operations: Vec<PlannedOperation>,
    pub summary: ReportSummary,
    pub complete: bool,
}

impl InspectionReport {
    /// Recomputes `summary` and `complete` from `findings`, `observations`, and `providers`.
    pub fn finalize(&mut self) {
        let mut errors = 0;
        let mut warnings = 0;
        let mut infos = 0;
        let mut suppressed = 0;

        for f in &self.findings {
            if f.suppressed {
                suppressed += 1;
                continue;
            }
            match f.severity {
                Severity::Error => errors += 1,
                Severity::Warning => warnings += 1,
                Severity::Info => infos += 1,
            }
        }

        let any_failed = self
            .providers
            .values()
            .any(|p| matches!(p.status, ExecutionStatus::Failed));
        let any_incomplete = self.providers.values().any(|p| !p.status.is_complete())
            || self.coverage.advisory_unchecked > 0
            || self.coverage.metadata_unchecked > 0
            || self.coverage.unsupported_components > 0
            || self.coverage.unresolved_components > 0
            || self.coverage.skipped_components > 0;

        let status = if any_failed || any_incomplete {
            ExecutionStatus::Partial
        } else {
            ExecutionStatus::Complete
        };

        self.complete = !any_failed && !any_incomplete;
        self.summary = ReportSummary {
            errors,
            warnings,
            infos,
            suppressed,
            observations: self.observations.len(),
            status,
        };
    }

    /// Returns active (non-suppressed) findings matching an optional minimum severity.
    pub fn active_findings(&self, min_severity: Option<Severity>) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|f| !f.suppressed)
            .filter(|f| min_severity.is_none_or(|min| f.severity >= min))
            .collect()
    }
}

/// Exit-code policy for automated CLI consumers.
///
/// Precedence when multiple conditions trigger:
/// - `2`: invalid invocation or configuration (handled before evaluation)
/// - `1`: active findings meet or exceed `fail_on` severity threshold
/// - `3`: inspection is incomplete when `require_complete` is set
/// - `0`: otherwise
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExitCodePolicy {
    pub fail_on: Option<Severity>,
    pub require_complete: bool,
}

impl ExitCodePolicy {
    pub fn evaluate(&self, report: &InspectionReport) -> i32 {
        if let Some(threshold) = self.fail_on {
            let violated = report
                .findings
                .iter()
                .any(|f| !f.suppressed && f.severity >= threshold);
            if violated {
                return 1;
            }
        }
        if self.require_complete && !report.complete {
            return 3;
        }
        0
    }
}
