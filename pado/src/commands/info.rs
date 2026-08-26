use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::PathBuf;

use super::common::resolve_current_root;
use super::output::{OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json};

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
        println!("unknown");
    } else {
        println!("{}", project_types.join(", "));
    }

    Ok(())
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
        OutputFormat::Jsonl => super::output::write_jsonl([record]),
        OutputFormat::Tsv => super::output::write_tsv_rows([vec![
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
            if let Some(vcs) = &record.vcs {
                println!("VCS:            {}", vcs);
            }
            if let Some(wk) = &record.workspace_kind {
                println!("Workspace kind: {}", wk);
            }
            println!("Files:          {}", record.file_count);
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
