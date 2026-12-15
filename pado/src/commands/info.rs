use anyhow::{Context, Result};
use std::env;

pub fn run_type() -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = libpado::find_project_root_with_markers(&cwd, &config.markers.additional)
        .context("no project root found")?;
    let project_types = libpado::detect_project_types(&root);

    if project_types.is_empty() {
        println!("unknown");
    } else {
        println!(
            "{}",
            project_types
                .iter()
                .map(|t| t.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }

    Ok(())
}
