use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::PathBuf;

use super::common::resolve_current_root;
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_tsv_rows,
};

pub fn run_type() -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let root = resolve_current_root(&config, false)?;
    let entries = libpado::RootEntries::scan(&root).unwrap_or_default();
    let project_cfg = libpado::ProjectConfig::load(&root).ok().flatten();
    let project_types = libpado::detect_project_type_names(
        &root,
        &entries,
        &config.project_types,
        project_cfg.as_ref().and_then(|c| c.language.as_deref()),
    );

    if project_types.is_empty() {
        let det = config.detector_registry().detect_from_entries(&root, &entries);
        let ids = det.all_ids();
        if ids.is_empty() {
            println!("unknown");
        } else {
            println!("{}", ids.join(", "));
        }
    } else {
        println!("{}", project_types.join(", "));
    }

    Ok(())
}

#[derive(Debug, Serialize)]
struct EvidenceRecord {
    id: String,
    category: String,
    marker: String,
    reason: String,
}

impl From<libpado::DetectionEvidence> for EvidenceRecord {
    fn from(e: libpado::DetectionEvidence) -> Self {
        Self {
            id: e.id,
            category: e.category.as_str().to_string(),
            marker: e.marker,
            reason: e.reason,
        }
    }
}

#[derive(Debug, Serialize)]
struct WorkspaceSummary {
    kind: String,
}

#[derive(Debug, Serialize)]
struct DetectRecord {
    schema_version: u32,
    root: String,
    package_root: Option<String>,
    workspace_root: Option<String>,
    repo_root: Option<String>,
    vcs: Option<String>,
    ecosystems: Vec<String>,
    build_systems: Vec<String>,
    task_runners: Vec<String>,
    frameworks: Vec<String>,
    infrastructure: Vec<String>,
    workspaces: Vec<String>,
    workspace: Option<WorkspaceSummary>,
    evidence: Vec<EvidenceRecord>,
}

pub fn run_detect(
    path: Option<PathBuf>,
    workspace: bool,
    explain: bool,
    format: Option<OutputFormat>,
    json: bool,
) -> Result<()> {
    let fmt = resolve_output_format(format, json, false, false)?;
    if matches!(fmt, OutputFormat::Path) {
        bail!("--format path is not supported for 'pado detect'");
    }

    let config = pado::GlobalConfig::load().unwrap_or_default();
    let start = match path {
        Some(p) => p,
        None => std::env::current_dir().context("failed to get current directory")?,
    };

    let markers = config.effective_markers();
    let roots = libpado::resolve_roots_with_markers(&start, &markers)
        .context("no project or workspace root found")?;

    let root = if workspace {
        roots
            .workspace_root
            .clone()
            .or_else(|| roots.package_root.clone())
            .or_else(|| roots.repo_root.clone())
            .context("no project or workspace root found")?
    } else {
        roots
            .package_root
            .clone()
            .or_else(|| roots.workspace_root.clone())
            .or_else(|| roots.repo_root.clone())
            .context("no project root found")?
    };

    let registry = config.detector_registry();
    let entries = libpado::RootEntries::scan(&root).context("failed to read project root")?;
    let det = registry.detect_from_entries(&root, &entries);

    let ws_summary = roots
        .workspace_kind
        .map(|k| WorkspaceSummary {
            kind: k.as_str().to_string(),
        })
        .or_else(|| {
            det.workspaces.first().map(|w| WorkspaceSummary {
                kind: w.clone(),
            })
        });

    let record = DetectRecord {
        schema_version: OUTPUT_SCHEMA_VERSION,
        root: root.to_string_lossy().into_owned(),
        package_root: roots
            .package_root
            .map(|p| p.to_string_lossy().into_owned()),
        workspace_root: roots
            .workspace_root
            .map(|p| p.to_string_lossy().into_owned()),
        repo_root: roots.repo_root.map(|p| p.to_string_lossy().into_owned()),
        vcs: det.vcs.map(|v| v.as_str().to_string()),
        ecosystems: det.ecosystems,
        build_systems: det.build_systems,
        task_runners: det.task_runners,
        frameworks: det.frameworks,
        infrastructure: det.infrastructure,
        workspaces: det.workspaces,
        workspace: ws_summary,
        evidence: det.evidence.into_iter().map(EvidenceRecord::from).collect(),
    };

    match fmt {
        OutputFormat::Json => write_json(&record),
        OutputFormat::Jsonl => write_jsonl([record]),
        OutputFormat::Tsv => write_tsv_rows([vec![
            record.root,
            record.vcs.unwrap_or_default(),
            record.ecosystems.join(","),
            record.build_systems.join(","),
            record.infrastructure.join(","),
            record.workspaces.join(","),
        ]]),
        OutputFormat::Text => {
            println!("Root:           {}", record.root);
            if let Some(pkg) = &record.package_root {
                println!("Package root:   {}", pkg);
            }
            if let Some(ws) = &record.workspace_root {
                println!("Workspace root: {}", ws);
            }
            if let Some(rr) = &record.repo_root {
                println!("Repo root:      {}", rr);
            }
            if let Some(vcs) = &record.vcs {
                println!("VCS:            {}", vcs);
            }
            if !record.ecosystems.is_empty() {
                println!("Ecosystems:     {}", record.ecosystems.join(", "));
            }
            if !record.build_systems.is_empty() {
                println!("Build systems:  {}", record.build_systems.join(", "));
            }
            if !record.task_runners.is_empty() {
                println!("Task runners:   {}", record.task_runners.join(", "));
            }
            if !record.frameworks.is_empty() {
                println!("Frameworks:     {}", record.frameworks.join(", "));
            }
            if !record.infrastructure.is_empty() {
                println!("Infrastructure: {}", record.infrastructure.join(", "));
            }
            if !record.workspaces.is_empty() {
                println!("Workspaces:     {}", record.workspaces.join(", "));
            }
            if explain && !record.evidence.is_empty() {
                println!("Evidence:");
                for ev in &record.evidence {
                    println!(
                        "  [{:<14}] {:<16} marker={} ({})",
                        ev.category, ev.id, ev.marker, ev.reason
                    );
                }
            }
            Ok(())
        }
        OutputFormat::Path => unreachable!(),
    }
}

