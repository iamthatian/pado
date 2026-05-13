use anyhow::Result;

use super::common::resolve_current_root;

pub fn run_type() -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let root = resolve_current_root(&config, false)?;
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
