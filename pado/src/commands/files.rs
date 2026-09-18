use anyhow::{Context, Result};
use chrono::Utc;
use libpado::{ProjectFilter, SortOrder};
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;

use super::common::{
    check_status, deduplicate_nested_roots, resolve_current_root, run_fzf_passthrough,
};
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_paths, write_tsv_rows,
};

fn current_root(workspace: bool) -> Result<PathBuf> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    resolve_current_root(&config, workspace)
}

#[derive(Debug, Serialize)]
struct FileRecord {
    schema_version: u32,
    root: String,
    path: String,
    abs_path: String,
}

pub struct FilesCliArgs {
    pub pattern: Option<String>,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub checkouts: bool,
    pub workspace: bool,
    pub format: Option<OutputFormat>,
    pub json: bool,
    pub null: bool,
}

pub fn run_tree(workspace: bool) -> Result<()> {
    let root = current_root(workspace)?;

    let status = Command::new("tree")
        .current_dir(root)
        .status()
        .context("failed to execute tree command - is it installed?")?;

    check_status(status)
}

pub fn run_files(args: FilesCliArgs) -> Result<()> {
    let fmt = resolve_output_format(args.format, args.json, false, args.null)?;
    let multi = args.all || !args.tags.is_empty() || args.project_type.is_some() || args.starred;

    let roots: Vec<PathBuf> = if multi {
        let store = pado::default_project_store().context("failed to resolve project store")?;
        let registry = store
            .load_readonly()
            .context("failed to load project list")?;
        let filter = ProjectFilter {
            exclude: None,
            project_type: args.project_type,
            tags: args.tags,
            starred_only: args.starred,
        };
        let now = Utc::now();
        let raw: Vec<PathBuf> = if args.checkouts {
            registry
                .filter(&filter, SortOrder::Name, now)
                .into_iter()
                .map(|p| p.path.clone())
                .filter(|p| p.exists())
                .collect()
        } else {
            registry
                .logical_projects(&filter, SortOrder::Name, now)
                .into_iter()
                .map(|v| v.preferred.path.clone())
                .filter(|p| p.exists())
                .collect()
        };
        deduplicate_nested_roots(raw, |p| p.as_path())
    } else {
        vec![current_root(args.workspace)?]
    };

    let mut all_records: Vec<FileRecord> = Vec::new();
    let mut all_paths: Vec<PathBuf> = Vec::new();

    for root in roots {
        let mut files = libpado::list_project_files(&root, args.pattern.as_deref())
            .with_context(|| format!("failed to list project files in {}", root.display()))?;
        files.sort();
        let root_str = root.to_string_lossy().into_owned();
        for f in files {
            let rel = f.strip_prefix(&root).unwrap_or(f.as_path());
            all_records.push(FileRecord {
                schema_version: OUTPUT_SCHEMA_VERSION,
                root: root_str.clone(),
                path: rel.to_string_lossy().into_owned(),
                abs_path: f.to_string_lossy().into_owned(),
            });
            all_paths.push(f);
        }
    }

    match fmt {
        OutputFormat::Json => write_json(&all_records),
        OutputFormat::Jsonl => write_jsonl(all_records),
        OutputFormat::Tsv => write_tsv_rows(
            all_records
                .into_iter()
                .map(|r| vec![r.root, r.path, r.abs_path]),
        ),
        OutputFormat::Path | OutputFormat::Text => write_paths(all_paths, args.null),
    }
}

pub fn run_find(pattern: String, print: bool, workspace: bool) -> Result<()> {
    let root = current_root(workspace)?;

    let mut files =
        libpado::list_project_files(&root, Some(&pattern)).context("failed to find files")?;
    files.sort();

    if print {
        write_paths(files, false)
    } else {
        let lines: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
        run_fzf_passthrough(&lines)
    }
}