#[derive(Debug, Serialize)]
struct DetectorTypeRecord {
    schema_version: u32,
    id: String,
    category: String,
    root_marker: bool,
    enabled: bool,
    source: String,
}

pub fn run_types(
    category: Option<String>,
    format: Option<OutputFormat>,
    json: bool,
) -> Result<()> {
    let fmt = resolve_output_format(format, json, false, false)?;
    if matches!(fmt, OutputFormat::Path) {
        bail!("--format path is not supported for 'pado types'");
    }

    let config = pado::GlobalConfig::load().unwrap_or_default();
    let registry = config.detector_registry();

    let records: Vec<DetectorTypeRecord> = registry
        .definitions()
        .iter()
        .filter(|d| {
            category
                .as_deref()
                .map(|cat| d.category.as_str().eq_ignore_ascii_case(cat))
                .unwrap_or(true)
        })
        .map(|d| DetectorTypeRecord {
            schema_version: OUTPUT_SCHEMA_VERSION,
            id: d.id.clone(),
            category: d.category.as_str().to_string(),
            root_marker: d.root_marker,
            enabled: d.enabled,
            source: d.source.as_str().to_string(),
        })
        .collect();

    match fmt {
        OutputFormat::Json => write_json(&records),
        OutputFormat::Jsonl => write_jsonl(records),
        OutputFormat::Tsv => write_tsv_rows(records.into_iter().map(|r| {
            vec![
                r.id,
                r.category,
                r.root_marker.to_string(),
                r.enabled.to_string(),
                r.source,
            ]
        })),
        OutputFormat::Text => {
            for r in records {
                let root_flag = if r.root_marker { "root" } else { "meta" };
                let state = if r.enabled { "" } else { " (disabled)" };
                println!(
                    "{:<18} {:<15} {:<5} [{}]{}",
                    r.id, r.category, root_flag, r.source, state
                );
            }
            Ok(())
        }
        OutputFormat::Path => unreachable!(),
    }
}

#[derive(Debug, Serialize)]
struct WorkspaceMemberRecord {
    name: String,
    path: String,
}

#[derive(Debug, Serialize)]
struct InspectRecord {
    schema_version: u32,
    root: String,
    package_root: Option<String>,
    workspace_root: Option<String>,
    repo_root: Option<String>,
    project_types: Vec<String>,
    ecosystems: Vec<String>,
    build_systems: Vec<String>,
    task_runners: Vec<String>,
    frameworks: Vec<String>,
    infrastructure: Vec<String>,
    workspaces: Vec<String>,
    evidence: Vec<EvidenceRecord>,
    vcs: Option<String>,
    monorepo: bool,
    workspace_kind: Option<String>,
    declared_members: Vec<WorkspaceMemberRecord>,
    nested_projects: Vec<String>,
    file_count: usize,
}

