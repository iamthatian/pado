use clap::Parser;
use std::io::{self, Write};
use std::process::ExitCode;

mod ascii;
mod ascii_data;
mod cli;
mod commands;
mod utils;

use cli::{Cli, Commands};
use commands::{
    InfoOptions, SilentExit, StatusCliOptions, run_deps, run_health, run_info, run_outdated,
    run_status,
};

fn main() -> ExitCode {
    let cli = Cli::parse();

    let info_opts = InfoOptions {
        no_color: cli.no_color,
        no_ascii: cli.no_ascii,
        ascii: cli.ascii,
        json: cli.json,
        workspace: cli.workspace,
        dirty: cli.dirty || cli.untracked || cli.full,
        untracked: cli.untracked || cli.full,
        history: cli.history || cli.full,
    };

    let command = cli.command.unwrap_or(Commands::Info);

    let result = match command {
        Commands::Info => run_info(info_opts),
        Commands::Health => run_health(),
        Commands::Deps => run_deps(),
        Commands::Outdated => run_outdated(),
        Commands::Status {
            all,
            tags,
            project_type,
            starred,
            checkouts,
            upstream,
        } => run_status(StatusCliOptions {
            all,
            tags,
            project_type,
            starred,
            checkouts,
            untracked: cli.untracked || cli.full,
            upstream: upstream || cli.full,
            json: cli.json,
            workspace: cli.workspace,
        }),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if let Some(silent) = e.downcast_ref::<SilentExit>() {
                return ExitCode::from((silent.0 & 0xff) as u8);
            }
            _ = writeln!(io::stderr(), "Error: {e:?}");
            ExitCode::FAILURE
        }
    }
}
