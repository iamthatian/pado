use anyhow::{Context, Result};
use serde::Serialize;
use std::process::Command;

use super::common::{check_status, resolve_current_root, run_fzf_passthrough};
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_paths, write_tsv_rows,
};

fn current_root(workspace: bool) -> Result<std::path::PathBuf> {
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

pub fn run_tree(workspace: bool) -> Result<()> {
    let root = current_root(workspace)?;

    let status = Command::new("tree")
        .current_dir(root)
        .status()
        .context("failed to execute tree command - is it installed?")?;

    check_status(status)
}

pub fn run_files(
    pattern: Option<String>,
    workspace: bool,
    format: Option<OutputFormat>,
    json: bool,
    null: bool,
) -> Result<()> {
    let fmt = resolve_output_format(format, json, false, null)?;
    let root = current_root(workspace)?;

    let mut files = libpado::list_project_files(&root, pattern.as_deref())
        .context("failed to list project files")?;
    files.sort();

    let root_str = root.to_string_lossy().into_owned();
    match fmt {
        OutputFormat::Json => {
            let records: Vec<FileRecord> = files
                .iter()
                .map(|f| {
                    let rel = f.strip_prefix(&root).unwrap_or(f.as_path());
                    FileRecord {
                        schema_version: OUTPUT_SCHEMA_VERSION,
                        root: root_str.clone(),
                        path: rel.to_string_lossy().into_owned(),
                        abs_path: f.to_string_lossy().into_owned(),
                    }
                })
                .collect();
            write_json(&records)
        }
        OutputFormat::Jsonl => {
            let records = files.iter().map(|f| {
                let rel = f.strip_prefix(&root).unwrap_or(f.as_path());
                FileRecord {
                    schema_version: OUTPUT_SCHEMA_VERSION,
                    root: root_str.clone(),
                    path: rel.to_string_lossy().into_owned(),
                    abs_path: f.to_string_lossy().into_owned(),
                }
            });
            write_jsonl(records)
        }
        OutputFormat::Tsv => {
            let rows = files.iter().map(|f| {
                let rel = f.strip_prefix(&root).unwrap_or(f.as_path());
                vec![
                    root_str.clone(),
                    rel.to_string_lossy().into_owned(),
                    f.to_string_lossy().into_owned(),
                ]
            });
            write_tsv_rows(rows)
        }
        OutputFormat::Path | OutputFormat::Text => write_paths(files, null),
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
