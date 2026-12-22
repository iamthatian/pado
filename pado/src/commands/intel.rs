//! CLI handlers for Pado's project & portfolio intelligence commands:
//! `pado health`, `pado deps`, `pado outdated`, `pado audit`, `pado toolchains`, `pado status`.

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use libpado::inspection::{
    CheckCategory, ComponentKind, ExitCodePolicy, HttpTransport, InMemoryCache, InspectionOptions,
    IntelligenceCache, NetworkMode, NoopTransport, Severity, SqliteCache, UreqTransport,
    builtin_extractors, inspect_portfolio, inspect_project_health, inventory::sbom,
};
use libpado::{ProjectFilter, ProjectStore, SortOrder};
use std::path::PathBuf;

use super::common::{SilentExit, deduplicate_nested_roots, resolve_current_root};
use super::output::write_json;
use pado::GlobalConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DepsFormat {
    Text,
    Json,
    Cyclonedx,
    Spdx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SeverityArg {
    Info,
    Warning,
    Error,
}

impl From<SeverityArg> for Severity {
    fn from(s: SeverityArg) -> Self {
        match s {
            SeverityArg::Info => Severity::Info,
            SeverityArg::Warning => Severity::Warning,
            SeverityArg::Error => Severity::Error,
        }
    }
}

pub struct HealthCliArgs {
    pub local: bool,
    pub offline: bool,
    pub online: bool,
    pub refresh: bool,
    pub dry_run: bool,
    pub only: Option<String>,
    pub severity: Option<SeverityArg>,
    pub explain: bool,
    pub json: bool,
    pub workspace: bool,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub require_complete: bool,
    pub fail_on: Option<SeverityArg>,
    pub probe_toolchains: bool,
    pub allow_external_tools: bool,
    pub allow_repo_checks: bool,
}

pub struct DepsCliArgs {
    pub direct: bool,
    pub transitive: bool,
    pub tree: bool,
    pub why: Option<String>,
    pub format: Option<DepsFormat>,
    pub json: bool,
    pub from_sbom: Option<PathBuf>,
    pub extractor: Option<String>,
    pub kind: Option<String>,
    pub workspace: bool,
    pub all: bool,
    pub name: Option<String>,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
}

pub struct OutdatedCliArgs {
    pub local: bool,
    pub offline: bool,
    pub online: bool,
    pub refresh: bool,
    pub dry_run: bool,
    pub compatible: bool,
    pub direct: bool,
    pub workspace: bool,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub json: bool,
}

pub struct AuditCliArgs {
    pub local: bool,
    pub offline: bool,
    pub online: bool,
    pub refresh: bool,
    pub dry_run: bool,
    pub provider: Option<String>,
    pub fail_on: Option<SeverityArg>,
    pub require_complete: bool,
    pub workspace: bool,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub json: bool,
}

pub struct ToolchainsCliArgs {
    pub probe: bool,
    pub online: bool,
    pub offline: bool,
    pub unsupported: bool,
    pub workspace: bool,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub json: bool,
}

pub struct StatusCliArgs {
    pub online: bool,
    pub offline: bool,
    pub workspace: bool,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub json: bool,
}

fn resolve_network_mode(
    default_mode: NetworkMode,
    local: bool,
    offline: bool,
    online: bool,
    refresh: bool,
    dry_run: bool,
) -> Result<NetworkMode> {
    let count = [local, offline, online, refresh, dry_run]
        .into_iter()
        .filter(|&b| b)
        .count();
    if count > 1 {
        eprintln!(
            "pado: only one of --local, --offline, --online, --refresh, --dry-run may be specified"
        );
        return Err(SilentExit(2).into());
    }
    if local {
        Ok(NetworkMode::Local)
    } else if offline {
        Ok(NetworkMode::Offline)
    } else if online {
        Ok(NetworkMode::Online)
    } else if refresh {
        Ok(NetworkMode::Refresh)
    } else if dry_run {
        Ok(NetworkMode::DryRun)
    } else {
        Ok(default_mode)
    }
}

fn parse_categories(only: Option<&str>) -> Result<Option<Vec<CheckCategory>>> {
    let Some(raw) = only else {
        return Ok(None);
    };
    let mut cats = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        match CheckCategory::parse(trimmed) {
            Some(c) => cats.push(c),
            None => {
                eprintln!("pado: unknown health category '{trimmed}'");
                return Err(SilentExit(2).into());
            }
        }
    }
    Ok(Some(cats))
}

