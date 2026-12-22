//! Central project inspection orchestrator.
//!
//! Coordinates local extractors, toolchains, VCS/forge metadata, remote intelligence
//! providers, external adapters, and policy evaluation into a versioned [`InspectionReport`].

use chrono::Utc;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::config::ProjectConfig;
use crate::inspection::adapters;
use crate::inspection::cache::IntelligenceCache;
use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    DependencyInventory, PackageSource, ResolvedComponent, extract_project_inventory, sbom,
};
use crate::inspection::model::{
    CheckCategory, CoverageReport, DiagnosticSubject, ExecutionStatus, Finding,
    INSPECTION_SCHEMA_VERSION, InspectionReport, NetworkMode, Observation, ProjectRef,
    ProviderStatus, ReportSummary, Severity, SnapshotMeta,
};
use crate::inspection::policy::{HealthConfig, LicenseEvaluation, PolicyEngine, RuleAction};
use crate::inspection::providers::deps_dev;
use crate::inspection::providers::endoflife;
use crate::inspection::providers::forge::{self, CiStatus, ForgeCiReport, ForgeKind, ForgeRepoRef};
use crate::inspection::providers::osv::{self, NormalizedAdvisory};
use crate::inspection::providers::registries;
use crate::inspection::providers::security_enrichment;
use crate::inspection::providers::{
    MetadataProviderRoute, ProviderRuntime, is_public_lookup_allowed, route_metadata_provider,
};
use crate::inspection::toolchains::{
    ToolchainEntry, ToolchainStatus, extract_toolchain_requirements, probe_toolchains,
};
use crate::inspection::transport::HttpTransport;
use crate::inspection::versioning::{UpdateCandidate, analyze_updates};
use crate::vcs::{CheckState, Revision, VcsStatusOptions, inspect_metadata, inspect_vcs_status};

/// Options controlling a single project inspection run.
#[derive(Debug, Clone, Default)]
pub struct InspectionOptions {
    pub network_mode: NetworkMode,
    /// Optional category filter (`--only security,toolchains`). `None` runs all categories.
    pub only_categories: Option<Vec<CheckCategory>>,
    pub allow_toolchain_probes: bool,
    pub allow_external_tools: bool,
    pub allow_repo_checks: bool,
    pub from_sbom: Option<PathBuf>,
    pub use_syft: bool,
    pub use_osv_scanner: bool,
    pub include_vcs_status: bool,
    pub date_override: Option<chrono::NaiveDate>,
}

impl InspectionOptions {
    pub fn includes(&self, cat: CheckCategory) -> bool {
        self.only_categories
            .as_ref()
            .is_none_or(|list| list.is_empty() || list.contains(&cat))
    }
}

/// Complete structured output of an inspection run, including rich domain artifacts
/// alongside the versioned [`InspectionReport`].
#[derive(Debug, Clone)]
pub struct InspectionOutput {
    pub report: InspectionReport,
    pub inventory: DependencyInventory,
    pub updates: Vec<UpdateCandidate>,
    pub toolchains: Vec<ToolchainEntry>,
    pub advisories: BTreeMap<String, Vec<NormalizedAdvisory>>,
    pub ci: Option<ForgeCiReport>,
}

