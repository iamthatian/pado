use anyhow::{Context, Result};
use clap::CommandFactory;
use std::env;
use std::io;

use super::Cli;

pub fn run_init() -> Result<()> {
    let shell_path = env::var("SHELL").context("$SHELL environment variable not set")?;

    let shell_name = shell_path
        .split('/')
        .next_back()
        .context("invalid $SHELL path")?;

    let script = match shell_name {
        "bash" => include_str!("../../shell/pado.bash"),
        "zsh" => include_str!("../../shell/pado.zsh"),
        "fish" => include_str!("../../shell/pado.fish"),
        _ => anyhow::bail!("unsupported shell: {}", shell_name),
    };

    print!("{}", script);
    Ok(())
}

pub fn run_prompt() -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let cwd = env::current_dir().context("failed to get current directory")?;

    if let Ok(root) = libpado::find_project_root_with_markers(&cwd, &config.markers.additional) {
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown");
        let project_type = libpado::detect_project_type(&root);
        let path = if config.prompt.show_full_path {
            root.display().to_string()
        } else {
            name.to_string()
        };

        let output = config.format_prompt(name, project_type.as_str(), &path);
        print!("{}", output);
    }
    Ok(())
}

pub fn run_completions(shell: clap_complete::Shell) -> Result<()> {
    let mut cmd = Cli::command();
    clap_complete::generate(shell, &mut cmd, "pd", &mut io::stdout());
    Ok(())
}