fn open_cache() -> Box<dyn IntelligenceCache> {
    match SqliteCache::open_default() {
        Ok(c) => Box::new(c),
        Err(_) => Box::new(InMemoryCache::new()),
    }
}

fn make_transport(mode: NetworkMode, config: &GlobalConfig) -> Box<dyn HttpTransport> {
    if mode.allows_network() {
        Box::new(UreqTransport {
            max_retries: config.health.network_limits.max_retries,
            connect_timeout_secs: config.health.network_limits.connect_timeout_secs(),
        })
    } else {
        Box::new(NoopTransport)
    }
}

fn select_portfolio_roots(
    tags: &[String],
    project_type: Option<&str>,
    starred: bool,
) -> Result<Vec<PathBuf>> {
    let store = pado::default_project_store()?;
    let registry = store.load().context("failed to load project registry")?;
    let filter = ProjectFilter {
        project_type: project_type.map(str::to_string),
        tags: tags.to_vec(),
        starred_only: starred,
        exclude: None,
    };
    let now = chrono::Utc::now();
    let logical = registry.logical_projects(&filter, SortOrder::Name, now);
    let mut roots: Vec<PathBuf> = logical
        .into_iter()
        .map(|v| v.preferred.path.clone())
        .collect();
    roots = deduplicate_nested_roots(roots, |p| p.as_path());
    Ok(roots)
}

pub fn run_health(args: HealthCliArgs) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let mode = resolve_network_mode(
        config.health.network,
        args.local,
        args.offline,
        args.online,
        args.refresh,
        args.dry_run,
    )?;
    let only_categories = parse_categories(args.only.as_deref())?;

    let opts = InspectionOptions {
        network_mode: mode,
        only_categories,
        allow_toolchain_probes: args.probe_toolchains || config.health.allow_toolchain_probes,
        allow_external_tools: args.allow_external_tools || config.health.allow_external_tools,
        allow_repo_checks: args.allow_repo_checks || config.health.allow_repo_checks,
        include_vcs_status: true,
        ..Default::default()
    };

    let transport = make_transport(mode, &config);
    let cache = open_cache();
    let exit_policy = ExitCodePolicy {
        fail_on: args.fail_on.map(Into::into),
        require_complete: args.require_complete,
    };

    if args.all {
        let roots = select_portfolio_roots(&args.tags, args.project_type.as_deref(), args.starred)?;
        let portfolio = inspect_portfolio(&roots, &config.health, &opts, &*transport, &*cache);
        if args.json {
            write_json(&portfolio.report)?;
        } else {
            print_portfolio_health(&portfolio.report);
        }
        let mut worst_code = 0;
        for proj in &portfolio.report.projects {
            let c = exit_policy.evaluate(proj);
            if c == 1 {
                worst_code = 1;
            } else if c == 3 && worst_code == 0 {
                worst_code = 3;
            }
        }
        if worst_code != 0 {
            return Err(SilentExit(worst_code).into());
        }
        return Ok(());
    }

    let root = resolve_current_root(&config, args.workspace)?;
    let out = inspect_project_health(&root, &config.health, &opts, &*transport, &*cache)
        .map_err(|e| anyhow::anyhow!(e))?;

    if args.json {
        write_json(&out.report)?;
    } else {
        print_project_health(&out.report, args.severity.map(Into::into), args.explain);
    }

    let code = exit_policy.evaluate(&out.report);
    if code != 0 {
        return Err(SilentExit(code).into());
    }
    Ok(())
}

