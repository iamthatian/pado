use anyhow::{Context, Result};
use std::env;
use std::process::{Command, exit};

fn shell_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '='))
    {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

fn run_project_action(action: &str, args: Vec<String>) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = libpado::find_project_root_with_markers(&cwd, &config.markers.additional)
        .context("no project root found")?;

    let custom_cmd = pado::ProjectConfig::load(&root)
        .context("failed to load .pado.toml")?
        .and_then(|c| c.get_command(action).map(|s| s.to_string()));

    let base_cmd = if let Some(cmd) = custom_cmd {
        cmd
    } else {
        let build_system = libpado::BuildSystem::detect(&root);
        let detected = match action {
            "build" => build_system.build_command(),
            "test" => build_system.test_command(),
            "run" => build_system.run_command(),
            _ => None,
        };
        detected
            .map(|s| s.to_string())
            .with_context(|| format!("no {} command detected for {}", action, root.display()))?
    };

    let full_cmd = if args.is_empty() {
        base_cmd
    } else {
        let extra = args
            .iter()
            .map(|a| shell_quote(a))
            .collect::<Vec<_>>()
            .join(" ");
        format!("{} {}", base_cmd, extra)
    };

    println!("Running: {}", full_cmd);
    let status = Command::new("sh")
        .arg("-c")
        .arg(&full_cmd)
        .current_dir(&root)
        .status()
        .context("failed to execute command")?;

    if !status.success() {
        exit(status.code().unwrap_or(1));
    }
    Ok(())
}

pub fn run_build(args: Vec<String>) -> Result<()> {
    run_project_action("build", args)
}

pub fn run_test(args: Vec<String>) -> Result<()> {
    run_project_action("test", args)
}

pub fn run_run(args: Vec<String>) -> Result<()> {
    run_project_action("run", args)
}

pub fn run_exec(command: String) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;

    let root = libpado::find_project_root_with_markers(&cwd, &config.markers.additional)
        .context("no project root found")?;

    let project_cfg = pado::ProjectConfig::load(&root)
        .context("failed to load .pado.toml")?
        .context(".pado.toml not found in project root")?;

    if let Some(cmd) = project_cfg.get_command(&command) {
        println!("Running: {}", cmd);
        let status = Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .current_dir(&root)
            .status()
            .context("failed to execute command")?;
        if !status.success() {
            exit(status.code().unwrap_or(1));
        }
        Ok(())
    } else {
        eprintln!("Command '{}' not found in .pado.toml", command);
        exit(1);
    }
}

pub fn run_exec_all(command: Vec<String>, tag: Option<String>) -> Result<()> {
    if command.is_empty() {
        eprintln!("No command specified");
        exit(1);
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