pub fn run_inspect(
    path: Option<PathBuf>,
    workspace: bool,
    explain: bool,
    format: Option<OutputFormat>,
    json: bool,
) -> Result<()> {
    let fmt = resolve_output_format(format, json, false, false)?;
    if matches!(fmt, OutputFormat::Path) {
        bail!("--format path is not supported for 'pado inspect'");
    }

    let config = pado::GlobalConfig::load().unwrap_or_default();
    let start = match path {
        Some(p) => p,
        None => std::env::current_dir().context("failed to get current directory")?,
    };

    let markers = config.effective_markers();
    let roots = libpado::resolve_roots_with_markers(&start, &markers)
        .context("no project or workspace root found")?;

    let root = if workspace {
        roots
            .workspace_root
            .clone()
            .or_else(|| roots.package_root.clone())
            .or_else(|| roots.repo_root.clone())
            .context("no project or workspace root found")?
    } else {
        roots
            .package_root
            .clone()
            .or_else(|| roots.workspace_root.clone())
            .or_else(|| roots.repo_root.clone())
            .context("no project root found")?
    };

    let info = libpado::inspect_project_root(&root).context("failed to inspect project")?;
    let ws_layout = roots
        .workspace_root
        .as_deref()
        .and_then(libpado::inspect_workspace)
        .or_else(|| libpado::inspect_workspace(&root));

    let (declared_members, nested_projects) = match ws_layout {
        Some(layout) => (
            layout
                .declared_members
                .into_iter()
                .map(|m| WorkspaceMemberRecord {
                    name: m.name,
                    path: m.path.to_string_lossy().into_owned(),
                })
                .collect(),
            layout
                .nested_projects
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        ),
        None => (
            Vec::new(),
            info.subprojects
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        ),
    };

    let entries = libpado::RootEntries::scan(&root).unwrap_or_default();
    let project_cfg = libpado::ProjectConfig::load(&root).ok().flatten();
    let detected_types = libpado::detect_project_type_names(
        &root,
        &entries,
        &config.project_types,
        project_cfg.as_ref().and_then(|c| c.language.as_deref()),
    );
    let det = config.detector_registry().detect_from_entries(&root, &entries);

    let record = InspectRecord {
        schema_version: OUTPUT_SCHEMA_VERSION,
        root: info.root.to_string_lossy().into_owned(),
        package_root: roots
            .package_root
            .map(|p| p.to_string_lossy().into_owned()),
        workspace_root: roots
            .workspace_root
            .map(|p| p.to_string_lossy().into_owned()),
        repo_root: roots.repo_root.map(|p| p.to_string_lossy().into_owned()),
        project_types: detected_types,
        ecosystems: det.ecosystems,
        build_systems: det.build_systems,
        task_runners: det.task_runners,
        frameworks: det.frameworks,
        infrastructure: det.infrastructure,
        workspaces: det.workspaces,
        evidence: det.evidence.into_iter().map(EvidenceRecord::from).collect(),
        vcs: info.vcs.map(|v| v.as_str().to_string()),
        monorepo: info.monorepo,
        workspace_kind: roots
            .workspace_kind
            .or(info.workspace_kind)
            .map(|w| w.as_str().to_string()),
        declared_members,
        nested_projects,
        file_count: info.file_count,
    };

    match fmt {
        OutputFormat::Json => write_json(&record),
        OutputFormat::Jsonl => write_jsonl([record]),
        OutputFormat::Tsv => write_tsv_rows([vec![
            record.root,
            record.project_types.join(","),
            record.vcs.unwrap_or_default(),
            record.workspace_kind.unwrap_or_default(),
            record.file_count.to_string(),
        ]]),
        OutputFormat::Text => {
            println!("Root:           {}", record.root);
            if let Some(pkg) = &record.package_root {
                println!("Package root:   {}", pkg);
            }
            if let Some(ws) = &record.workspace_root {
                println!("Workspace root: {}", ws);
            }
            if let Some(rr) = &record.repo_root {
                println!("Repo root:      {}", rr);
            }
            println!(
                "Types:          {}",
                if record.project_types.is_empty() {
                    "unknown".to_string()
                } else {
                    record.project_types.join(", ")
                }
            );
            if !record.ecosystems.is_empty() {
                println!("Ecosystems:     {}", record.ecosystems.join(", "));
            }
            if !record.build_systems.is_empty() {
                println!("Build systems:  {}", record.build_systems.join(", "));
            }
            if !record.task_runners.is_empty() {
                println!("Task runners:   {}", record.task_runners.join(", "));
            }
            if !record.frameworks.is_empty() {
                println!("Frameworks:     {}", record.frameworks.join(", "));
            }
            if !record.infrastructure.is_empty() {
                println!("Infrastructure: {}", record.infrastructure.join(", "));
            }
            if let Some(vcs) = &record.vcs {
                println!("VCS:            {}", vcs);
            }
            if let Some(wk) = &record.workspace_kind {
                println!("Workspace kind: {}", wk);
            }
            println!("Files:          {}", record.file_count);
            if explain && !record.evidence.is_empty() {
                println!("Evidence:");
                for ev in &record.evidence {
                    println!(
                        "  [{:<14}] {:<16} marker={} ({})",
                        ev.category, ev.id, ev.marker, ev.reason
                    );
                }
            }
            if !record.declared_members.is_empty() {
                println!("Workspace members ({}):", record.declared_members.len());
                for m in &record.declared_members {
                    println!("  {} ({})", m.name, m.path);
                }
            }
            if !record.nested_projects.is_empty() {
                println!("Nested projects ({}):", record.nested_projects.len());
                for sub in &record.nested_projects {
                    println!("  {}", sub);
                }
            }
            Ok(())
        }
        OutputFormat::Path => unreachable!(),
    }
}