pub fn run_deps(args: DepsCliArgs) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let fmt = if args.json {
        DepsFormat::Json
    } else {
        args.format.unwrap_or(DepsFormat::Text)
    };

    let opts = InspectionOptions {
        network_mode: NetworkMode::Local,
        only_categories: Some(vec![CheckCategory::Dependencies]),
        from_sbom: args.from_sbom,
        use_syft: args.extractor.as_deref() == Some("syft"),
        allow_external_tools: args.extractor.as_deref() == Some("syft")
            || config.health.allow_external_tools,
        ..Default::default()
    };

    let transport = NoopTransport;
    let cache = InMemoryCache::new();

    if args.all {
        let roots = select_portfolio_roots(&args.tags, args.project_type.as_deref(), args.starred)?;
        let portfolio = inspect_portfolio(&roots, &config.health, &opts, &transport, &cache);
        let needle = args.name.as_deref().map(|s| s.to_ascii_lowercase());

        let mut matches = Vec::new();
        let kind_filter = args.kind.as_deref().map(ComponentKind::parse);
        for detail in &portfolio.details {
            let comps: Vec<_> = detail
                .inventory
                .components
                .iter()
                .filter(|c| kind_filter.as_ref().is_none_or(|k| &c.package.kind == k))
                .filter(|c| {
                    needle
                        .as_deref()
                        .is_none_or(|n| c.package.name.to_ascii_lowercase().contains(n))
                })
                .filter(|c| !args.direct || c.direct)
                .filter(|c| !args.transitive || !c.direct)
                .cloned()
                .collect();
            if (needle.is_none() && kind_filter.is_none()) || !comps.is_empty() {
                matches.push(serde_json::json!({
                    "project": detail.report.project.name,
                    "root": detail.report.project.root,
                    "completeness": detail.inventory.completeness,
                    "components": comps,
                }));
            }
        }

        if fmt == DepsFormat::Json {
            write_json(&matches)?;
        } else {
            for item in &matches {
                let name = item["project"].as_str().unwrap_or("");
                let count = item["components"].as_array().map(|a| a.len()).unwrap_or(0);
                println!("{name}: {count} matching component(s)");
                if let Some(arr) = item["components"].as_array() {
                    for c in arr {
                        let pkg = c["package"]["name"].as_str().unwrap_or("");
                        let ver = c["package"]["version"].as_str().unwrap_or("unpinned");
                        println!("  - {pkg}@{ver}");
                    }
                }
            }
        }
        return Ok(());
    }

    let root = resolve_current_root(&config, args.workspace)?;
    let out = inspect_project_health(&root, &config.health, &opts, &transport, &cache)
        .map_err(|e| anyhow::anyhow!(e))?;

    if let Some(ref target) = args.why {
        let paths = out.inventory.why(target);
        if fmt == DepsFormat::Json {
            write_json(&serde_json::json!({ "target": target, "paths": paths }))?;
        } else if paths.is_empty() {
            println!("No dependency path found for '{target}'");
        } else {
            for path in paths {
                println!("{}", path.join(" -> "));
            }
        }
        return Ok(());
    }

    let kind_filter = args.kind.as_deref().map(ComponentKind::parse);
    match fmt {
        DepsFormat::Cyclonedx => {
            let doc = sbom::export_cyclonedx(&out.report.project.name, &out.inventory);
            write_json(&doc)?;
        }
        DepsFormat::Spdx => {
            let doc = sbom::export_spdx(&out.report.project.name, &out.inventory);
            write_json(&doc)?;
        }
        DepsFormat::Json => {
            if let Some(ref k) = kind_filter {
                let mut filtered = out.inventory.clone();
                filtered.components.retain(|c| &c.package.kind == k);
                filtered.declarations.retain(|d| &d.package.kind == k);
                write_json(&filtered)?;
            } else {
                write_json(&out.inventory)?;
            }
        }
        DepsFormat::Text => {
            let needle = args.name.as_deref().map(|s| s.to_ascii_lowercase());
            println!(
                "{} · completeness: {:?} · {} declared, {} resolved",
                out.report.project.name,
                out.inventory.completeness,
                out.inventory.declarations.len(),
                out.inventory.components.len()
            );
            if args.tree {
                for edge in &out.inventory.edges {
                    println!("  {} -> {} ({:?})", edge.from, edge.to, edge.scope);
                }
            } else {
                for comp in &out.inventory.components {
                    if let Some(ref k) = kind_filter
                        && &comp.package.kind != k
                    {
                        continue;
                    }
                    if args.direct && !comp.direct {
                        continue;
                    }
                    if args.transitive && comp.direct {
                        continue;
                    }
                    if let Some(ref n) = needle
                        && !comp.package.name.to_ascii_lowercase().contains(n)
                    {
                        continue;
                    }
                    let ver = comp.package.version.as_deref().unwrap_or("unpinned");
                    let tag = if comp.direct { "direct" } else { "transitive" };
                    let kind_badge = if comp.package.kind == ComponentKind::Package {
                        String::new()
                    } else {
                        format!(" [{}]", comp.package.kind)
                    };
                    println!(
                        "  [{tag}]{kind_badge} {}@{} ({})",
                        comp.package.name, ver, comp.package.ecosystem
                    );
                }
            }
        }
    }

    Ok(())
}

