use anyhow::{Context, Result};
use std::env;
use std::path::PathBuf;

use super::common::{SilentExit, resolve_current_root};

pub fn run_add(path: Option<PathBuf>, quiet: bool, score: Option<f64>) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let excludes = config.exclude_matcher();

    let target = match path {
        Some(p) => p,
        None => env::current_dir().context("failed to get current directory")?,
    };

    if !target.exists() {
        if quiet {
            return Ok(());
        }
        anyhow::bail!("path does not exist: {}", target.display());
    }

    let root = match libpado::find_project_root_with_markers(&target, &config.markers.additional) {
        Ok(r) => r,
        Err(_) if quiet => return Ok(()),
        Err(e) => return Err(e).context("no project root found"),
    };

    if excludes.matches_lexical(&root) {
        if quiet {
            return Ok(());
        }
        anyhow::bail!("path is excluded: {}", root.display());
    }

    let canon = root.canonicalize().context("failed to add project")?;
    if canon != root && excludes.matches_lexical(&canon) {
        if quiet {
            return Ok(());
        }
        anyhow::bail!("path is excluded: {}", root.display());
    }

    let store = pado::default_project_store().context("failed to resolve project store")?;
    let meta = libpado::ProjectMetadata::inspect(canon.clone());
    let delta = score.unwrap_or(1.0);
    let max_age = config.effective_max_age();
    let auto_star = config.behavior.auto_star_on_add;
    let now = chrono::Utc::now();

    let starred_now = libpado::ProjectStore::update(&store, |registry| {
        let was_present = registry.contains(&canon);
        registry.record_access(meta, delta, max_age, now);
        let starred_now = if !was_present && auto_star {
            registry.set_starred(&canon, true)
        } else {
            false
        };
        Ok(starred_now)
    })
    .context("failed to update project list")?;

    if !quiet {
        let star_msg = if starred_now { " ★" } else { "" };
        println!("Added project:{} {}", star_msg, root.display());
    }
    Ok(())
}

pub fn run_star(path: Option<PathBuf>, unstar: bool) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let store = pado::default_project_store().context("failed to resolve project store")?;
    let current_root = if path.is_none() {
        Some(resolve_current_root(&config, false)?)
    } else {
        None
    };

    let (project_path, outcome) = libpado::ProjectStore::update(&store, |registry| {
        let (project_path, canon_opt) = if let Some(p) = path {
            let canon = p.canonicalize().ok();
            let lookup = canon.as_deref().unwrap_or(&p);
            if registry.contains(lookup) {
                (p, canon)
            } else {
                let resolved =
                    libpado::find_project_root_with_markers(&p, &config.markers.additional)
                        .unwrap_or(p.clone());
                let resolved_canon = if resolved == p {
                    canon
                } else {
                    resolved.canonicalize().ok()
                };
                (resolved, resolved_canon)
            }
        } else {
            let resolved = current_root.expect("resolved above when path is None");
            let resolved_canon = resolved.canonicalize().ok();
            (resolved, resolved_canon)
        };

        let target = canon_opt.as_deref().unwrap_or(&project_path);

        if unstar {
            let ok = registry.set_starred(target, false);
            Ok((project_path, ok))
        } else {
            if let Some(canon) = canon_opt.clone() {
                let meta = libpado::ProjectMetadata::inspect(canon);
                registry.upsert(meta, chrono::Utc::now());
            }
            let ok = registry.set_starred(target, true);
            Ok((project_path, ok))
        }
    })
    .context("failed to update project list")?;

    if unstar {
        if outcome {
            println!("Unstarred project: {}", project_path.display());
        } else {
            eprintln!("Project not found in list: {}", project_path.display());
            return Err(SilentExit(1).into());
        }
    } else if outcome {
        println!("★ Starred project: {}", project_path.display());
    } else {
        eprintln!("Failed to star project: {}", project_path.display());
        return Err(SilentExit(1).into());
    }
    Ok(())
}
