use anyhow::{Context, Result};
use std::env;

fn current_root() -> Result<std::path::PathBuf> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;
    libpado::find_project_root_with_markers(&cwd, &config.markers.additional)
        .context("no project root found")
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