pub fn run_outdated(args: OutdatedCliArgs) -> Result<()> {
    let _ = args.direct;
    let config = GlobalConfig::load().unwrap_or_default();
    let mode = resolve_network_mode(
        config.health.network,
        args.local,
        args.offline,
        args.online,
        args.refresh,
        args.dry_run,
    )?;

    let opts = InspectionOptions {
        network_mode: mode,
        only_categories: Some(vec![CheckCategory::Dependencies, CheckCategory::Updates]),
        ..Default::default()
    };

    let transport = make_transport(mode, &config);
    let cache = open_cache();

    if args.all {
        let roots = select_portfolio_roots(&args.tags, args.project_type.as_deref(), args.starred)?;
        let portfolio = inspect_portfolio(&roots, &config.health, &opts, &*transport, &*cache);
        let rows: Vec<_> = portfolio
            .details
            .iter()
            .map(|d| {
                let filtered: Vec<_> = d
                    .updates
                    .iter()
                    .filter(|u| {
                        if args.compatible {
                            u.has_compatible_update
                        } else {
                            u.has_compatible_update || u.has_major_update
                        }
                    })
                    .cloned()
                    .collect();
                serde_json::json!({
                    "project": d.report.project.name,
                    "root": d.report.project.root,
                    "updates": filtered,
                })
            })
            .collect();
        if args.json {
            write_json(&rows)?;
        } else {
            for r in rows {
                let name = r["project"].as_str().unwrap_or("");
                let arr = r["updates"].as_array().cloned().unwrap_or_default();
                if !arr.is_empty() {
                    println!("{name}: {} update candidate(s)", arr.len());
                }
            }
        }
        return Ok(());
    }

    let root = resolve_current_root(&config, args.workspace)?;
    let out = inspect_project_health(&root, &config.health, &opts, &*transport, &*cache)
        .map_err(|e| anyhow::anyhow!(e))?;

    let filtered: Vec<_> = out
        .updates
        .iter()
        .filter(|u| {
            if args.compatible {
                u.has_compatible_update
            } else {
                u.has_compatible_update || u.has_major_update
            }
        })
        .collect();

    if args.json {
        write_json(&serde_json::json!({
            "project": out.report.project,
            "updates": filtered,
            "providers": out.report.providers,
            "complete": out.report.complete,
        }))?;
    } else if filtered.is_empty() {
        println!(
            "{}: no update candidates found (mode: {:?})",
            out.report.project.name, mode
        );
    } else {
        for u in filtered {
            println!(
                "  {} ({}) resolved={} matching={} latest={}",
                u.package,
                u.ecosystem,
                u.resolved,
                u.latest_matching.as_deref().unwrap_or("-"),
                u.latest_stable.as_deref().unwrap_or("-"),
            );
        }
    }

    Ok(())
}

