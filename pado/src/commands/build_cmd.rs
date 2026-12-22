use anyhow::{Context, Result, bail};
use clap::Subcommand;
use libpado::{CommandAction, CommandSpec, Invocation};
use serde::Serialize;
use std::ffi::OsString;
use std::process::Command;

use super::common::{SilentExit, check_status, deduplicate_nested_roots, resolve_current_root};
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_tsv_rows,
};

#[derive(Subcommand)]
pub enum ActionCommands {
    /// Resolve a specific project action without executing it
    Resolve {
        /// Action name (e.g. build, test, run, verify)
        name: String,
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
        #[arg(long)]
        json: bool,
        /// Extra arguments to forward to the resolved command
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Debug, Serialize)]
struct ActionRecord {
    schema_version: u32,
    name: String,
    command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    program: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    cwd: String,
    source: String,
    mode: String,
}

impl ActionRecord {
    fn from_spec(spec: &CommandSpec) -> Self {
        let (program, args) = match &spec.invocation {
            Invocation::Direct { program, args } => (
                Some(program.to_string_lossy().into_owned()),
                args.iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect(),
            ),
            Invocation::Shell { .. } => (None, Vec::new()),
        };
        Self {
            schema_version: OUTPUT_SCHEMA_VERSION,
            name: spec.action.as_str().to_string(),
            command: spec.invocation.display_command(),
            program,
            args,
            cwd: spec.cwd.to_string_lossy().into_owned(),
            source: spec.origin.source_label(),
            mode: spec.invocation.mode_label().to_string(),
        }
    }
}

pub fn run_actions(workspace: bool, format: Option<OutputFormat>, json: bool) -> Result<()> {
    let fmt = resolve_output_format(format, json, false, false)?;
    if matches!(fmt, OutputFormat::Path) {
        bail!("--format path is not supported for 'pado actions'");
    }
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let root = resolve_current_root(&config, workspace)?;
    let config_path = root.join(".pado.toml");
    let project_cfg = pado::ProjectConfig::load(&root).context("failed to load .pado.toml")?;

    let registry = config.detector_registry();
    let specs = libpado::list_commands_with_registry(
        &root,
        project_cfg.as_ref().map(|c| (c, config_path.as_path())),
        &registry,
    );
    let records: Vec<ActionRecord> = specs.iter().map(ActionRecord::from_spec).collect();

    match fmt {
        OutputFormat::Json => write_json(&records),
        OutputFormat::Jsonl => write_jsonl(records),
        OutputFormat::Tsv => write_tsv_rows(
            records
                .into_iter()
                .map(|r| vec![r.name, r.command, r.cwd, r.source, r.mode]),
        ),
        OutputFormat::Text => {
            if records.is_empty() {
                eprintln!("No commands detected for {}", root.display());
                return Ok(());
            }
            for r in records {
                println!("{}\t{}\t[{} · {}]", r.name, r.command, r.source, r.mode);
            }
            Ok(())
        }
        OutputFormat::Path => unreachable!(),
    }
}

pub fn run_action(command: ActionCommands, workspace: bool) -> Result<()> {
    match command {
        ActionCommands::Resolve {
            name,
            format,
            json,
            args,
        } => {
            let fmt = resolve_output_format(format, json, false, false)?;
            if matches!(fmt, OutputFormat::Path) {
                bail!("--format path is not supported for 'pado action resolve'");
            }
            let config = pado::GlobalConfig::load().unwrap_or_default();
            let root = resolve_current_root(&config, workspace)?;
            let config_path = root.join(".pado.toml");
            let project_cfg =
                pado::ProjectConfig::load(&root).context("failed to load .pado.toml")?;

            let action = match name.as_str() {
                "build" => CommandAction::Build,
                "test" => CommandAction::Test,
                "run" => CommandAction::Run,
                "outdated" => CommandAction::Outdated,
                _ => CommandAction::Custom(name.clone()),
            };
            let extra: Vec<OsString> = args.into_iter().map(OsString::from).collect();
            let spec = libpado::resolve_command_full(
                &root,
                action,
                project_cfg.as_ref().map(|c| (c, config_path.as_path())),
                &config.project_types,
                &extra,
            )
            .with_context(|| format!("no '{}' command detected for {}", name, root.display()))?;

            let record = ActionRecord::from_spec(&spec);
            match fmt {
                OutputFormat::Json => write_json(&record),
                OutputFormat::Jsonl => write_jsonl([record]),
                OutputFormat::Tsv => write_tsv_rows([vec![
                    record.name,
                    record.command,
                    record.cwd,
                    record.source,
                    record.mode,
                ]]),
                OutputFormat::Text => {
                    println!("{}", record.command);
                    Ok(())
                }
                OutputFormat::Path => unreachable!(),
            }
        }
    }
}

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
    let config_path = root.join(".pado.toml");
    let project_cfg = pado::ProjectConfig::load(&root).context("failed to load .pado.toml")?;

    let spec = libpado::resolve_command_full(
        &root,
        action,
        project_cfg.as_ref().map(|c| (c, config_path.as_path())),
        &config.project_types,
        &extra,
    )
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

