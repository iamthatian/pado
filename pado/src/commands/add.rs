use anyhow::{Context, Result};
use std::env;
use std::path::PathBuf;
use std::process::exit;

pub fn run_add(path: Option<PathBuf>, quiet: bool, score: Option<f64>) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let excludes = config.effective_exclude_dirs();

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

    if pado::is_excluded(&root, &excludes) {
        if quiet {
            return Ok(());
        }
        anyhow::bail!("path is excluded: {}", root.display());
    }

    let mut list = pado::load_project_list().context("failed to load project list")?;
    let was_present = list.projects.contains_key(&pado::normalize_key(&root));

    let delta = score.unwrap_or(1.0);
    list.add_or_bump(root.clone(), delta, config.effective_max_age())
        .context("failed to add project")?;

    let starred_now = if !was_present && config.behavior.auto_star_on_add {
        list.set_star(&root, true);
        true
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

    let project_path = if let Some(p) = path {
        let key = pado::normalize_key(&p);
        if list.projects.contains_key(&key) {
            p
        } else {
            libpado::find_project_root_with_markers(&p, &config.markers.additional).unwrap_or(p)
        }
    } else {
        let cwd = env::current_dir().context("failed to get current directory")?;
        libpado::find_project_root_with_markers(&cwd, &config.markers.additional)
            .context("no project root found")?
    };

    if unstar {
        if list.set_star(&project_path, false) {
            pado::save_project_list(&list).context("failed to save project list")?;
            println!("Unstarred project: {}", project_path.display());
        } else {
            eprintln!("Project not found in list: {}", project_path.display());
            exit(1);
        }
    } else {
        let _ = list.add_project(project_path.clone());

        if list.set_star(&project_path, true) {
            pado::save_project_list(&list).context("failed to save project list")?;
            println!("★ Starred project: {}", project_path.display());
        } else {
            eprintln!("Failed to star project: {}", project_path.display());
            exit(1);
        }
    }
    Ok(())
}