pub fn run_audit(args: AuditCliArgs) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let mode = resolve_network_mode(
        config.health.network,
        args.local,
        args.offline,
        args.online,
        args.refresh,
        args.dry_run,
    )?;

    let use_osv_scanner = match args.provider.as_deref() {
        None | Some("osv") => false,
        Some("osv-scanner") => true,
        Some(other) => bail!("unknown audit provider '{other}' (expected 'osv' or 'osv-scanner')"),
    };

    let opts = InspectionOptions {
        network_mode: mode,
        only_categories: Some(vec![CheckCategory::Dependencies, CheckCategory::Security]),
        use_osv_scanner,
        allow_external_tools: use_osv_scanner || config.health.allow_external_tools,
        ..Default::default()
    };

    let transport = make_transport(mode, &config);
    let cache = open_cache();
    let exit_policy = ExitCodePolicy {
        fail_on: args.fail_on.map(Into::into),
        require_complete: args.require_complete,
    };

    if args.all {
        let roots = select_portfolio_roots(&args.tags, args.project_type.as_deref(), args.starred)?;
        let portfolio = inspect_portfolio(&roots, &config.health, &opts, &*transport, &*cache);
        if args.json {
            write_json(&portfolio.report)?;
        } else {
            print_portfolio_health(&portfolio.report);
        }
        return Ok(());
    }

    let root = resolve_current_root(&config, args.workspace)?;
    let out = inspect_project_health(&root, &config.health, &opts, &*transport, &*cache)
        .map_err(|e| anyhow::anyhow!(e))?;

    if args.json {
        write_json(&out.report)?;
    } else {
        let sec_findings = out.report.active_findings(None);
        if sec_findings.is_empty() {
            println!(
                "{}: no known vulnerabilities found among {} checked component(s) ({} unchecked)",
                out.report.project.name,
                out.report.coverage.advisory_checked,
                out.report.coverage.advisory_unchecked,
            );
        } else {
            print_project_health(&out.report, None, true);
        }
    }

    let code = exit_policy.evaluate(&out.report);
    if code != 0 {
        return Err(SilentExit(code).into());
    }
    Ok(())
}

pub fn run_toolchains(args: ToolchainsCliArgs) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let mode = resolve_network_mode(
        config.health.network,
        false,
        args.offline,
        args.online,
        false,
        false,
    )?;

    let opts = InspectionOptions {
        network_mode: mode,
        only_categories: Some(vec![CheckCategory::Toolchains, CheckCategory::Lifecycle]),
        allow_toolchain_probes: args.probe || config.health.allow_toolchain_probes,
        ..Default::default()
    };

    let transport = make_transport(mode, &config);
    let cache = open_cache();

    if args.all {
        let roots = select_portfolio_roots(&args.tags, args.project_type.as_deref(), args.starred)?;
        let portfolio = inspect_portfolio(&roots, &config.health, &opts, &*transport, &*cache);
        let rows: Vec<_> = portfolio
            .details
            .iter()
            .map(|d| {
                let tcs: Vec<_> = d
                    .toolchains
                    .iter()
                    .filter(|t| !args.unsupported || t.is_eol == Some(true))
                    .cloned()
                    .collect();
                serde_json::json!({
                    "project": d.report.project.name,
                    "root": d.report.project.root,
                    "toolchains": tcs,
                })
            })
            .collect();
        if args.json {
            write_json(&rows)?;
        } else {
            for r in rows {
                let name = r["project"].as_str().unwrap_or("");
                let arr = r["toolchains"].as_array().cloned().unwrap_or_default();
                if !arr.is_empty() {
                    println!("{name}:");
                    for tc in arr {
                        println!(
                            "  {} required={} selected={} status={}",
                            tc["tool"].as_str().unwrap_or(""),
                            tc["required"].as_str().unwrap_or(""),
                            tc["selected"].as_str().unwrap_or("-"),
                            tc["status"].as_str().unwrap_or(""),
                        );
                    }
                }
            }
        }
        return Ok(());
    }

    let root = resolve_current_root(&config, args.workspace)?;
    let out = inspect_project_health(&root, &config.health, &opts, &*transport, &*cache)
        .map_err(|e| anyhow::anyhow!(e))?;

    let tcs: Vec<_> = out
        .toolchains
        .iter()
        .filter(|t| !args.unsupported || t.is_eol == Some(true))
        .collect();

    if args.json {
        write_json(&serde_json::json!({
            "project": out.report.project,
            "toolchains": tcs,
            "providers": out.report.providers,
        }))?;
    } else if tcs.is_empty() {
        println!(
            "{}: no declared toolchains detected",
            out.report.project.name
        );
    } else {
        println!("{}", out.report.project.name);
        for tc in tcs {
            let eol_note = if tc.is_eol == Some(true) {
                " [EOL]"
            } else {
                ""
            };
            println!(
                "  {:<10} required={:<12} selected={:<12} {:?}{eol_note}",
                tc.tool,
                tc.required,
                tc.selected.as_deref().unwrap_or("-"),
                tc.status,
            );
        }
    }

    Ok(())
}

