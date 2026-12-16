use anyhow::Result;
use clap::Parser;

mod ascii;
mod ascii_data;
mod cli;
mod commands;
mod stats;
mod utils;

use cli::{Cli, Commands};
use commands::{InfoOptions, run_deps, run_health, run_info, run_outdated};

fn main() -> Result<()> {
    let cli = Cli::parse();

    let info_opts = InfoOptions {
        no_color: cli.no_color,
        no_ascii: cli.no_ascii,
        ascii: cli.ascii,
        json: cli.json,
        workspace: cli.workspace,
    };

    let command = cli.command.unwrap_or(Commands::Info);

    match command {
        Commands::Info => run_info(info_opts),
        Commands::Health => run_health(),
        Commands::Deps => run_deps(),
        Commands::Outdated => run_outdated(),
    }
}
