use anyhow::{Context, Result};
use std::env;
use std::io::Write;
use std::process::{Command, Stdio, exit};

fn current_root() -> Result<std::path::PathBuf> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;
    libpado::find_project_root_with_markers(&cwd, &config.markers.additional)
        .context("no project root found")
}

pub fn run_tree() -> Result<()> {
    let root = current_root()?;

    let status = Command::new("tree")
        .current_dir(root)
        .status()
        .context("failed to execute tree command - is it installed?")?;

    if !status.success() {
        exit(status.code().unwrap_or(1));
    }
    Ok(())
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
    } else {
        let mut fzf = Command::new("fzf")
            .stdin(Stdio::piped())
            .spawn()
            .context("failed to spawn fzf - is it installed?")?;

        if let Some(stdin) = fzf.stdin.as_mut() {
            for file in files {
                writeln!(stdin, "{}", file.display())?;
            }
        }

        let status = fzf.wait()?;
        if !status.success() {
            exit(status.code().unwrap_or(1));
        }
    }
    Ok(())
}

pub fn run_search(query: String) -> Result<()> {
    let root = current_root()?;

    let status = Command::new("rg")
        .arg(&query)
        .current_dir(root)
        .status()
        .context("failed to execute rg - is ripgrep installed?")?;

    if !status.success() {
        exit(status.code().unwrap_or(1));
    }
    Ok(())
}
