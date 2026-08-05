use anyhow::{Context, Result};
use libpado::{CommandAction, CommandSpec, Invocation};
use std::ffi::OsString;
use std::process::Command;

use super::common::{SilentExit, check_status, resolve_current_root};

fn execute_spec(spec: &CommandSpec) -> Result<()> {
    println!("Running: {}", spec.invocation.display_command());
    let status = match &spec.invocation {
        Invocation::Direct { program, args } => Command::new(program)
            .args(args)
            .current_dir(&spec.cwd)
            .status()
            .context("failed to execute command")?,
        Invocation::Shell { script } => Command::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(&spec.cwd)
            .status()
            .context("failed to execute command")?,
    };
    check_status(status)
}

fn run_project_action(action: CommandAction, args: Vec<String>) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let root = resolve_current_root(&config, false)?;
    let extra: Vec<OsString> = args.into_iter().map(OsString::from).collect();
    let label = action.as_str().to_string();

    let spec = libpado::resolve_command(&root, action, &extra)
        .context("failed to load .pado.toml")?
        .with_context(|| format!("no {} command detected for {}", label, root.display()))?;

    execute_spec(&spec)
}

pub fn run_build(args: Vec<String>) -> Result<()> {
    run_project_action(CommandAction::Build, args)
}

pub fn run_test(args: Vec<String>) -> Result<()> {
    run_project_action(CommandAction::Test, args)
}

pub fn run_run(args: Vec<String>) -> Result<()> {
    run_project_action(CommandAction::Run, args)
}

pub fn run_exec(command: String) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let root = resolve_current_root(&config, false)?;

    let config_path = root.join(".pado.toml");
    let project_cfg = pado::ProjectConfig::load(&root)
        .context("failed to load .pado.toml")?
        .context(".pado.toml not found in project root")?;

    if let Some(spec) = libpado::resolve_command_with_config(
        &root,
        CommandAction::Custom(command.clone()),
        Some((&project_cfg, config_path.as_path())),
        &[],
    ) {
        execute_spec(&spec)
    } else {
        eprintln!("Command '{}' not found in .pado.toml", command);
        Err(SilentExit(1).into())
    }
}

pub fn run_exec_all(command: Vec<String>, tag: Option<String>) -> Result<()> {
    if command.is_empty() {
        eprintln!("No command specified");
        return Err(SilentExit(1).into());
    }

    let list = pado::load_project_list().context("failed to load project list")?;

    let projects: Vec<_> = list
        .get_projects()
        .into_iter()
        .filter(|project| match tag {
            Some(ref filter_tag) => project.project_type.eq_ignore_ascii_case(filter_tag),
            None => true,
        })
        .collect();
    let cmd = command.join(" ");

    println!("Executing '{}' in {} project(s)...\n", cmd, projects.len());

    for project in projects {
        println!("==> {} ({})", project.name, project.path.display());

        if !project.path.exists() {
            println!("    ! Skipped (directory does not exist)\n");
            continue;
        }

        let status = Command::new("sh")
            .arg("-c")
            .arg(&cmd)
            .current_dir(&project.path)
            .status();

        match status {
            Ok(s) if s.success() => println!("    ✓ Success\n"),
            Ok(s) => println!("    ✗ Failed with code {:?}\n", s.code()),
            Err(e) => println!("    ✗ Error: {}\n", e),
        }
    }
    Ok(())
}
