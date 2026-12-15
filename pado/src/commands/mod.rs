use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

pub trait Run {
    fn run(self) -> Result<()>;
}

#[derive(Parser)]
#[command(name = "pd")]
#[command(version)]
#[command(about = "A tidal flow through your projects — project-aware navigation and tooling")]
#[command(after_help = "Use 'pd <command> --help' for more information on a specific command.")]
#[command(help_template = "\
{about-with-newline}
{usage-heading} {usage}

{before-help}Navigation & Query:
  query        Query tracked projects using frecency & keyword matching
  switch       Interactive project switcher (fzf)
  recent       Show recently accessed projects

Shell Integration:
  init         Output shell integration script
  prompt       Get prompt string for shell integration
  completions  Generate shell completion scripts

Project Management:
  list         List all known projects
  stats        Show project statistics
  star         Star/unstar a project
  add          Add project to known projects list
  remove       Remove project(s) from list
  clear        Clear all known projects
  cleanup      Remove missing/non-existent projects
  discover     Discover projects recursively
  import       Import projects from zoxide or projectile

Build & Execution:
  build        Build the current project (autodetects or uses .pado.toml)
  test         Test the current project (autodetects or uses .pado.toml)
  run          Run the current project (autodetects or uses .pado.toml)
  exec         Execute a custom command from .pado.toml
  exec-all     Execute command in all tracked projects

Project Insight:
  type         Detect and print project type
  files        List project files respecting .gitignore

Configuration & Diagnostics:
  config       Show or edit configuration
  doctor       Check pado configuration, data store, and integrations

{options}{after-help}
")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    #[command(display_order = 1)]
    Query {
        keywords: Vec<String>,
        #[arg(long, short)]
        list: bool,
        #[arg(long, short)]
        score: bool,
        #[arg(long, short)]
        interactive: bool,
        #[arg(long)]
        exclude: Option<PathBuf>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
    },

    #[command(display_order = 2)]
    Init,

    #[command(display_order = 3)]
    Prompt,

    #[command(display_order = 4)]
    Completions { shell: clap_complete::Shell },

    #[command(display_order = 10)]
    Type,

    #[command(display_order = 11)]
    Files {
        #[arg(long, short)]
        pattern: Option<String>,
    },

    #[command(display_order = 20)]
    Build {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    #[command(display_order = 21)]
    Test {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    #[command(display_order = 22)]
    Run {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    #[command(display_order = 23)]
    Exec { command: String },

    #[command(display_order = 24)]
    ExecAll {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
        #[arg(long)]
        tag: Option<String>,
    },

    #[command(display_order = 30)]
    #[command(next_help_heading = "Project Management")]
    List {
        #[arg(long)]
        json: bool,
        #[arg(long, short)]
        verbose: bool,
        #[arg(long)]
        path: bool,
        #[arg(long)]
        sort_by: Option<String>,
        #[arg(long)]
        starred: bool,
    },

    #[command(display_order = 31)]
    Switch {
        #[arg(long)]
        recent: bool,
        #[arg(long)]
        starred: bool,
    },

    #[command(display_order = 32)]
    Recent {
        #[arg(long, short)]
        limit: Option<usize>,
    },

    #[command(display_order = 33)]
    Stats,

    #[command(display_order = 34)]
    Star {
        path: Option<PathBuf>,
        #[arg(long)]
        unstar: bool,
    },

    #[command(display_order = 35)]
    Add { path: Option<PathBuf> },

    #[command(display_order = 36)]
    Remove {
        path: Option<PathBuf>,
        #[arg(long)]
        all: bool,
    },

    #[command(display_order = 37)]
    Clear,

    #[command(display_order = 38)]
    Cleanup,

    #[command(display_order = 39)]
    Discover {
        path: PathBuf,
        #[arg(long, short, default_value = "3")]
        depth: usize,
    },

    #[command(display_order = 40)]
    Import {
        #[arg(long)]
        from: String,
        path: Option<PathBuf>,
        #[arg(long)]
        merge: bool,
    },

    #[command(display_order = 50)]
    Config {
        #[arg(long)]
        path: bool,
        #[arg(long)]
        edit: bool,
        #[arg(long)]
        show: bool,
    },

    #[command(display_order = 51)]
    Doctor,
}

mod add;
mod build_cmd;
mod config_cmd;
mod doctor;
mod files;
mod import;
mod info;
mod init;
mod list;
mod query;
mod remove;

impl Run for Cli {
    fn run(self) -> Result<()> {
        match self.command {
            Some(cmd) => cmd.run(),
            None => {
                use anyhow::Context;
                use std::env;

                let cwd = env::current_dir().context("failed to get current directory")?;

                let root = libpado::find_project_root(&cwd).context("no project root found")?;

                if let Ok(mut list) = pado::load_project_list() {
                    let key = root.to_string_lossy().to_string();
                    let exists = list.projects.contains_key(&key);

                    if exists {
                        list.update_access_time(&root);
                    } else {
                        let _ = list.add_project(root.clone());
                    }

                    let _ = pado::save_project_list(&list);
                }

                println!("{}", root.display());
                Ok(())
            }
        }
    }
}

impl Run for Commands {
    fn run(self) -> Result<()> {
        match self {
            Commands::Query {
                keywords,
                list,
                score,
                interactive,
                exclude,
                project_type,
                starred,
            } => query::run_query(query::QueryCliArgs {
                keywords,
                list,
                score,
                interactive,
                exclude,
                project_type,
                starred,
            }),
            Commands::Init => init::run_init(),
            Commands::Prompt => init::run_prompt(),
            Commands::Completions { shell } => init::run_completions(shell),
            Commands::Add { path } => add::run_add(path),
            Commands::Star { path, unstar } => add::run_star(path, unstar),
            Commands::Remove { path, all } => remove::run_remove(path, all),
            Commands::Clear => remove::run_clear(),
            Commands::Cleanup => remove::run_cleanup(),
            Commands::Discover { path, depth } => remove::run_discover(path, depth),
            Commands::Import { from, path, merge } => import::run_import(from, path, merge),
            Commands::List {
                json,
                verbose,
                path,
                sort_by,
                starred,
            } => list::run_list(json, verbose, path, sort_by, starred),
            Commands::Recent { limit } => list::run_recent(limit),
            Commands::Stats => list::run_stats(),
            Commands::Switch { recent, starred } => list::run_switch(recent, starred),
            Commands::Type => info::run_type(),
            Commands::Files { pattern } => files::run_files(pattern),
            Commands::Build { args } => build_cmd::run_build(args),
            Commands::Test { args } => build_cmd::run_test(args),
            Commands::Run { args } => build_cmd::run_run(args),
            Commands::Exec { command } => build_cmd::run_exec(command),
            Commands::ExecAll { command, tag } => build_cmd::run_exec_all(command, tag),
            Commands::Config { path, edit, show } => config_cmd::run_config(path, edit, show),
            Commands::Doctor => doctor::run_doctor(),
        }
    }
}