/// Inspects a single project root using the provided configuration, transport, and cache.
pub fn inspect_project_health(
    root: &Path,
    global_config: &HealthConfig,
    options: &InspectionOptions,
    transport: &dyn HttpTransport,
    cache: &dyn IntelligenceCache,
) -> Result<InspectionOutput, String> {
    let ctx = ProjectContext::discover(root)
        .map_err(|e| format!("failed to scan project root '{}': {e}", root.display()))?;

    let mut evidence = EvidenceStore::new();
    let mut observations: Vec<Observation> = Vec::new();
    let mut raw_findings: Vec<(Finding, RuleAction)> = Vec::new();
    let mut providers: BTreeMap<String, ProviderStatus> = BTreeMap::new();
    let mut coverage = CoverageReport::default();

    // 1. Load .pado.toml (record error finding if malformed, never panic)
    let project_cfg = match ProjectConfig::load(root) {
        Ok(cfg) => cfg,
        Err(err) => {
            let ev = evidence.add(
                EvidenceKind::ConfigFile {
                    path: root.join(".pado.toml"),
                },
                None,
            );
            raw_findings.push((
                Finding {
                    rule_id: "config.invalid".to_string(),
                    category: CheckCategory::Configuration,
                    severity: Severity::Error,
                    subject: DiagnosticSubject::File {
                        path: root.join(".pado.toml"),
                    },
                    message: format!("Invalid .pado.toml configuration: {err}"),
                    details: serde_json::Value::Null,
                    evidence: vec![ev],
                    explanation: Some("Fix syntax or schema errors in .pado.toml.".to_string()),
                    suppressed: false,
                    suppression_reason: None,
                    exception_expires: None,
                },
                RuleAction::Error,
            ));
            None
        }
    };

    let mut policy = PolicyEngine::new(
        global_config.clone(),
        project_cfg.as_ref().and_then(|c| c.health.clone()),
    );
    if let Some(d) = options.date_override {
        policy = policy.with_date(d);
    }

    // 2. Project identity observation
    observations.push(Observation {
        id: "identity.project".to_string(),
        category: CheckCategory::Identity,
        subject: DiagnosticSubject::Project {
            name: ctx.name.clone(),
            root: ctx.root.clone(),
        },
        summary: format!(
            "Detected project '{}' with ecosystems: [{}]",
            ctx.name,
            ctx.ecosystems
                .iter()
                .map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        data: serde_json::json!({
            "ecosystems": ctx.ecosystems,
            "workspace_members": ctx.workspace.as_ref().map(|w| w.declared_members.len()).unwrap_or(0),
        }),
        evidence: Vec::new(),
    });

    // 3. Optional documentation/license file checks (disabled by default in HealthConfig!)
    if options.includes(CheckCategory::Documentation) {
        let has_readme = ctx.entries.contains("README.md")
            || ctx.entries.contains("README")
            || ctx.entries.contains("README.rst")
            || ctx.entries.contains("README.txt");
        if !has_readme {
            raw_findings.push((
                Finding {
                    rule_id: "documentation.readme_missing".to_string(),
                    category: CheckCategory::Documentation,
                    severity: Severity::Info,
                    subject: DiagnosticSubject::Project {
                        name: ctx.name.clone(),
                        root: ctx.root.clone(),
                    },
                    message: "No README file detected at project root".to_string(),
                    details: serde_json::Value::Null,
                    evidence: Vec::new(),
                    explanation: None,
                    suppressed: false,
                    suppression_reason: None,
                    exception_expires: None,
                },
                RuleAction::Off,
            ));
        }
    }

    if options.includes(CheckCategory::Licensing) {
        let has_license = ctx.entries.contains("LICENSE")
            || ctx.entries.contains("LICENSE.md")
            || ctx.entries.contains("LICENSE.txt")
            || ctx.entries.contains("LICENSE-MIT")
            || ctx.entries.contains("LICENSE-APACHE");
        if !has_license {
            raw_findings.push((
                Finding {
                    rule_id: "license.missing".to_string(),
                    category: CheckCategory::Licensing,
                    severity: Severity::Info,
                    subject: DiagnosticSubject::Project {
                        name: ctx.name.clone(),
                        root: ctx.root.clone(),
                    },
                    message: "No LICENSE file detected at project root".to_string(),
                    details: serde_json::Value::Null,
                    evidence: Vec::new(),
                    explanation: None,
                    suppressed: false,
                    suppression_reason: None,
                    exception_expires: None,
                },
                RuleAction::Off,
            ));
        }
    }

    // 4. Dependency inventory extraction (native, SBOM import, or Syft)
    let want_deps = options.includes(CheckCategory::Dependencies)
        || options.includes(CheckCategory::Updates)
        || options.includes(CheckCategory::Security)
        || options.includes(CheckCategory::Licensing)
        || options.includes(CheckCategory::Sources)
        || options.includes(CheckCategory::Reproducibility)
        || options.includes(CheckCategory::Integrity);

    let mut inventory = if want_deps {
        if let Some(ref sbom_path) = options.from_sbom {
            match sbom::import_sbom_file(sbom_path, &mut evidence) {
                Ok(inv) => inv,
                Err(err) => {
                    raw_findings.push((
                        Finding {
                            rule_id: "manifest.invalid".to_string(),
                            category: CheckCategory::Configuration,
                            severity: Severity::Error,
                            subject: DiagnosticSubject::File {
                                path: sbom_path.clone(),
                            },
                            message: err,
                            details: serde_json::Value::Null,
                            evidence: Vec::new(),
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        },
                        RuleAction::Error,
                    ));
                    DependencyInventory::default()
                }
            }
        } else if options.use_syft
            && (options.allow_external_tools || global_config.allow_external_tools)
        {
            match adapters::extract_with_syft(&ctx, &mut evidence, 60) {
                Ok(inv) => inv,
                Err(err) => {
                    providers.insert(
                        "syft".to_string(),
                        ProviderStatus {
                            status: ExecutionStatus::Failed,
                            message: Some(err),
                            freshness: None,
                            requests_made: 0,
                            cache_hits: 0,
                        },
                    );
                    extract_project_inventory(&ctx, &mut evidence)
                }
            }
        } else {
            extract_project_inventory(&ctx, &mut evidence)
        }
    } else {
        DependencyInventory::default()
    };

    // Invoke configured custom declarative extractors (safe static file reads, no subprocesses)
    if want_deps {
        let project_extractors = project_cfg
            .as_ref()
            .and_then(|c| c.health.as_ref())
            .map(|h| h.extractors.as_slice())
            .unwrap_or(&[]);
        for ext in global_config.extractors.iter().chain(project_extractors) {
            let custom_inv = ext.extract(&ctx.root, &ctx.name, &mut evidence);
            if !custom_inv.is_empty() || !custom_inv.diagnostics.is_empty() {
                inventory.merge(custom_inv);
            }
        }
    }

    for diag in &inventory.diagnostics {
        raw_findings.push((
            Finding {
                rule_id: diag.rule_id.clone(),
                category: CheckCategory::Configuration,
                severity: if diag.is_error {
                    Severity::Error
                } else {
                    Severity::Warning
                },
                subject: diag.path.clone().map_or_else(
                    || DiagnosticSubject::Project {
                        name: ctx.name.clone(),
                        root: ctx.root.clone(),
                    },
                    |path| DiagnosticSubject::File { path },
                ),
                message: diag.message.clone(),
                details: serde_json::Value::Null,
                evidence: Vec::new(),
                explanation: None,
                suppressed: false,
                suppression_reason: None,
                exception_expires: None,
            },
            if diag.is_error {
                RuleAction::Error
            } else {
                RuleAction::Warning
            },
        ));
    }

    coverage.declared_packages = inventory.declarations.len();
    coverage.resolved_packages = inventory
        .components
        .iter()
        .filter(|c| c.package.source != PackageSource::Workspace)
        .count();
    coverage.unresolved_components = inventory
        .components
        .iter()
        .filter(|c| c.package.source != PackageSource::Workspace && c.package.version.is_none())
        .count();
    if coverage.declared_packages > 0 && coverage.resolved_packages == 0 {
        coverage.unresolved_components += coverage.declared_packages;
    }

    // Check unknown dependency sources if requested
    if options.includes(CheckCategory::Sources) {
        for comp in &inventory.components {
            if matches!(comp.package.source, PackageSource::Unknown) {
                raw_findings.push((
                    Finding {
                        rule_id: "dependency.unknown_source".to_string(),
                        category: CheckCategory::Sources,
                        severity: Severity::Warning,
                        subject: DiagnosticSubject::Package {
                            name: comp.package.name.clone(),
                            version: comp.package.version.clone(),
                            purl: comp.package.purl.as_ref().map(|p| p.as_str().to_string()),
                            ecosystem: Some(comp.package.ecosystem.clone()),
                        },
                        message: format!(
                            "Dependency '{}' has an unknown package source",
                            comp.package.name
                        ),
                        details: serde_json::Value::Null,
                        evidence: comp.evidence.clone(),
                        explanation: None,
                        suppressed: false,
                        suppression_reason: None,
                        exception_expires: None,
                    },
                    RuleAction::Warning,
                ));
            }
        }
    }

    // 5. Toolchain extraction & opt-in probing
    let mut toolchains = if options.includes(CheckCategory::Toolchains)
        || options.includes(CheckCategory::Lifecycle)
    {
        let mut tcs = extract_toolchain_requirements(&ctx, &mut evidence);
        coverage.toolchains_detected = tcs.len();
        if options.allow_toolchain_probes || global_config.allow_toolchain_probes {
            probe_toolchains(&mut tcs, &ctx.root);
            coverage.toolchains_probed = tcs.len();
        }
        for tc in &tcs {
            match tc.status {
                ToolchainStatus::Mismatch => {
                    raw_findings.push((
                        Finding {
                            rule_id: "toolchain.incompatible".to_string(),
                            category: CheckCategory::Toolchains,
                            severity: Severity::Warning,
                            subject: DiagnosticSubject::Toolchain {
                                tool: tc.tool.clone(),
                                required: Some(tc.required.clone()),
                                selected: tc.selected.clone(),
                            },
                            message: format!(
                                "Toolchain '{}' version {} does not match required {}",
                                tc.tool,
                                tc.selected.as_deref().unwrap_or("unknown"),
                                tc.required
                            ),
                            details: serde_json::json!({
                                "required": tc.required,
                                "selected": tc.selected,
                            }),
                            evidence: vec![tc.evidence.clone()],
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        },
                        RuleAction::Warning,
                    ));
                }
                ToolchainStatus::Missing => {
                    raw_findings.push((
                        Finding {
                            rule_id: "toolchain.missing".to_string(),
                            category: CheckCategory::Environment,
                            severity: Severity::Warning,
                            subject: DiagnosticSubject::Toolchain {
                                tool: tc.tool.clone(),
                                required: Some(tc.required.clone()),
                                selected: None,
                            },
                            message: format!(
                                "Required toolchain '{}' ({}) is not installed or not on PATH",
                                tc.tool, tc.required
                            ),
                            details: serde_json::json!({ "required": tc.required }),
                            evidence: vec![tc.evidence.clone()],
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        },
                        RuleAction::Warning,
                    ));
                }
                _ => {}
            }
        }
        tcs
    } else {
        Vec::new()
    };

    // 6. Local VCS inspection
    let mut head_commit: Option<String> = None;
    let mut head_branch: Option<String> = None;
    let mut remote_url: Option<String> = None;
    let mut worktree_dirty: Option<bool> = None;

    if ctx.vcs.is_some()
        && (options.include_vcs_status
            || options.includes(CheckCategory::Repository)
            || options.includes(CheckCategory::Ci))
    {
        if let Ok(Some(meta)) = inspect_metadata(&ctx.root) {
            remote_url = meta.remote_url;
        }
        let vcs_opts = VcsStatusOptions {
            include_dirty: true,
            include_untracked: false,
            include_upstream: false,
        };
        if let Ok(Some(vcs_report)) = inspect_vcs_status(&ctx.root, vcs_opts) {
            if let Some(ref rev) = vcs_report.revision {
                match rev {
                    Revision::Git { branch, commit, .. } => {
                        head_branch = branch.clone();
                        head_commit = commit.clone();
                    }
                    Revision::Jujutsu { commit_id, .. } => {
                        head_commit = Some(commit_id.clone());
                    }
                    _ => {}
                }
            }
            let is_dirty = matches!(vcs_report.tracked_dirty, CheckState::Known(true))
                || matches!(vcs_report.has_untracked, CheckState::Known(true));
            worktree_dirty = Some(is_dirty);

            let vcs_ev = evidence.add(
                EvidenceKind::VcsState {
                    vcs: vcs_report.vcs.as_str().to_string(),
                    revision: head_commit.clone(),
                },
                None,
            );

            observations.push(Observation {
                id: "repository.state".to_string(),
                category: CheckCategory::Repository,
                subject: DiagnosticSubject::Repository {
                    vcs: Some(vcs_report.vcs.as_str().to_string()),
                    branch: head_branch.clone(),
                    commit: head_commit.clone(),
                },
                summary: format!(
                    "{} repository (branch: {}, dirty: {})",
                    vcs_report.vcs.display_name(),
                    head_branch.as_deref().unwrap_or("detached"),
                    is_dirty
                ),
                data: serde_json::json!({
                    "branch": head_branch,
                    "commit": head_commit,
                    "dirty": is_dirty,
                }),
                evidence: vec![vcs_ev.clone()],
            });

            if is_dirty && options.includes(CheckCategory::Repository) {
                raw_findings.push((
                    Finding {
                        rule_id: "repository.dirty".to_string(),
                        category: CheckCategory::Repository,
                        severity: Severity::Info,
                        subject: DiagnosticSubject::Repository {
                            vcs: Some(vcs_report.vcs.as_str().to_string()),
                            branch: head_branch.clone(),
                            commit: head_commit.clone(),
                        },
                        message: "Working tree has uncommitted changes".to_string(),
                        details: serde_json::Value::Null,
                        evidence: vec![vcs_ev],
                        explanation: None,
                        suppressed: false,
                        suppression_reason: None,
                        exception_expires: None,
                    },
                    RuleAction::Info,
                ));
            }
        }
    }

    // 7. Remote Providers
    let mut runtime = ProviderRuntime::new(
        transport,
        cache,
        options.network_mode,
        global_config.cache.stale_if_error,
        global_config.network_limits.request_timeout_secs(),
    );

    let mut updates: Vec<UpdateCandidate> = Vec::new();
    let mut advisories: BTreeMap<String, Vec<NormalizedAdvisory>> = BTreeMap::new();
    let mut ci_report: Option<ForgeCiReport> = None;

    // 7a. OSV vulnerability lookup (strictly public resolved packages only!)
    if options.includes(CheckCategory::Security) && policy.provider_enabled("osv") {
        if options.use_osv_scanner
            && (options.allow_external_tools || global_config.allow_external_tools)
        {
            match adapters::scan_with_osv_scanner(&ctx, &mut evidence, 60, options.network_mode) {
                Ok(items) => {
                    for (pkg_name, adv) in items {
                        advisories.entry(pkg_name).or_default().push(adv);
                    }
                    enrich_advisories_kev_epss(
                        &mut runtime,
                        &policy,
                        &mut advisories,
                        &mut providers,
                    );
                    for (pkg_name, adv_list) in &advisories {
                        for adv in adv_list {
                            emit_advisory_finding(
                                pkg_name,
                                None,
                                None,
                                None,
                                adv,
                                &mut evidence,
                                &mut raw_findings,
                            );
                        }
                    }
                    providers.insert(
                        "osv-scanner".to_string(),
                        ProviderStatus {
                            status: ExecutionStatus::Complete,
                            message: None,
                            freshness: Some("live".to_string()),
                            requests_made: 0,
                            cache_hits: 0,
                        },
                    );
                }
                Err(err) => {
                    providers.insert(
                        "osv-scanner".to_string(),
                        ProviderStatus {
                            status: ExecutionStatus::Failed,
                            message: Some(err),
                            freshness: None,
                            requests_made: 0,
                            cache_hits: 0,
                        },
                    );
                }
            }
        } else {
            let mut public_purls: Vec<String> = Vec::new();
            let mut purl_to_comp: BTreeMap<String, &ResolvedComponent> = BTreeMap::new();
            let mut private_skipped = 0usize;

            for comp in &inventory.components {
                if comp.package.source == PackageSource::Workspace {
                    continue;
                }
                if !is_public_lookup_allowed(comp) {
                    private_skipped += 1;
                    continue;
                }
                if let Some(ref purl) = comp.package.purl {
                    let s = purl.as_str().to_string();
                    if let std::collections::btree_map::Entry::Vacant(e) =
                        purl_to_comp.entry(s.clone())
                    {
                        public_purls.push(s);
                        e.insert(comp);
                    }
                }
            }

            if private_skipped > 0 {
                coverage.skipped_components += private_skipped;
                coverage.skipped_reasons.push(format!(
                    "{private_skipped} private/local/unversioned component(s) withheld from public providers"
                ));
            }

            let reqs_before = runtime.requests_made;
            let hits_before = runtime.cache_hits;
            let base_url = global_config
                .providers
                .get("osv")
                .and_then(|p| p.base_url.as_deref());
            let osv_res = osv::query_batch_purls(
                &mut runtime,
                base_url,
                &public_purls,
                policy.provider_ttl_secs("osv"),
            );

            coverage.advisory_checked = osv_res.advisories_by_purl.len();
            if osv_res.status != ExecutionStatus::Disabled {
                coverage.advisory_unchecked = osv_res.unchecked_purls.len();
            }

            advisories = osv_res.advisories_by_purl;
            enrich_advisories_kev_epss(&mut runtime, &policy, &mut advisories, &mut providers);

            for (purl, adv_list) in &advisories {
                let comp = purl_to_comp.get(purl).copied();
                for adv in adv_list {
                    emit_advisory_finding(
                        comp.map(|c| c.package.name.as_str()).unwrap_or(purl),
                        comp.and_then(|c| c.package.version.as_deref()),
                        Some(purl.as_str()),
                        comp.map(|c| c.package.ecosystem.clone()),
                        adv,
                        &mut evidence,
                        &mut raw_findings,
                    );
                }
            }

            providers.insert(
                "osv".to_string(),
                ProviderStatus {
                    status: osv_res.status,
                    message: osv_res.message,
                    freshness: None,
                    requests_made: runtime.requests_made - reqs_before,
                    cache_hits: runtime.cache_hits - hits_before,
                },
            );
        }
    }

    // 7b. Metadata, updates, deprecation, and license enrichment via capability-based provider routing
    // (deps.dev, native registries, Terraform Registry, and OCI Distribution v2).
    if options.includes(CheckCategory::Updates)
        || options.includes(CheckCategory::Licensing)
        || options.includes(CheckCategory::Maintenance)
    {
        let deps_dev_base_url = global_config
            .providers
            .get("deps-dev")
            .and_then(|p| p.base_url.as_deref());
        let deps_dev_ttl = policy.provider_ttl_secs("deps-dev");

        // Map declared requirement per (ecosystem, name)
        let mut declared_reqs: BTreeMap<(EcosystemId, String), String> = BTreeMap::new();
        for decl in &inventory.declarations {
            if let Some(ref req) = decl.requirement {
                declared_reqs
                    .entry((decl.package.ecosystem.clone(), decl.package.name.clone()))
                    .or_insert_with(|| req.clone());
            }
        }

        let mut seen_pkgs: BTreeSet<(EcosystemId, String, String)> = BTreeSet::new();
        let mut routed_status: BTreeMap<String, (ExecutionStatus, Option<String>, usize, usize)> =
            BTreeMap::new();

        for comp in &mut inventory.components {
            if !is_public_lookup_allowed(comp) {
                continue;
            }
            // Update checks target direct dependencies to avoid noisy transitive upgrade hints,
            // while license and maintenance metadata enrichment inspects transitive dependencies too.
            let check_updates_for_comp = comp.direct && options.includes(CheckCategory::Updates);
            let check_meta_for_comp = options.includes(CheckCategory::Licensing)
                || options.includes(CheckCategory::Maintenance);
            if !check_updates_for_comp && !check_meta_for_comp {
                continue;
            }
            let Some(ref resolved_ver) = comp.package.version else {
                continue;
            };
            let key = (
                comp.package.ecosystem.clone(),
                comp.package.name.clone(),
                resolved_ver.clone(),
            );
            if !seen_pkgs.insert(key) {
                continue;
            }

            let route = route_metadata_provider(comp, &policy);
            match route {
                MetadataProviderRoute::DepsDev => {
                    let reqs_before = runtime.requests_made;
                    let hits_before = runtime.cache_hits;
                    let entry = routed_status.entry("deps.dev".to_string()).or_insert((
                        ExecutionStatus::Complete,
                        None,
                        0,
                        0,
                    ));

                    if check_updates_for_comp {
                        match deps_dev::fetch_package_versions(
                            &mut runtime,
                            deps_dev_base_url,
                            &comp.package.ecosystem,
                            &comp.package.name,
                            deps_dev_ttl,
                        ) {
                            Ok(pkg_info) => {
                                coverage.metadata_checked += 1;
                                let decl_req = declared_reqs
                                    .get(&(
                                        comp.package.ecosystem.clone(),
                                        comp.package.name.clone(),
                                    ))
                                    .map(String::as_str);
                                let cand = analyze_updates(
                                    &comp.package.ecosystem,
                                    &comp.package.name,
                                    decl_req,
                                    resolved_ver,
                                    &pkg_info.versions,
                                    pkg_info.default_version.as_deref(),
                                );
                                if !cand.comparison_supported {
                                    coverage.unsupported_components += 1;
                                }
                                emit_update_finding_if_needed(
                                    comp,
                                    resolved_ver,
                                    &cand,
                                    "deps.dev",
                                    pkg_info.freshness,
                                    &mut evidence,
                                    &mut raw_findings,
                                );
                                updates.push(cand);
                            }
                            Err((ExecutionStatus::Unsupported | ExecutionStatus::Disabled, _)) => {}
                            Err((st, msg)) => {
                                coverage.metadata_unchecked += 1;
                                if entry.0 == ExecutionStatus::Complete {
                                    entry.0 = st;
                                    entry.1 = Some(msg);
                                }
                            }
                        }
                    }

                    if check_meta_for_comp
                        && let Ok(ver_info) = deps_dev::fetch_version_metadata(
                            &mut runtime,
                            deps_dev_base_url,
                            &comp.package.ecosystem,
                            &comp.package.name,
                            resolved_ver,
                            deps_dev_ttl,
                        )
                    {
                        if !check_updates_for_comp {
                            coverage.metadata_checked += 1;
                        }
                        if comp.licenses.is_empty() && !ver_info.licenses.is_empty() {
                            comp.licenses = ver_info.licenses.clone();
                        }
                        if ver_info.is_deprecated && options.includes(CheckCategory::Maintenance) {
                            emit_deprecated_finding(
                                comp,
                                resolved_ver,
                                "deps.dev",
                                ver_info.freshness,
                                &mut evidence,
                                &mut raw_findings,
                            );
                        }
                    }

                    entry.2 += runtime.requests_made - reqs_before;
                    entry.3 += runtime.cache_hits - hits_before;
                }
                MetadataProviderRoute::NativeRegistry(native_reg) => {
                    let reqs_before = runtime.requests_made;
                    let hits_before = runtime.cache_hits;
                    let provider_name = native_reg.as_str().to_string();
                    let ttl = policy.provider_ttl_secs(native_reg.config_key());
                    let entry = routed_status.entry(provider_name.clone()).or_insert((
                        ExecutionStatus::Complete,
                        None,
                        0,
                        0,
                    ));

                    match registries::fetch_registry_metadata_with_ttl(
                        &mut runtime,
                        native_reg,
                        &comp.package.name,
                        ttl,
                    ) {
                        Ok(meta) => {
                            coverage.metadata_checked += 1;
                            if comp.licenses.is_empty()
                                && let Some(ref lic) = meta.license
                            {
                                comp.licenses.push(lic.clone());
                            }
                            if meta.deprecated && options.includes(CheckCategory::Maintenance) {
                                emit_deprecated_finding(
                                    comp,
                                    resolved_ver,
                                    &provider_name,
                                    meta.freshness,
                                    &mut evidence,
                                    &mut raw_findings,
                                );
                            }
                            if check_updates_for_comp {
                                let decl_req = declared_reqs
                                    .get(&(
                                        comp.package.ecosystem.clone(),
                                        comp.package.name.clone(),
                                    ))
                                    .map(String::as_str);
                                let cand = analyze_updates(
                                    &comp.package.ecosystem,
                                    &comp.package.name,
                                    decl_req,
                                    resolved_ver,
                                    &meta.versions,
                                    meta.latest_version.as_deref(),
                                );
                                if !cand.comparison_supported {
                                    coverage.unsupported_components += 1;
                                }
                                emit_update_finding_if_needed(
                                    comp,
                                    resolved_ver,
                                    &cand,
                                    &provider_name,
                                    meta.freshness,
                                    &mut evidence,
                                    &mut raw_findings,
                                );
                                updates.push(cand);
                            }
                        }
                        Err((ExecutionStatus::Unsupported | ExecutionStatus::Disabled, _)) => {}
                        Err((st, msg)) => {
                            coverage.metadata_unchecked += 1;
                            if entry.0 == ExecutionStatus::Complete {
                                entry.0 = st;
                                entry.1 = Some(msg);
                            }
                        }
                    }

                    entry.2 += runtime.requests_made - reqs_before;
                    entry.3 += runtime.cache_hits - hits_before;
                }
                MetadataProviderRoute::TerraformRegistry {
                    namespace,
                    provider_type,
                } => {
                    if check_updates_for_comp {
                        let reqs_before = runtime.requests_made;
                        let hits_before = runtime.cache_hits;
                        let ttl = policy.provider_ttl_secs("terraform-registry");
                        let entry = routed_status
                            .entry("terraform-registry".to_string())
                            .or_insert((ExecutionStatus::Complete, None, 0, 0));

                        match registries::fetch_terraform_provider_versions(
                            &mut runtime,
                            &namespace,
                            &provider_type,
                            ttl,
                        ) {
                            Ok(meta) => {
                                coverage.metadata_checked += 1;
                                let decl_req = declared_reqs
                                    .get(&(
                                        comp.package.ecosystem.clone(),
                                        comp.package.name.clone(),
                                    ))
                                    .map(String::as_str);
                                let cand = analyze_updates(
                                    &comp.package.ecosystem,
                                    &comp.package.name,
                                    decl_req,
                                    resolved_ver,
                                    &meta.versions,
                                    None,
                                );
                                emit_update_finding_if_needed(
                                    comp,
                                    resolved_ver,
                                    &cand,
                                    "terraform-registry",
                                    meta.freshness,
                                    &mut evidence,
                                    &mut raw_findings,
                                );
                                updates.push(cand);
                            }
                            Err((ExecutionStatus::Unsupported | ExecutionStatus::Disabled, _)) => {}
                            Err((st, msg)) => {
                                coverage.metadata_unchecked += 1;
                                if entry.0 == ExecutionStatus::Complete {
                                    entry.0 = st;
                                    entry.1 = Some(msg);
                                }
                            }
                        }

                        entry.2 += runtime.requests_made - reqs_before;
                        entry.3 += runtime.cache_hits - hits_before;
                    }
                }
                MetadataProviderRoute::OciRegistry {
                    registry_host,
                    repository,
                } => {
                    if check_updates_for_comp {
                        let reqs_before = runtime.requests_made;
                        let hits_before = runtime.cache_hits;
                        let ttl = policy.provider_ttl_secs("oci-registry");
                        let entry = routed_status.entry("oci-registry".to_string()).or_insert((
                            ExecutionStatus::Complete,
                            None,
                            0,
                            0,
                        ));

                        match registries::fetch_oci_tags(
                            &mut runtime,
                            &registry_host,
                            &repository,
                            ttl,
                        ) {
                            Ok(meta) => {
                                coverage.metadata_checked += 1;
                                let ev = evidence.add(
                                    EvidenceKind::Remote {
                                        provider: "oci-registry".to_string(),
                                        freshness: meta.freshness,
                                        fetched_at: None,
                                        reference: None,
                                    },
                                    None,
                                );
                                observations.push(Observation {
                                    id: format!("oci.tags.{}", comp.package.name),
                                    category: CheckCategory::Updates,
                                    subject: DiagnosticSubject::Package {
                                        name: comp.package.name.clone(),
                                        version: Some(resolved_ver.clone()),
                                        purl: None,
                                        ecosystem: Some(comp.package.ecosystem.clone()),
                                    },
                                    summary: format!(
                                        "Observed {} tag(s) for OCI image '{}'",
                                        meta.tags.len(),
                                        comp.package.name
                                    ),
                                    data: serde_json::json!({
                                        "registry": meta.registry_host,
                                        "repository": meta.repository,
                                        "tag_count": meta.tags.len(),
                                    }),
                                    evidence: vec![ev],
                                });
                            }
                            Err((ExecutionStatus::Unsupported | ExecutionStatus::Disabled, _)) => {}
                            Err((st, msg)) => {
                                coverage.metadata_unchecked += 1;
                                if entry.0 == ExecutionStatus::Complete {
                                    entry.0 = st;
                                    entry.1 = Some(msg);
                                }
                            }
                        }

                        entry.2 += runtime.requests_made - reqs_before;
                        entry.3 += runtime.cache_hits - hits_before;
                    }
                }
                MetadataProviderRoute::Unsupported => {
                    if options.includes(CheckCategory::Updates) {
                        coverage.unsupported_components += 1;
                    }
                }
            }
        }

        for (provider_name, (status, message, requests_made, cache_hits)) in routed_status {
            providers.insert(
                provider_name,
                ProviderStatus {
                    status,
                    message,
                    freshness: None,
                    requests_made,
                    cache_hits,
                },
            );
        }
    }

    // 7c. SPDX license policy evaluation across inventory components
    if options.includes(CheckCategory::Licensing) && policy.license_policy().is_configured() {
        let lic_policy = policy.license_policy().clone();
        for comp in &inventory.components {
            if comp.package.source == PackageSource::Workspace {
                continue;
            }
            let expr = if comp.licenses.is_empty() {
                ""
            } else {
                &comp.licenses.join(" OR ")
            };
            match lic_policy.evaluate(expr) {
                LicenseEvaluation::Allowed => {}
                LicenseEvaluation::Denied { matched } => {
                    raw_findings.push((
                        Finding {
                            rule_id: "license.denied".to_string(),
                            category: CheckCategory::Licensing,
                            severity: Severity::Error,
                            subject: DiagnosticSubject::Package {
                                name: comp.package.name.clone(),
                                version: comp.package.version.clone(),
                                purl: comp.package.purl.as_ref().map(|p| p.as_str().to_string()),
                                ecosystem: Some(comp.package.ecosystem.clone()),
                            },
                            message: format!(
                                "Package '{}' uses denied license expression '{}' (matched: {})",
                                comp.package.name,
                                expr,
                                matched.join(", ")
                            ),
                            details: serde_json::json!({ "expression": expr, "denied": matched }),
                            evidence: comp.evidence.clone(),
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        },
                        RuleAction::Error,
                    ));
                }
                LicenseEvaluation::NotAllowed { unmatched } => {
                    raw_findings.push((
                        Finding {
                            rule_id: "license.unapproved".to_string(),
                            category: CheckCategory::Licensing,
                            severity: Severity::Warning,
                            subject: DiagnosticSubject::Package {
                                name: comp.package.name.clone(),
                                version: comp.package.version.clone(),
                                purl: comp.package.purl.as_ref().map(|p| p.as_str().to_string()),
                                ecosystem: Some(comp.package.ecosystem.clone()),
                            },
                            message: format!(
                                "Package '{}' license '{}' is not in the configured allowlist",
                                comp.package.name, expr
                            ),
                            details: serde_json::json!({ "expression": expr, "unmatched": unmatched }),
                            evidence: comp.evidence.clone(),
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        },
                        RuleAction::Warning,
                    ));
                }
                LicenseEvaluation::Unknown { reason } => {
                    if let Some(action) = lic_policy.unknown
                        && action != RuleAction::Off
                    {
                        raw_findings.push((
                            Finding {
                                rule_id: "license.unknown".to_string(),
                                category: CheckCategory::Licensing,
                                severity: action.to_severity().unwrap_or(Severity::Info),
                                subject: DiagnosticSubject::Package {
                                    name: comp.package.name.clone(),
                                    version: comp.package.version.clone(),
                                    purl: comp
                                        .package
                                        .purl
                                        .as_ref()
                                        .map(|p| p.as_str().to_string()),
                                    ecosystem: Some(comp.package.ecosystem.clone()),
                                },
                                message: format!(
                                    "Package '{}' license could not be evaluated: {}",
                                    comp.package.name, reason
                                ),
                                details: serde_json::json!({ "reason": reason }),
                                evidence: comp.evidence.clone(),
                                explanation: None,
                                suppressed: false,
                                suppression_reason: None,
                                exception_expires: None,
                            },
                            action,
                        ));
                    }
                }
            }
        }
    }

    // 7d. endoflife.date lifecycle checks for detected toolchains
    if options.includes(CheckCategory::Lifecycle)
        && policy.provider_enabled("endoflife")
        && !toolchains.is_empty()
    {
        let reqs_before = runtime.requests_made;
        let hits_before = runtime.cache_hits;
        let base_url = global_config
            .providers
            .get("endoflife")
            .and_then(|p| p.base_url.as_deref());
        let ttl = policy.provider_ttl_secs("endoflife");
        let mut eol_status = ExecutionStatus::Complete;
        let mut eol_msg: Option<String> = None;

        for tc in &mut toolchains {
            let ver_to_check = tc.selected.as_deref().unwrap_or(&tc.required);
            let Some((product, cycle)) = endoflife::map_tool_to_eol_cycle(&tc.tool, ver_to_check)
            else {
                continue;
            };
            match endoflife::fetch_release_cycle(
                &mut runtime,
                base_url,
                &product,
                &cycle,
                policy.today,
                ttl,
            ) {
                Ok(Some(info)) => {
                    tc.is_eol = Some(info.is_eol);
                    tc.eol_date = info.eol_date.clone();
                    if info.is_eol {
                        let ev = evidence.add(
                            EvidenceKind::Remote {
                                provider: "endoflife.date".to_string(),
                                freshness: info.freshness,
                                fetched_at: None,
                                reference: None,
                            },
                            None,
                        );
                        raw_findings.push((
                            Finding {
                                rule_id: "toolchain.unsupported".to_string(),
                                category: CheckCategory::Lifecycle,
                                severity: Severity::Warning,
                                subject: DiagnosticSubject::Toolchain {
                                    tool: tc.tool.clone(),
                                    required: Some(tc.required.clone()),
                                    selected: tc.selected.clone(),
                                },
                                message: format!(
                                    "{} {} has reached end-of-life{}",
                                    info.product,
                                    info.cycle,
                                    info.eol_date
                                        .as_deref()
                                        .map(|d| format!(" ({d})"))
                                        .unwrap_or_default()
                                ),
                                details: serde_json::to_value(&info)
                                    .unwrap_or(serde_json::Value::Null),
                                evidence: vec![tc.evidence.clone(), ev],
                                explanation: None,
                                suppressed: false,
                                suppression_reason: None,
                                exception_expires: None,
                            },
                            RuleAction::Warning,
                        ));
                    }
                }
                Ok(None) => {}
                Err((st, msg)) => {
                    if eol_status == ExecutionStatus::Complete {
                        eol_status = st;
                        eol_msg = Some(msg);
                    }
                }
            }
        }

        providers.insert(
            "endoflife.date".to_string(),
            ProviderStatus {
                status: eol_status,
                message: eol_msg,
                freshness: None,
                requests_made: runtime.requests_made - reqs_before,
                cache_hits: runtime.cache_hits - hits_before,
            },
        );
    }

    // 7e. Git Forge metadata & commit-specific CI (with dirty-worktree guard and trusted-host token binding)
    let mut trusted_forge_hosts: BTreeMap<ForgeKind, Vec<String>> = BTreeMap::new();
    for (name, kind) in [
        ("github", ForgeKind::GitHub),
        ("gitlab", ForgeKind::GitLab),
        ("forgejo", ForgeKind::Forgejo),
    ] {
        if let Some(cfg) = global_config.providers.get(name) {
            let mut hosts = cfg.trusted_hosts.clone();
            if let Some(ref base) = cfg.base_url
                && let Ok(parsed) = url::Url::parse(base)
                && let Some(h) = parsed.host_str()
            {
                hosts.push(h.to_string());
            }
            if !hosts.is_empty() {
                trusted_forge_hosts.insert(kind, hosts);
            }
        }
    }

    if let Some(ref remote) = remote_url
        && let Some(repo_ref) =
            ForgeRepoRef::parse_remote_url_with_trusted_hosts(remote, &trusted_forge_hosts)
        && policy.provider_enabled(repo_ref.kind.as_str())
        && (options.includes(CheckCategory::Ci) || options.includes(CheckCategory::Maintenance))
    {
        let forge_name = repo_ref.kind.as_str();
        let reqs_before = runtime.requests_made;
        let hits_before = runtime.cache_hits;
        let provider_cfg = global_config.providers.get(forge_name);
        let base_url = provider_cfg.and_then(|p| p.base_url.as_deref());
        let trusted_hosts = provider_cfg
            .map(|p| p.trusted_hosts.as_slice())
            .unwrap_or(&[]);
        let ttl = policy.provider_ttl_secs(forge_name);
        let token =
            forge::env_token_for_host(repo_ref.kind, &repo_ref.host, base_url, trusted_hosts);
        let mut forge_status = ExecutionStatus::Complete;
        let mut forge_msg: Option<String> = None;

        if options.includes(CheckCategory::Maintenance) {
            match forge::fetch_repository_metadata(
                &mut runtime,
                &repo_ref,
                base_url,
                token.as_deref(),
                ttl,
            ) {
                Ok(meta) => {
                    if meta.archived {
                        let ev = evidence.add(
                            EvidenceKind::Remote {
                                provider: forge_name.to_string(),
                                freshness: meta.freshness,
                                fetched_at: None,
                                reference: None,
                            },
                            None,
                        );
                        raw_findings.push((
                            Finding {
                                rule_id: "repository.archived".to_string(),
                                category: CheckCategory::Maintenance,
                                severity: Severity::Warning,
                                subject: DiagnosticSubject::Repository {
                                    vcs: ctx.vcs.map(|v| v.as_str().to_string()),
                                    branch: head_branch.clone(),
                                    commit: head_commit.clone(),
                                },
                                message: format!(
                                    "Remote repository {}/{} is archived",
                                    repo_ref.owner, repo_ref.repo
                                ),
                                details: serde_json::Value::Null,
                                evidence: vec![ev],
                                explanation: None,
                                suppressed: false,
                                suppression_reason: None,
                                exception_expires: None,
                            },
                            RuleAction::Warning,
                        ));
                    }
                }
                Err((st, msg)) => {
                    forge_status = st;
                    forge_msg = Some(msg);
                }
            }
        }

        if options.includes(CheckCategory::Ci)
            && let Some(ref sha) = head_commit
        {
            match forge::fetch_commit_ci(
                &mut runtime,
                &repo_ref,
                sha,
                worktree_dirty.unwrap_or(false),
                base_url,
                token.as_deref(),
                ttl,
            ) {
                Ok(ci) => {
                    if ci.status == CiStatus::Failed {
                        let ev = evidence.add(
                            EvidenceKind::Remote {
                                provider: forge_name.to_string(),
                                freshness: ci.freshness,
                                fetched_at: None,
                                reference: Some(sha.clone()),
                            },
                            None,
                        );
                        raw_findings.push((
                            Finding {
                                rule_id: "ci.failed".to_string(),
                                category: CheckCategory::Ci,
                                severity: Severity::Warning,
                                subject: DiagnosticSubject::Repository {
                                    vcs: ctx.vcs.map(|v| v.as_str().to_string()),
                                    branch: head_branch.clone(),
                                    commit: head_commit.clone(),
                                },
                                message: ci.summary.clone(),
                                details: serde_json::to_value(&ci)
                                    .unwrap_or(serde_json::Value::Null),
                                evidence: vec![ev],
                                explanation: None,
                                suppressed: false,
                                suppression_reason: None,
                                exception_expires: None,
                            },
                            RuleAction::Warning,
                        ));
                    } else {
                        observations.push(Observation {
                            id: "ci.status".to_string(),
                            category: CheckCategory::Ci,
                            subject: DiagnosticSubject::Repository {
                                vcs: ctx.vcs.map(|v| v.as_str().to_string()),
                                branch: head_branch.clone(),
                                commit: head_commit.clone(),
                            },
                            summary: ci.summary.clone(),
                            data: serde_json::to_value(&ci).unwrap_or(serde_json::Value::Null),
                            evidence: Vec::new(),
                        });
                    }
                    ci_report = Some(ci);
                }
                Err((st, msg)) => {
                    if forge_status == ExecutionStatus::Complete {
                        forge_status = st;
                        forge_msg = Some(msg);
                    }
                }
            }
        }

        providers.insert(
            forge_name.to_string(),
            ProviderStatus {
                status: forge_status,
                message: forge_msg,
                freshness: None,
                requests_made: runtime.requests_made - reqs_before,
                cache_hits: runtime.cache_hits - hits_before,
            },
        );
    }

    // 8. Custom health checks (respecting trust boundaries!)
    if options.includes(CheckCategory::External) {
        let repo_checks: Vec<_> = project_cfg
            .as_ref()
            .and_then(|c| c.health.as_ref())
            .map(|h| h.checks.clone())
            .unwrap_or_default();
        let allow_repo = options.allow_repo_checks || global_config.allow_repo_checks;
        let (custom_obs, custom_findings) = adapters::run_custom_checks(
            &ctx,
            &global_config.checks,
            &repo_checks,
            allow_repo,
            &mut evidence,
        );
        observations.extend(custom_obs);
        for f in custom_findings {
            let default_act = match f.severity {
                Severity::Error => RuleAction::Error,
                Severity::Warning => RuleAction::Warning,
                Severity::Info => RuleAction::Info,
            };
            raw_findings.push((f, default_act));
        }
    }

    // 9. Apply PolicyEngine to all candidate findings
    let mut findings = Vec::new();
    for (candidate, default_action) in raw_findings {
        if let Some(evaluated) = policy.evaluate_finding(candidate, default_action) {
            findings.push(evaluated);
        }
    }

    let mut report = InspectionReport {
        schema_version: INSPECTION_SCHEMA_VERSION,
        project: ProjectRef {
            name: ctx.name,
            root: ctx.root,
            workspace_root: ctx.roots.workspace_root,
            ecosystems: ctx.ecosystems,
            vcs: ctx.vcs.map(|v| v.as_str().to_string()),
            workspace_members: ctx
                .workspace
                .as_ref()
                .map(|w| w.declared_members.len())
                .unwrap_or(0),
        },
        snapshot: SnapshotMeta {
            inspected_at: Utc::now(),
            network_mode: options.network_mode,
            revision: head_commit,
            dirty: worktree_dirty,
            input_fingerprints: BTreeMap::new(),
        },
        observations,
        findings,
        evidence: evidence.into_vec(),
        coverage,
        providers,
        planned_operations: runtime.planned,
        summary: ReportSummary::default(),
        complete: true,
    };

    report.finalize();

    Ok(InspectionOutput {
        report,
        inventory,
        updates,
        toolchains,
        advisories,
        ci: ci_report,
    })
}

fn emit_advisory_finding(
    pkg_name: &str,
    version: Option<&str>,
    purl: Option<&str>,
    ecosystem: Option<EcosystemId>,
    adv: &NormalizedAdvisory,
    evidence: &mut EvidenceStore,
    raw_findings: &mut Vec<(Finding, RuleAction)>,
) {
    let ev = evidence.add(
        EvidenceKind::Remote {
            provider: "osv".to_string(),
            freshness: adv.freshness,
            fetched_at: None,
            reference: adv.references.first().cloned(),
        },
        Some(adv.id.clone()),
    );
    let summary_suffix = adv
        .summary
        .as_deref()
        .map(|s| format!(": {s}"))
        .unwrap_or_default();
    let fix_hint = if !adv.fixed_versions.is_empty() {
        Some(format!(
            "Known fixed version(s): {}",
            adv.fixed_versions.join(", ")
        ))
    } else {
        None
    };

    raw_findings.push((
        Finding {
            rule_id: "security.vulnerability".to_string(),
            category: CheckCategory::Security,
            severity: Severity::Warning,
            subject: DiagnosticSubject::Package {
                name: pkg_name.to_string(),
                version: version.map(str::to_string),
                purl: purl.map(str::to_string),
                ecosystem,
            },
            message: format!(
                "Known advisory {} affects '{}{}'{}",
                adv.id,
                pkg_name,
                version.map(|v| format!("@{v}")).unwrap_or_default(),
                summary_suffix
            ),
            details: serde_json::json!({
                "advisory_id": adv.id,
                "aliases": adv.aliases,
                "severity": adv.severity,
                "fixed_versions": adv.fixed_versions,
                "references": adv.references,
                "known_exploited": adv.known_exploited,
                "epss_score": adv.epss_score,
                "epss_percentile": adv.epss_percentile,
            }),
            evidence: vec![ev],
            explanation: fix_hint,
            suppressed: false,
            suppression_reason: None,
            exception_expires: None,
        },
        RuleAction::Warning,
    ));
}

fn emit_update_finding_if_needed(
    comp: &ResolvedComponent,
    resolved_ver: &str,
    cand: &UpdateCandidate,
    provider_name: &str,
    freshness: crate::inspection::evidence::Freshness,
    evidence: &mut EvidenceStore,
    raw_findings: &mut Vec<(Finding, RuleAction)>,
) {
    if !cand.has_compatible_update && !cand.has_major_update {
        return;
    }
    let ev = evidence.add(
        EvidenceKind::Remote {
            provider: provider_name.to_string(),
            freshness,
            fetched_at: None,
            reference: None,
        },
        None,
    );
    let msg = if cand.has_compatible_update {
        format!(
            "Compatible update candidate for '{}': {} -> {}",
            cand.package,
            cand.resolved,
            cand.latest_matching.as_deref().unwrap_or("")
        )
    } else {
        format!(
            "Newer major version available for '{}': {} -> {}",
            cand.package,
            cand.resolved,
            cand.latest_stable.as_deref().unwrap_or("")
        )
    };
    raw_findings.push((
        Finding {
            rule_id: "dependency.outdated".to_string(),
            category: CheckCategory::Updates,
            severity: Severity::Info,
            subject: DiagnosticSubject::Package {
                name: comp.package.name.clone(),
                version: Some(resolved_ver.to_string()),
                purl: comp.package.purl.as_ref().map(|p| p.as_str().to_string()),
                ecosystem: Some(comp.package.ecosystem.clone()),
            },
            message: msg,
            details: serde_json::to_value(cand).unwrap_or(serde_json::Value::Null),
            evidence: vec![ev],
            explanation: None,
            suppressed: false,
            suppression_reason: None,
            exception_expires: None,
        },
        RuleAction::Info,
    ));
}

fn emit_deprecated_finding(
    comp: &ResolvedComponent,
    resolved_ver: &str,
    provider_name: &str,
    freshness: crate::inspection::evidence::Freshness,
    evidence: &mut EvidenceStore,
    raw_findings: &mut Vec<(Finding, RuleAction)>,
) {
    let ev = evidence.add(
        EvidenceKind::Remote {
            provider: provider_name.to_string(),
            freshness,
            fetched_at: None,
            reference: None,
        },
        None,
    );
    raw_findings.push((
        Finding {
            rule_id: "dependency.deprecated".to_string(),
            category: CheckCategory::Maintenance,
            severity: Severity::Warning,
            subject: DiagnosticSubject::Package {
                name: comp.package.name.clone(),
                version: Some(resolved_ver.to_string()),
                purl: comp.package.purl.as_ref().map(|p| p.as_str().to_string()),
                ecosystem: Some(comp.package.ecosystem.clone()),
            },
            message: format!(
                "Dependency '{}@{}' is marked deprecated",
                comp.package.name, resolved_ver
            ),
            details: serde_json::Value::Null,
            evidence: vec![ev],
            explanation: None,
            suppressed: false,
            suppression_reason: None,
            exception_expires: None,
        },
        RuleAction::Warning,
    ));
}

/// Enriches discovered CVE advisories with CISA KEV exploitation status and FIRST EPSS scores.
/// Only runs when at least one CVE was discovered, keeping exploitation signals strictly separate
/// from advisory severity.
fn enrich_advisories_kev_epss(
    runtime: &mut ProviderRuntime<'_>,
    policy: &PolicyEngine,
    advisories: &mut BTreeMap<String, Vec<NormalizedAdvisory>>,
    providers: &mut BTreeMap<String, ProviderStatus>,
) {
    let mut all_cves: Vec<String> = Vec::new();
    for adv_list in advisories.values() {
        for adv in adv_list {
            for cve in adv.cve_ids() {
                if !all_cves.contains(&cve) {
                    all_cves.push(cve);
                }
            }
        }
    }
    if all_cves.is_empty() {
        return;
    }

    if policy.provider_enabled("cisa-kev") {
        let reqs_before = runtime.requests_made;
        let hits_before = runtime.cache_hits;
        match security_enrichment::fetch_cisa_kev(runtime) {
            Ok(catalog) => {
                for adv_list in advisories.values_mut() {
                    for adv in adv_list.iter_mut() {
                        let cves = adv.cve_ids();
                        if !cves.is_empty() {
                            let exploited = cves.iter().any(|c| catalog.is_known_exploited(c));
                            adv.known_exploited = Some(exploited);
                        }
                    }
                }
                providers.insert(
                    "cisa-kev".to_string(),
                    ProviderStatus {
                        status: ExecutionStatus::Complete,
                        message: None,
                        freshness: None,
                        requests_made: runtime.requests_made - reqs_before,
                        cache_hits: runtime.cache_hits - hits_before,
                    },
                );
            }
            Err((st, msg)) => {
                providers.insert(
                    "cisa-kev".to_string(),
                    ProviderStatus {
                        status: st,
                        message: Some(msg),
                        freshness: None,
                        requests_made: runtime.requests_made - reqs_before,
                        cache_hits: runtime.cache_hits - hits_before,
                    },
                );
            }
        }
    }

    if policy.provider_enabled("first-epss") {
        let reqs_before = runtime.requests_made;
        let hits_before = runtime.cache_hits;
        match security_enrichment::fetch_epss_scores(runtime, &all_cves) {
            Ok(scores) => {
                for adv_list in advisories.values_mut() {
                    for adv in adv_list.iter_mut() {
                        let best = adv
                            .cve_ids()
                            .into_iter()
                            .filter_map(|c| scores.get(&c))
                            .max_by(|a, b| {
                                a.epss
                                    .partial_cmp(&b.epss)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });
                        if let Some(score) = best {
                            adv.epss_score = Some(score.epss);
                            adv.epss_percentile = Some(score.percentile);
                        }
                    }
                }
                providers.insert(
                    "first-epss".to_string(),
                    ProviderStatus {
                        status: ExecutionStatus::Complete,
                        message: None,
                        freshness: None,
                        requests_made: runtime.requests_made - reqs_before,
                        cache_hits: runtime.cache_hits - hits_before,
                    },
                );
            }
            Err((st, msg)) => {
                providers.insert(
                    "first-epss".to_string(),
                    ProviderStatus {
                        status: st,
                        message: Some(msg),
                        freshness: None,
                        requests_made: runtime.requests_made - reqs_before,
                        cache_hits: runtime.cache_hits - hits_before,
                    },
                );
            }
        }
    }
}
