use anyhow::{Context, Result};
use libpado::{RootEntries, detect_project_types_from_entries, find_project_root};
use std::env;

pub fn run_deps() -> Result<()> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = find_project_root(&cwd).context("no project root found")?;
    let entries = RootEntries::scan(&root).context("failed to read project root")?;
    let project_types = detect_project_types_from_entries(&root, &entries);

    println!("\nProject Dependencies\n");

    for project_type in &project_types {
        match project_type {
            libpado::ProjectType::Rust => {
                if entries.contains("Cargo.toml") {
                    let cargo_toml = root.join("Cargo.toml");
                    println!("Dependencies from Cargo.toml:\n");
                    let contents = std::fs::read_to_string(&cargo_toml)?;
                    let mut in_deps = false;
                    for line in contents.lines() {
                        if line.trim() == "[dependencies]" {
                            in_deps = true;
                            continue;
                        }
                        if line.trim().starts_with('[') && in_deps {
                            break;
                        }
                        if in_deps && !line.trim().is_empty() && !line.trim().starts_with('#') {
                            println!("  {}", line.trim());
                        }
                    }
                }
            }
            libpado::ProjectType::Node => {
                if entries.contains("package.json") {
                    println!("Run `npm list` or `yarn list` to view dependencies");
                }
            }
            libpado::ProjectType::Python => {
                if entries.contains("requirements.txt") {
                    let requirements = root.join("requirements.txt");
                    println!("Dependencies from requirements.txt:\n");
                    let contents = std::fs::read_to_string(&requirements)?;
                    for line in contents.lines() {
                        if !line.trim().is_empty() && !line.trim().starts_with('#') {
                            println!("  {}", line.trim());
                        }
                    }
                } else {
                    println!("Run `pip list` to see installed packages");
                }
            }
            _ => {}
        }
    }

    println!();
    Ok(())
}
