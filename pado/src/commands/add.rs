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

    let mut list = pado::load_project_list().context("failed to load project list")?;
    let key = canon.to_string_lossy().into_owned();
    let was_present = list.projects.contains_key(&key);

    let delta = score.unwrap_or(1.0);
    list.add_or_bump_canonical(canon, delta, config.effective_max_age());

    let starred_now = if !was_present && config.behavior.auto_star_on_add {
        list.set_star_key(&key, true)
    } else {
        false
    };

    pado::save_project_list(&list).context("failed to save project list")?;

    if !quiet {
        let star_msg = if starred_now { " ★" } else { "" };
        println!("Added project:{} {}", star_msg, root.display());
    }
    Ok(())
}

pub fn run_star(path: Option<PathBuf>, unstar: bool) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let mut list = pado::load_project_list().context("failed to load project list")?;

    let (project_path, canon_opt) = if let Some(p) = path {
        let canon = p.canonicalize().ok();
        let key = canon
            .as_deref()
            .unwrap_or(&p)
            .to_string_lossy()
            .into_owned();
        if list.projects.contains_key(&key) {
            (p, canon)
        } else {
            let resolved = libpado::find_project_root_with_markers(&p, &config.markers.additional)
                .unwrap_or(p.clone());
            let resolved_canon = if resolved == p {
                canon
            } else {
                resolved.canonicalize().ok()
            };
            (resolved, resolved_canon)
        }
    } else {
        let resolved = resolve_current_root(&config, false)?;
        let resolved_canon = resolved.canonicalize().ok();
        (resolved, resolved_canon)
    };

    let key = canon_opt
        .as_deref()
        .unwrap_or(&project_path)
        .to_string_lossy()
        .into_owned();

    if unstar {
        if list.set_star_key(&key, false) {
            pado::save_project_list(&list).context("failed to save project list")?;
            println!("Unstarred project: {}", project_path.display());
        } else {
            eprintln!("Project not found in list: {}", project_path.display());
            return Err(SilentExit(1).into());
        }
    } else {
        if let Some(canon) = canon_opt {
            list.add_project_canonical(canon);
        }

        if list.set_star_key(&key, true) {
            pado::save_project_list(&list).context("failed to save project list")?;
            println!("★ Starred project: {}", project_path.display());
        } else {
            eprintln!("Failed to star project: {}", project_path.display());
            return Err(SilentExit(1).into());
        }
    }
    Ok(())
}
