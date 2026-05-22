use anyhow::{Context, Result};
use libpado::{RootEntries, detect_project_types_from_entries, find_project_root};
use std::env;

pub fn run_health() -> Result<()> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = find_project_root(&cwd).context("no project root found")?;
    let entries = RootEntries::scan(&root).context("failed to read project root")?;
    let project_types = detect_project_types_from_entries(&root, &entries);

    println!("\n🩺 Project Health Check\n");
    println!(
        "Project: {}",
        root.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
    );
    println!(
        "Type(s): {}\n",
        project_types
            .iter()
            .map(|t| t.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );

    let mut issues: Vec<String> = Vec::new();
    let mut ok_checks: Vec<String> = Vec::new();

    match libpado::vcs::detect_from_entries(&entries) {
        Some(vcs_kind) => {
            ok_checks.push(format!("✓ {} repository", vcs_kind.display_name()));
        }
        None if libpado::vcs::has_any_vcs_marker(&entries) => {
            ok_checks.push("✓ Version control repository".to_string());
        }
        None => {
            issues.push("✗ No version control repository detected".to_string());
        }
    }

    if entries.contains(".gitignore")
        || entries.contains(".hgignore")
        || entries.contains(".ignore")
    {
        ok_checks.push("✓ Ignore file present".to_string());
    } else {
        issues.push("⚠ No ignore file (.gitignore / .hgignore / .ignore)".to_string());
    }

    for project_type in &project_types {
        match project_type {
            libpado::ProjectType::Rust => {
                if entries.contains("Cargo.lock") {
                    ok_checks.push("✓ Cargo.lock present".to_string());
                }
                if entries.contains("target") {
                    ok_checks.push("✓ target directory exists".to_string());
                }
            }
            libpado::ProjectType::Node => {
                if entries.contains("node_modules") {
                    ok_checks.push("✓ node_modules present".to_string());
                } else {
                    issues.push("⚠ node_modules missing (run npm install?)".to_string());
                }
                if entries.contains("package-lock.json") || entries.contains("yarn.lock") {
                    ok_checks.push("✓ Lock file present".to_string());
                }
            }
            libpado::ProjectType::Python => {
                if entries.contains(".venv") || entries.contains("venv") {
                    ok_checks.push("✓ Virtual environment found".to_string());
                } else {
                    issues.push("⚠ No virtual environment detected".to_string());
                }
            }
            _ => {}
        }
    }

    if entries.contains("README.md") || entries.contains("README") {
        ok_checks.push("✓ README present".to_string());
    } else {
        issues.push("⚠ No README file".to_string());
    }

    if entries.contains("LICENSE") || entries.contains("LICENSE.md") {
        ok_checks.push("✓ LICENSE present".to_string());
    } else {
        issues.push("⚠ No LICENSE file".to_string());
    }

    if !ok_checks.is_empty() {
        println!("Healthy:");
        for check in ok_checks {
            println!("  {}", check);
        }
        println!();
    }

    if !issues.is_empty() {
        println!("Issues:");
        for issue in &issues {
            println!("  {}", issue);
        }
        println!();
    }

    if issues.is_empty() {
        println!("✓ Project looks healthy!\n");
    }

    Ok(())
}
