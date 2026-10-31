use anyhow::{Context, Result};
use std::io::{self, Write};
use std::path::PathBuf;

use super::common::{FzfOptions, FzfOutcome, SilentExit, run_fzf_capture};

fn confirm_destructive(prompt: &str, yes: bool, require_confirmation: bool) -> Result<bool> {
    if !require_confirmation || yes {
        return Ok(true);
    }
    eprint!("{prompt} [y/N] ");
    io::stderr().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let answer = input.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

pub fn run_remove(path: Option<PathBuf>, all: bool, yes: bool) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let store = pado::default_project_store().context("failed to resolve project store")?;

    if let Some(p) = path {
        let canon = p.canonicalize().ok();
        let removed = libpado::ProjectStore::update(&store, |registry| {
            let removed = canon
                .as_deref()
                .and_then(|c| registry.remove(c))
                .or_else(|| registry.remove(&p))
                .is_some();
            Ok(removed)
        })
        .context("failed to update project list")?;

        if removed {
            println!("Removed project: {}", p.display());
        } else {
            eprintln!("Project not found: {}", p.display());
            return Err(SilentExit(1).into());
        }
    } else {
        let registry =
            libpado::ProjectStore::load(&store).context("failed to load project list")?;
        let projects = registry.sorted(libpado::SortOrder::Frecency, chrono::Utc::now());

        if projects.is_empty() {
            eprintln!("No projects tracked yet.");
            return Err(SilentExit(1).into());
        }

        let lines: Vec<String> = projects
            .into_iter()
            .map(|project| {
                format!(
                    "{}\t{}\t{}",
                    project.name,
                    project.project_type,
                    project.path.display()
                )
            })
            .collect();

        let opts = FzfOptions {
            multi: all,
            ..Default::default()
        };

        if let FzfOutcome::Selected(selections) = run_fzf_capture(&opts, &lines)? {
            let selected_paths: Vec<PathBuf> = selections
                .into_iter()
                .filter_map(|line| {
                    line.split('\t')
                        .nth(2)
                        .map(|path_str| PathBuf::from(path_str.trim()))
                })
                .collect();

            if !selected_paths.is_empty() {
                if (all || selected_paths.len() > 1)
                    && !confirm_destructive(
                        &format!("Remove {} selected project(s)?", selected_paths.len()),
                        yes,
                        config.behavior.require_confirmation_on_clear,
                    )?
                {
                    println!("Aborted.");
                    return Ok(());
                }

                let removed_paths = libpado::ProjectStore::update(&store, |registry| {
                    let mut removed = Vec::new();
                    for path in &selected_paths {
                        let canon = path.canonicalize().ok();
                        let did_remove = canon
                            .as_deref()
                            .and_then(|c| registry.remove(c))
                            .or_else(|| registry.remove(path))
                            .is_some();
                        if did_remove {
                            removed.push(path.clone());
                        }
                    }
                    Ok(removed)
                })
                .context("failed to update project list")?;

                for path in &removed_paths {
                    println!("Removed: {}", path.display());
                }
                if !removed_paths.is_empty() {
                    println!("\nRemoved {} project(s)", removed_paths.len());
                }
            }
        }
    }
    Ok(())
}

pub fn run_clear(yes: bool) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let store = pado::default_project_store().context("failed to resolve project store")?;
    let initial = libpado::ProjectStore::load(&store).context("failed to load project list")?;

    let count = initial.len();
    if count == 0 {
        println!("Cleared 0 projects");
        return Ok(());
    }

    if !confirm_destructive(
        &format!("Clear {} tracked project(s)?", count),
        yes,
        config.behavior.require_confirmation_on_clear,
    )? {
        println!("Aborted.");
        return Ok(());
    }

    let cleared = libpado::ProjectStore::update(&store, |registry| {
        let n = registry.len();
        registry.clear();
        Ok(n)
    })
    .context("failed to update project list")?;

    println!("Cleared {} projects", cleared);
    Ok(())
}

pub fn run_cleanup() -> Result<()> {
    let store = pado::default_project_store().context("failed to resolve project store")?;

    let removed = libpado::ProjectStore::update(&store, |registry| {
        let before = registry.len();
        registry.retain(|_, project| project.path.exists());
        Ok(before - registry.len())
    })
    .context("failed to update project list")?;

    println!("Removed {} missing projects", removed);
    Ok(())
}

pub fn run_discover(path: PathBuf, depth: usize) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let excludes = config.exclude_matcher();

    println!(
        "Discovering projects in {} (depth: {})...",
        path.display(),
        depth
    );

    let projects =
        libpado::discover_projects_with_markers(&path, depth, &config.markers.additional)
            .context("failed to discover projects")?;

    let mut candidates = Vec::new();
    for project in projects {
        if excludes.matches_lexical(&project) {
            continue;
        }
        let canon = project.canonicalize().map_err(libpado::PadoError::Io)?;
        if canon != project && excludes.matches_lexical(&canon) {
            continue;
        }
        let meta = libpado::ProjectMetadata::inspect(canon);
        candidates.push((project, meta));
    }

    let store = pado::default_project_store().context("failed to resolve project store")?;
    let now = chrono::Utc::now();
    let added = libpado::ProjectStore::update(&store, |registry| {
        let mut added = Vec::new();
        for (display_path, meta) in candidates {
            if !registry.contains(&meta.path) {
                registry.upsert(meta, now);
                added.push(display_path);
            }
        }
        Ok(added)
    })
    .context("failed to update project list")?;

    for project in &added {
        println!("  Found: {}", project.display());
    }

    println!("\nDiscovered {} new projects", added.len());
    Ok(())
}
