use anyhow::{Context, Result, bail};
use clap::Subcommand;
use libpado::{ProjectRegistry, ProjectStore, QueryOptions};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::common::resolve_current_root;
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_tsv_rows,
};

#[derive(Subcommand)]
pub enum TagCommands {
    /// Add one or more tags to a tracked project (by name, path, or '.')
    Add {
        /// Project name, path, or '.' for current project
        project: String,
        /// Tag(s) to add
        #[arg(required = true)]
        tags: Vec<String>,
    },
    /// Remove one or more tags from a tracked project (by name, path, or '.')
    Remove {
        /// Project name, path, or '.' for current project
        project: String,
        /// Tag(s) to remove
        #[arg(required = true)]
        tags: Vec<String>,
    },
    /// List tags across all tracked projects or for a specific project
    List {
        /// Optional project name, path, or '.' for current project
        project: Option<String>,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Serialize)]
struct TagCountRecord {
    schema_version: u32,
    tag: String,
    count: usize,
}

fn resolve_tracked_project_path(
    registry: &ProjectRegistry,
    target: &str,
    config: &pado::GlobalConfig,
) -> Result<PathBuf> {
    if target == "." {
        let root = resolve_current_root(config, false)?;
        let canon = root.canonicalize().unwrap_or(root);
        if registry.contains(&canon) {
            return Ok(canon);
        }
        bail!(
            "current project '{}' is not tracked; run 'pado add' first",
            canon.display()
        );
    }

    let as_path = Path::new(target);
    if registry.contains(as_path) {
        return Ok(as_path.to_path_buf());
    }
    if let Ok(canon) = as_path.canonicalize() {
        if registry.contains(&canon) {
            return Ok(canon);
        }
        if let Ok(root) =
            libpado::find_project_root_with_markers(&canon, &config.markers.additional)
            && let Ok(root_canon) = root.canonicalize()
            && registry.contains(&root_canon)
        {
            return Ok(root_canon);
        }
    }

    // Exact case-insensitive project name match
    let exact: Vec<&libpado::TrackedProject> = registry
        .values()
        .filter(|p| p.name.eq_ignore_ascii_case(target))
        .collect();
    if exact.len() == 1 {
        return Ok(exact[0].path.clone());
    }
    if exact.len() > 1 {
        let paths: Vec<String> = exact.iter().map(|p| p.path.display().to_string()).collect();
        bail!(
            "ambiguous project name '{}' matches multiple projects: {}",
            target,
            paths.join(", ")
        );
    }

    // Fallback to frecency query match
    let matches = registry.query(
        &QueryOptions {
            keywords: vec![target.to_string()],
            ..Default::default()
        },
        chrono::Utc::now(),
    );
    if let Some(best) = matches.first() {
        return Ok(best.project.path.clone());
    }

    bail!("tracked project not found: '{}'", target)
}

pub fn run_tag(command: TagCommands) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();

    match command {
        TagCommands::Add { project, tags } => {
            let store = pado::default_project_store().context("failed to resolve project store")?;
            let mut resolved_path = PathBuf::new();
            let result = store.update(|registry| {
                let target_path = resolve_tracked_project_path(registry, &project, &config)
                    .map_err(|e| libpado::PadoError::InvalidPath(e.to_string()))?;
                for tag in &tags {
                    registry.add_tag(&target_path, tag.clone());
                }
                resolved_path = target_path;
                Ok(())
            });
            result.context("failed to add tag(s)")?;
            println!(
                "Added tag(s) [{}] to {}",
                tags.join(", "),
                resolved_path.display()
            );
            Ok(())
        }
        TagCommands::Remove { project, tags } => {
            let store = pado::default_project_store().context("failed to resolve project store")?;
            let mut resolved_path = PathBuf::new();
            let mut removed_any = false;
            let result = store.update(|registry| {
                let target_path = resolve_tracked_project_path(registry, &project, &config)
                    .map_err(|e| libpado::PadoError::InvalidPath(e.to_string()))?;
                for tag in &tags {
                    if registry.remove_tag(&target_path, tag) {
                        removed_any = true;
                    }
                }
                resolved_path = target_path;
                Ok(())
            });
            result.context("failed to remove tag(s)")?;
            if removed_any {
                println!(
                    "Removed tag(s) [{}] from {}",
                    tags.join(", "),
                    resolved_path.display()
                );
            } else {
                eprintln!(
                    "None of the specified tags were present on {}",
                    resolved_path.display()
                );
            }
            Ok(())
        }
        TagCommands::List {
            project,
            format,
            json,
        } => {
            let fmt = resolve_output_format(format, json, false, false)?;
            let store = pado::default_project_store().context("failed to resolve project store")?;
            let registry = store
                .load_readonly()
                .context("failed to load project list")?;

            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            if let Some(target) = project {
                let path = resolve_tracked_project_path(&registry, &target, &config)?;
                if let Some(proj) = registry.get(&path) {
                    for tag in &proj.tags {
                        *counts.entry(tag.clone()).or_insert(0) += 1;
                    }
                }
            } else {
                for proj in registry.values() {
                    for tag in &proj.tags {
                        *counts.entry(tag.clone()).or_insert(0) += 1;
                    }
                }
            }

            let records: Vec<TagCountRecord> = counts
                .into_iter()
                .map(|(tag, count)| TagCountRecord {
                    schema_version: OUTPUT_SCHEMA_VERSION,
                    tag,
                    count,
                })
                .collect();

            match fmt {
                OutputFormat::Json => write_json(&records),
                OutputFormat::Jsonl => write_jsonl(records),
                OutputFormat::Tsv => write_tsv_rows(
                    records
                        .into_iter()
                        .map(|r| vec![r.tag, r.count.to_string()]),
                ),
                OutputFormat::Path => {
                    bail!("--format path is not supported for 'pado tag list'");
                }
                OutputFormat::Text => {
                    if records.is_empty() {
                        eprintln!("No tags found.");
                        return Ok(());
                    }
                    for r in records {
                        println!("{}\t{}", r.tag, r.count);
                    }
                    Ok(())
                }
            }
        }
    }
}
