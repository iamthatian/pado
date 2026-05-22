use anyhow::{Context, Result};
use libpado::{BuildSystem, find_project_root};
use std::env;
use std::process::Command;

use super::SilentExit;

pub fn run_outdated() -> Result<()> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = find_project_root(&cwd).context("no project root found")?;

    let build_system = BuildSystem::detect(&root);

    println!("\nChecking for outdated dependencies...\n");

    if let Some((cmd, args)) = build_system.outdated_command() {
        let status = Command::new(cmd)
            .args(args)
            .current_dir(&root)
            .status()
            .context(format!("failed to execute {} - is it installed?", cmd))?;

        if !status.success() {
            return Err(SilentExit(status.code().unwrap_or(1)).into());
        }
        Ok(())
    } else {
        println!("Outdated check not implemented for this build system");
        Ok(())
    }
}
