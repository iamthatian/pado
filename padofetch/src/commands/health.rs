use anyhow::{Context, Result};
use libpado::{RootEntries, find_project_root};
use padofetch::health::{HealthStatus, check_health_with_entries};
use std::env;

pub fn run_health() -> Result<()> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = find_project_root(&cwd).context("no project root found")?;
    let entries = RootEntries::scan(&root).context("failed to read project root")?;
    let report = check_health_with_entries(&root, &entries);

    println!("\n🩺 Project Health Check\n");
    println!("Project: {}", report.name);
    println!("Type(s): {}\n", report.project_types.join(", "));

    let ok_checks: Vec<_> = report.ok_checks().collect();
    let issues: Vec<_> = report.issues().collect();

    if !ok_checks.is_empty() {
        println!("Healthy:");
        for check in ok_checks {
            println!("  ✓ {}", check.message);
        }
        println!();
    }

    if !issues.is_empty() {
        println!("Issues:");
        for issue in &issues {
            let icon = match issue.status {
                HealthStatus::Error => "✗",
                HealthStatus::Warning | HealthStatus::Ok => "⚠",
            };
            println!("  {} {}", icon, issue.message);
        }
        println!();
    }

    if report.is_healthy() {
        println!("✓ Project looks healthy!\n");
    }

    Ok(())
}
