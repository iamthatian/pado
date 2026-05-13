use anyhow::{Context, Result};
use std::process::Command;

use super::common::{check_status, resolve_current_root, run_fzf_passthrough};

fn current_root() -> Result<std::path::PathBuf> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    resolve_current_root(&config, false)
}

pub fn run_tree() -> Result<()> {
    let root = current_root()?;

    let status = Command::new("tree")
        .current_dir(root)
        .status()
        .context("failed to execute tree command - is it installed?")?;

    check_status(status)
}

pub fn run_files(pattern: Option<String>) -> Result<()> {
    let root = current_root()?;

    let files = libpado::list_project_files(&root, pattern.as_deref())
        .context("failed to list project files")?;

    for file in files {
        println!("{}", file.display());
    }
    Ok(())
}

pub fn run_find(pattern: String, print: bool) -> Result<()> {
    let root = current_root()?;

    let files =
        libpado::list_project_files(&root, Some(&pattern)).context("failed to find files")?;

    if print {
        for file in files {
            println!("{}", file.display());
        }
        Ok(())
    } else {
        let lines: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
        run_fzf_passthrough(&lines)
    }
}

pub fn run_search(query: String) -> Result<()> {
    let root = current_root()?;

    let status = Command::new("rg")
        .arg(&query)
        .current_dir(root)
        .status()
        .context("failed to execute rg - is ripgrep installed?")?;

    check_status(status)
}