pub struct ExecAllCliArgs {
    pub command: Vec<String>,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub checkouts: bool,
    pub dry_run: bool,
    pub shell: bool,
}

pub fn run_exec_all(args: ExecAllCliArgs) -> Result<()> {
    if args.command.is_empty() {
        eprintln!("No command specified");
        return Err(SilentExit(1).into());
    }

    let store = pado::default_project_store().context("failed to resolve project store")?;
    let registry = store
        .load_readonly()
        .context("failed to load project list")?;

    let filter = libpado::ProjectFilter {
        exclude: None,
        project_type: args.project_type,
        tags: args.tags,
        starred_only: args.starred,
    };
    let now = chrono::Utc::now();

    let raw_targets: Vec<(String, std::path::PathBuf)> = if args.checkouts {
        registry
            .filter(&filter, libpado::SortOrder::Name, now)
            .into_iter()
            .map(|p| (p.name.clone(), p.path.clone()))
            .collect()
    } else {
        registry
            .logical_projects(&filter, libpado::SortOrder::Name, now)
            .into_iter()
            .map(|v| (v.name, v.preferred.path.clone()))
            .collect()
    };

    let targets = deduplicate_nested_roots(raw_targets, |(_, p)| p.as_path());

    let display_cmd = if args.shell {
        args.command.join(" ")
    } else {
        Invocation::direct(&args.command[0], &args.command[1..]).display_command()
    };

    if targets.is_empty() {
        eprintln!("No matching projects found.");
        return Ok(());
    }

    if args.dry_run {
        println!(
            "[dry-run] Would execute '{}' in {} project(s):",
            display_cmd,
            targets.len()
        );
        for (name, path) in &targets {
            let missing = if path.exists() { "" } else { " [missing]" };
            println!(
                "  {} ({}){} -> {}",
                name,
                path.display(),
                missing,
                display_cmd
            );
        }
        return Ok(());
    }

    println!(
        "Executing '{}' in {} project(s)...\n",
        display_cmd,
        targets.len()
    );

    let mut failed_projects: Vec<(String, String)> = Vec::new();
    let mut skipped = 0usize;

    for (name, path) in &targets {
        println!("==> {} ({})", name, path.display());

        if !path.exists() {
            println!("    ! Skipped (directory does not exist)\n");
            skipped += 1;
            continue;
        }

        let status = if args.shell {
            Command::new("sh")
                .arg("-c")
                .arg(args.command.join(" "))
                .current_dir(path)
                .status()
        } else {
            Command::new(&args.command[0])
                .args(&args.command[1..])
                .current_dir(path)
                .status()
        };

        match status {
            Ok(s) if s.success() => println!("    ✓ Success\n"),
            Ok(s) => {
                let code_desc = s
                    .code()
                    .map(|c| format!("exit code {c}"))
                    .unwrap_or_else(|| "terminated by signal".to_string());
                eprintln!("    ✗ Failed ({code_desc})\n");
                failed_projects.push((name.clone(), code_desc));
            }
            Err(e) => {
                eprintln!("    ✗ Error: {e}\n");
                failed_projects.push((name.clone(), e.to_string()));
            }
        }
    }

    if !failed_projects.is_empty() {
        eprintln!(
            "Summary: {} failed, {} skipped, {} total.",
            failed_projects.len(),
            skipped,
            targets.len()
        );
        return Err(SilentExit(1).into());
    }

    Ok(())
}