pub fn run_status(args: StatusCliArgs) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let mode = resolve_network_mode(
        config.health.network,
        false,
        args.offline,
        args.online,
        false,
        false,
    )?;

    let opts = InspectionOptions {
        network_mode: mode,
        only_categories: Some(vec![CheckCategory::Repository, CheckCategory::Ci]),
        include_vcs_status: true,
        ..Default::default()
    };

    let transport = make_transport(mode, &config);
    let cache = open_cache();

    if args.all {
        let roots = select_portfolio_roots(&args.tags, args.project_type.as_deref(), args.starred)?;
        let portfolio = inspect_portfolio(&roots, &config.health, &opts, &*transport, &*cache);
        if args.json {
            write_json(&portfolio.report)?;
        } else {
            for proj in &portfolio.report.projects {
                let dirty = proj
                    .snapshot
                    .dirty
                    .map(|d| if d { "dirty" } else { "clean" })
                    .unwrap_or("unknown");
                println!(
                    "{:<24} vcs={:<8} state={}",
                    proj.project.name,
                    proj.project.vcs.as_deref().unwrap_or("none"),
                    dirty
                );
            }
        }
        return Ok(());
    }

    let root = resolve_current_root(&config, args.workspace)?;
    let out = inspect_project_health(&root, &config.health, &opts, &*transport, &*cache)
        .map_err(|e| anyhow::anyhow!(e))?;

    if args.json {
        write_json(&serde_json::json!({
            "project": out.report.project,
            "snapshot": out.report.snapshot,
            "ci": out.ci,
            "observations": out.report.observations,
            "findings": out.report.findings,
        }))?;
    } else {
        println!(
            "{} · vcs: {} · dirty: {:?}",
            out.report.project.name,
            out.report.project.vcs.as_deref().unwrap_or("none"),
            out.report.snapshot.dirty
        );
        if let Some(ref ci) = out.ci {
            println!("  CI ({:?}): {}", ci.status, ci.summary);
        }
    }

    Ok(())
}

