use anyhow::{Context, Result};
use std::io::{self, Write};
use std::path::PathBuf;

use super::common::{FzfOptions, FzfOutcome, SilentExit, run_fzf_capture};

pub fn run_remove(path: Option<PathBuf>, all: bool) -> Result<()> {
    let mut list = pado::load_project_list().context("failed to load project list")?;

    if let Some(p) = path {
        if list.remove_project(&p) {
            pado::save_project_list(&list).context("failed to save project list")?;
            println!("Removed project: {}", p.display());
        } else {
            eprintln!("Project not found: {}", p.display());
            return Err(SilentExit(1).into());
        }
    } else {
        let projects = list.get_projects();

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
            let mut removed = 0;

            for line in selections {
                if let Some(path_str) = line.split('\t').nth(2) {
                    let path = PathBuf::from(path_str.trim());
                    if list.remove_project(&path) {
                        println!("Removed: {}", path.display());
                        removed += 1;
                    }
                }
            }

            if removed > 0 {
                pado::save_project_list(&list).context("failed to save project list")?;
                println!("\nRemoved {} project(s)", removed);
            }
        }
    }
    Ok(())
}

pub fn run_clear(yes: bool) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let mut list = pado::load_project_list().context("failed to load project list")?;

    let count = list.projects.len();
    if count == 0 {
        println!("Cleared 0 projects");
        return Ok(());
    }

    if config.behavior.require_confirmation_on_clear && !yes {
        eprint!("Clear {} tracked project(s)? [y/N] ", count);
        io::stderr().flush()?;
        let mut input = String::new();
        io::stdin().read_line(&mut input)?;
        let answer = input.trim().to_lowercase();
        if answer != "y" && answer != "yes" {
            println!("Aborted.");
            return Ok(());
        }
    }

    list.clear();

    pado::save_project_list(&list).context("failed to save project list")?;

    println!("Cleared {} projects", count);
    Ok(())
}

pub fn run_cleanup() -> Result<()> {
    let mut list = pado::load_project_list().context("failed to load project list")?;

    let before = list.projects.len();
    list.cleanup();
    let after = list.projects.len();

    pado::save_project_list(&list).context("failed to save project list")?;

    println!("Removed {} missing projects", before - after);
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

    let mut list = pado::load_project_list().context("failed to load project list")?;

    let mut added = 0;
    for project in projects {
        if excludes.matches_lexical(&project) {
            continue;
        }
        let canon = project.canonicalize().map_err(libpado::PadoError::Io)?;
        if canon != project && excludes.matches_lexical(&canon) {
            continue;
        }
        if !list.projects.contains_key(canon.to_string_lossy().as_ref()) {
            list.add_project_canonical(canon);
            println!("  Found: {}", project.display());
            added += 1;
        }
    }

    pado::save_project_list(&list).context("failed to save project list")?;

    println!("\nDiscovered {} new projects", added);
    Ok(())
}
