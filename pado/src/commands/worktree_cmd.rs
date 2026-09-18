use anyhow::{Context, Result, bail};
use libpado::{CheckoutRole, ProjectRegistry, ProjectStore, QueryOptions};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::common::resolve_current_root;
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_paths, write_tsv_rows,
};

#[derive(Debug, Serialize)]
struct CheckoutRecord {
    schema_version: u32,
    path: String,
    name: String,
    role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    worktree_name: Option<String>,
    tracked: bool,
    preferred: bool,
    exists: bool,
}

#[derive(Debug, Serialize)]
struct AliasRecord {
    schema_version: u32,
    alias: String,
    path: String,
}

fn resolve_project_target(
    registry: &ProjectRegistry,
    target: Option<&str>,
    config: &pado::GlobalConfig,
) -> Result<PathBuf> {
    let Some(target) = target else {
        let root = resolve_current_root(config, false)?;
        return Ok(root.canonicalize().unwrap_or(root));
    };

    if target == "." {
        let root = resolve_current_root(config, false)?;
        return Ok(root.canonicalize().unwrap_or(root));
    }

    if let Some(alias_path) = registry.resolve_alias(target) {
        return Ok(alias_path.to_path_buf());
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
        {
            return Ok(root.canonicalize().unwrap_or(root));
        }
        return Ok(canon);
    }

    let exact: Vec<&libpado::TrackedProject> = registry
        .values()
        .filter(|p| p.name.eq_ignore_ascii_case(target))
        .collect();
    if exact.len() == 1 {
        return Ok(exact[0].path.clone());
    }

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

    bail!("project not found: '{}'", target)
}

pub fn run_checkouts(
    project: Option<String>,
    prefer: Option<PathBuf>,
    format: Option<OutputFormat>,
    json: bool,
    null: bool,
) -> Result<()> {
    let fmt = resolve_output_format(format, json, false, null)?;
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let store = pado::default_project_store().context("failed to resolve project store")?;

    if let Some(pref_path) = prefer {
        let pref_canon = pref_path.canonicalize().unwrap_or(pref_path);
        let mut group_key_out = String::new();
        store
            .update(|registry| {
                let target = resolve_project_target(registry, project.as_deref(), &config)
                    .map_err(|e| libpado::PadoError::InvalidPath(e.to_string()))?;
                let group_key = registry
                    .get(&target)
                    .map(libpado::TrackedProject::logical_group_key)
                    .or_else(|| {
                        libpado::inspect_git_worktree(&target).map(|w| w.logical_group_key())
                    })
                    .unwrap_or_else(|| target.to_string_lossy().into_owned());
                registry.set_preferred_checkout(group_key.clone(), pref_canon.clone());
                group_key_out = group_key;
                Ok(())
            })
            .context("failed to set preferred checkout")?;
        println!(
            "Set preferred checkout for {} -> {}",
            group_key_out,
            pref_canon.display()
        );
        return Ok(());
    }

    let registry = store
        .load_readonly()
        .context("failed to load project list")?;
    let target = resolve_project_target(&registry, project.as_deref(), &config)?;

    let group_key = registry
        .get(&target)
        .map(libpado::TrackedProject::logical_group_key)
        .or_else(|| libpado::inspect_git_worktree(&target).map(|w| w.logical_group_key()))
        .unwrap_or_else(|| target.to_string_lossy().into_owned());
    let preferred_path = registry.preferred_checkouts().get(&group_key).cloned();

    let mut by_path: BTreeMap<PathBuf, CheckoutRecord> = BTreeMap::new();

    // 1. Live Git worktrees discovered from actual Git metadata on disk.
    for wt in libpado::discover_git_worktrees(&target) {
        let tracked = registry.contains(&wt.path);
        let preferred = preferred_path.as_deref() == Some(wt.path.as_path())
            || (preferred_path.is_none() && wt.role == CheckoutRole::Main);
        by_path.insert(
            wt.path.clone(),
            CheckoutRecord {
                schema_version: OUTPUT_SCHEMA_VERSION,
                path: wt.path.to_string_lossy().into_owned(),
                name: wt.name.clone(),
                role: wt.role.as_str().to_string(),
                worktree_name: (wt.role == CheckoutRole::LinkedWorktree).then_some(wt.name),
                tracked,
                preferred,
                exists: wt.exists,
            },
        );
    }

    // 2. Tracked checkouts in the same logical project group (including independent clones or missing checkouts).
    for tracked_proj in registry.checkouts_for_path(&target) {
        let role = tracked_proj
            .checkout_role
            .unwrap_or(CheckoutRole::Main)
            .as_str()
            .to_string();
        let preferred = preferred_path.as_deref() == Some(tracked_proj.path.as_path())
            || (preferred_path.is_none() && tracked_proj.checkout_role == Some(CheckoutRole::Main));
        by_path
            .entry(tracked_proj.path.clone())
            .and_modify(|rec| {
                rec.tracked = true;
                if preferred {
                    rec.preferred = true;
                }
            })
            .or_insert_with(|| CheckoutRecord {
                schema_version: OUTPUT_SCHEMA_VERSION,
                path: tracked_proj.path.to_string_lossy().into_owned(),
                name: tracked_proj.name.clone(),
                role,
                worktree_name: tracked_proj.worktree_name.clone(),
                tracked: true,
                preferred,
                exists: tracked_proj.path.exists(),
            });
    }

    let mut records: Vec<CheckoutRecord> = by_path.into_values().collect();
    records.sort_by(|a, b| {
        b.preferred
            .cmp(&a.preferred)
            .then_with(|| a.role.cmp(&b.role))
            .then_with(|| a.path.cmp(&b.path))
    });

    match fmt {
        OutputFormat::Json => write_json(&records),
        OutputFormat::Jsonl => write_jsonl(records),
        OutputFormat::Tsv => write_tsv_rows(records.into_iter().map(|r| {
            vec![
                r.name,
                r.role,
                r.path,
                r.tracked.to_string(),
                r.preferred.to_string(),
                r.exists.to_string(),
            ]
        })),
        OutputFormat::Path => write_paths(records.iter().map(|r| Path::new(&r.path)), null),
        OutputFormat::Text => {
            if records.is_empty() {
                eprintln!("No checkouts found for {}", target.display());
                return Ok(());
            }
            for rec in records {
                let pref = if rec.preferred { "* " } else { "  " };
                let missing = if rec.exists { "" } else { " [missing]" };
                println!(
                    "{}{}\t{}\t{}{}",
                    pref, rec.name, rec.role, rec.path, missing
                );
            }
            Ok(())
        }
    }
}