fn print_project_health(
    report: &libpado::inspection::InspectionReport,
    min_severity: Option<Severity>,
    explain: bool,
) {
    let ecos = if report.project.ecosystems.is_empty() {
        "unknown".to_string()
    } else {
        report
            .project
            .ecosystems
            .iter()
            .map(|e| e.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "{} ({ecos}{})",
        report.project.name,
        report
            .project
            .vcs
            .as_deref()
            .map(|v| format!(" · {v}"))
            .unwrap_or_default()
    );

    let findings = report.active_findings(min_severity);
    if findings.is_empty() {
        println!("  PASS  No active findings");
    } else {
        for f in findings {
            let tag = match f.severity {
                Severity::Error => "FAIL",
                Severity::Warning => "WARN",
                Severity::Info => "INFO",
            };
            println!("  {tag:<4}  [{}] {}", f.rule_id, f.message);
            if explain && let Some(ref exp) = f.explanation {
                println!("        {exp}");
            }
        }
    }

    if !report.planned_operations.is_empty() {
        println!(
            "  Planned operations (dry-run): {}",
            report.planned_operations.len()
        );
        for op in &report.planned_operations {
            println!("    {} {} ({})", op.action, op.target, op.reason);
        }
    }

    println!(
        "  Summary: {} error(s), {} warning(s), {} info(s), {} suppressed · complete={}",
        report.summary.errors,
        report.summary.warnings,
        report.summary.infos,
        report.summary.suppressed,
        report.complete
    );
}

fn print_portfolio_health(portfolio: &libpado::inspection::PortfolioReport) {
    println!(
        "Portfolio: {} projects · {} need attention · {} incomplete",
        portfolio.summary.total_projects,
        portfolio.summary.projects_needing_attention,
        portfolio.summary.incomplete_projects,
    );
    println!(
        "  Errors: {} · Warnings: {} · Vulns: {} project(s) · Failed CI: {} · Toolchains: {} · EOL: {}",
        portfolio.summary.total_errors,
        portfolio.summary.total_warnings,
        portfolio.summary.projects_with_vulnerabilities,
        portfolio.summary.projects_with_failed_ci,
        portfolio.summary.projects_with_toolchain_issues,
        portfolio.summary.projects_with_unsupported_runtimes,
    );
    println!(
        "  Deduplication: {} occurrences -> {} unique package versions ({} remote reqs, {} cache hits)",
        portfolio.deduplication.package_occurrences,
        portfolio.deduplication.unique_package_versions,
        portfolio.deduplication.remote_requests_made,
        portfolio.deduplication.cache_hits,
    );
}

pub fn run_ecosystems(json: bool) -> Result<()> {
    let extractors = builtin_extractors();
    let rows: Vec<_> = extractors
        .iter()
        .map(|ext| {
            let desc = ext.descriptor();
            let caps = ext.capabilities();
            serde_json::json!({
                "id": desc.id,
                "name": desc.name,
                "ecosystems": desc.ecosystems,
                "capabilities": caps,
            })
        })
        .collect();

    if json {
        write_json(&rows)?;
    } else {
        println!("Registered native extractors ({}):", rows.len());
        for row in &rows {
            let id = row["id"].as_str().unwrap_or("");
            let ecos = row["ecosystems"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let caps = &row["capabilities"];
            let flag = |k: &str| {
                if caps[k].as_bool().unwrap_or(false) {
                    "yes"
                } else {
                    "no"
                }
            };
            println!(
                "  {id:<22} [{ecos}]  decl:{} res:{} adv:{} meta:{}",
                flag("declarations"),
                flag("resolved_inventory"),
                flag("advisories"),
                flag("update_candidates"),
            );
        }
    }
    Ok(())
}

pub fn run_providers(capability: Option<&str>, ecosystem: Option<&str>, json: bool) -> Result<()> {
    let providers = [
        serde_json::json!({
            "id": "deps.dev",
            "capabilities": ["package-versions", "package-metadata", "dependency-graph", "licenses"],
            "ecosystems": ["cargo", "npm", "pnpm", "yarn", "bun", "pypi", "go", "maven", "gradle", "nuget", "rubygems"],
        }),
        serde_json::json!({
            "id": "osv",
            "capabilities": ["advisories"],
            "ecosystems": ["cargo", "npm", "pnpm", "yarn", "bun", "pypi", "go", "maven", "gradle", "nuget", "rubygems", "packagist", "pub", "hex", "swift", "github-actions"],
        }),
        serde_json::json!({
            "id": "endoflife.date",
            "capabilities": ["release-lifecycle"],
            "ecosystems": ["python", "node", "go", "rust", "ruby", "php", "dotnet", "java"],
        }),
        serde_json::json!({
            "id": "forge",
            "capabilities": ["repository-metadata", "continuous-integration", "releases"],
            "ecosystems": ["github", "gitlab"],
        }),
        serde_json::json!({
            "id": "native-registries",
            "capabilities": ["package-versions", "package-metadata", "licenses"],
            "ecosystems": ["cargo", "npm", "pypi", "packagist", "pub", "hex", "deno"],
        }),
        serde_json::json!({
            "id": "cisa-kev",
            "capabilities": ["advisories"],
            "ecosystems": ["*"],
        }),
        serde_json::json!({
            "id": "first-epss",
            "capabilities": ["advisories"],
            "ecosystems": ["*"],
        }),
    ];

    let cap_filter = capability.map(|s| s.trim().to_ascii_lowercase());
    let eco_filter = ecosystem.map(|s| s.trim().to_ascii_lowercase());

    let filtered: Vec<_> = providers
        .into_iter()
        .filter(|p| {
            cap_filter.as_deref().is_none_or(|c| {
                p["capabilities"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(c)))
            })
        })
        .filter(|p| {
            eco_filter.as_deref().is_none_or(|e| {
                p["ecosystems"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(e)))
            })
        })
        .collect();

    if json {
        write_json(&filtered)?;
    } else {
        println!("Configured remote providers ({}):", filtered.len());
        for p in &filtered {
            let id = p["id"].as_str().unwrap_or("");
            let caps = p["capabilities"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            println!("  {id:<16} caps: {caps}");
        }
    }
    Ok(())
}
