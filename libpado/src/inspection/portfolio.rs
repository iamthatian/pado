//! Cross-project portfolio intelligence with global remote lookup deduplication.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::inspection::cache::IntelligenceCache;
use crate::inspection::engine::{InspectionOptions, InspectionOutput, inspect_project_health};
use crate::inspection::inventory::PackageSource;
use crate::inspection::model::{
    CheckCategory, INSPECTION_SCHEMA_VERSION, InspectionReport, NetworkMode,
};
use crate::inspection::policy::HealthConfig;
use crate::inspection::transport::HttpTransport;

/// Global deduplication statistics across a portfolio inspection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeduplicationStats {
    pub package_occurrences: usize,
    pub unique_package_versions: usize,
    pub remote_requests_made: usize,
    pub cache_hits: usize,
}

/// High-level portfolio summary across all inspected projects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortfolioSummary {
    pub total_projects: usize,
    pub projects_needing_attention: usize,
    pub incomplete_projects: usize,
    pub total_errors: usize,
    pub total_warnings: usize,
    pub projects_with_vulnerabilities: usize,
    pub projects_with_failed_ci: usize,
    pub projects_with_toolchain_issues: usize,
    pub projects_with_unsupported_runtimes: usize,
    pub projects_with_outdated_deps: usize,
}

/// Versioned portfolio inspection report aggregating all selected tracked projects.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioReport {
    pub schema_version: u32,
    pub inspected_at: DateTime<Utc>,
    pub network_mode: NetworkMode,
    pub projects: Vec<InspectionReport>,
    pub summary: PortfolioSummary,
    pub deduplication: DeduplicationStats,
    pub complete: bool,
}

/// Full portfolio inspection output retaining per-project inventories and reports.
pub struct PortfolioOutput {
    pub report: PortfolioReport,
    pub details: Vec<InspectionOutput>,
}

/// Inspects a collection of project roots, deduplicating remote metadata/advisory
/// lookups through the shared `cache` while preserving per-project findings.
pub fn inspect_portfolio(
    roots: &[PathBuf],
    global_config: &HealthConfig,
    options: &InspectionOptions,
    transport: &dyn HttpTransport,
    cache: &dyn IntelligenceCache,
) -> PortfolioOutput {
    let mut details = Vec::with_capacity(roots.len());
    let mut reports = Vec::with_capacity(roots.len());
    let mut summary = PortfolioSummary {
        total_projects: roots.len(),
        ..Default::default()
    };
    let mut dedup = DeduplicationStats::default();
    let mut unique_purls: BTreeSet<String> = BTreeSet::new();
    let mut all_complete = true;

    for root in roots {
        if !root.exists() {
            continue;
        }
        match inspect_project_health(root, global_config, options, transport, cache) {
            Ok(out) => {
                // Accumulate deduplication metrics
                for comp in &out.inventory.components {
                    if comp.package.source == PackageSource::Workspace {
                        continue;
                    }
                    dedup.package_occurrences += 1;
                    if let Some(ref purl) = comp.package.purl {
                        unique_purls.insert(purl.as_str().to_string());
                    }
                }
                for p in out.report.providers.values() {
                    dedup.remote_requests_made += p.requests_made;
                    dedup.cache_hits += p.cache_hits;
                }

                // Accumulate portfolio summary
                if !out.report.complete {
                    summary.incomplete_projects += 1;
                    all_complete = false;
                }
                summary.total_errors += out.report.summary.errors;
                summary.total_warnings += out.report.summary.warnings;
                if out.report.summary.errors > 0 || out.report.summary.warnings > 0 {
                    summary.projects_needing_attention += 1;
                }

                let active = out.report.active_findings(None);
                if active.iter().any(|f| f.category == CheckCategory::Security) {
                    summary.projects_with_vulnerabilities += 1;
                }
                if active.iter().any(|f| f.rule_id == "ci.failed") {
                    summary.projects_with_failed_ci += 1;
                }
                if active.iter().any(|f| {
                    matches!(
                        f.rule_id.as_str(),
                        "toolchain.incompatible" | "toolchain.missing"
                    )
                }) {
                    summary.projects_with_toolchain_issues += 1;
                }
                if active.iter().any(|f| f.rule_id == "toolchain.unsupported") {
                    summary.projects_with_unsupported_runtimes += 1;
                }
                if active.iter().any(|f| f.rule_id == "dependency.outdated") {
                    summary.projects_with_outdated_deps += 1;
                }

                reports.push(out.report.clone());
                details.push(out);
            }
            Err(_) => {
                summary.incomplete_projects += 1;
                all_complete = false;
            }
        }
    }

    dedup.unique_package_versions = unique_purls.len();

    let report = PortfolioReport {
        schema_version: INSPECTION_SCHEMA_VERSION,
        inspected_at: Utc::now(),
        network_mode: options.network_mode,
        projects: reports,
        summary,
        deduplication: dedup,
        complete: all_complete,
    };

    PortfolioOutput { report, details }
}