pub fn run_alias(
    name: Option<String>,
    target: Option<String>,
    remove: bool,
    format: Option<OutputFormat>,
    json: bool,
) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let store = pado::default_project_store().context("failed to resolve project store")?;

    if remove {
        let alias = name.context("alias name is required with --remove")?;
        let removed = store
            .update(|registry| Ok(registry.remove_alias(&alias)))
            .context("failed to remove alias")?;
        if removed.is_some() {
            println!("Removed alias '{}'", alias);
        } else {
            eprintln!("Alias '{}' not found", alias);
        }
        return Ok(());
    }

    if let (Some(alias), Some(target_str)) = (name.as_deref(), target.as_deref()) {
        let mut resolved = PathBuf::new();
        store
            .update(|registry| {
                let target_path = resolve_project_target(registry, Some(target_str), &config)
                    .map_err(|e| libpado::PadoError::InvalidPath(e.to_string()))?;
                registry.set_alias(alias.to_string(), target_path.clone());
                resolved = target_path;
                Ok(())
            })
            .context("failed to set alias")?;
        println!("Aliased '{}' -> {}", alias, resolved.display());
        return Ok(());
    }

    if name.is_some() && target.is_none() {
        bail!("usage: pado alias <name> <project> (or 'pado alias' to list all aliases)");
    }

    let fmt = resolve_output_format(format, json, false, false)?;
    let registry = store
        .load_readonly()
        .context("failed to load project list")?;
    let records: Vec<AliasRecord> = registry
        .aliases()
        .iter()
        .map(|(alias, path)| AliasRecord {
            schema_version: OUTPUT_SCHEMA_VERSION,
            alias: alias.clone(),
            path: path.to_string_lossy().into_owned(),
        })
        .collect();

    match fmt {
        OutputFormat::Json => write_json(&records),
        OutputFormat::Jsonl => write_jsonl(records),
        OutputFormat::Tsv => write_tsv_rows(records.into_iter().map(|r| vec![r.alias, r.path])),
        OutputFormat::Path => write_paths(records.iter().map(|r| Path::new(&r.path)), false),
        OutputFormat::Text => {
            if records.is_empty() {
                eprintln!("No project aliases configured. Use 'pado alias <name> <project>'.");
                return Ok(());
            }
            for rec in records {
                println!("{}\t{}", rec.alias, rec.path);
            }
            Ok(())
        }
    }
}
