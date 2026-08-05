use anyhow::{Context, Result};
use libpado::{RootEntries, find_project_root};
use padofetch::dependencies::inspect_dependencies_with_entries;
use std::env;

pub fn run_deps() -> Result<()> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = find_project_root(&cwd).context("no project root found")?;
    let entries = RootEntries::scan(&root).context("failed to read project root")?;
    let report = inspect_dependencies_with_entries(&root, &entries)?;

    println!("\nProject Dependencies\n");

    for section in &report.sections {
        if let Some(ref hint) = section.hint {
            println!("{hint}");
        } else {
            println!("Dependencies from {}:\n", section.source.label());
            for entry in &section.entries {
                println!("  {entry}");
            }
        }
    }

    println!();
    Ok(())
}
