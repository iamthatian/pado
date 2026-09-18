use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "padofetch")]
#[command(about = "Neofetch-style project information and statistics tool")]
#[command(version)]
pub struct Cli {
    #[arg(long, global = true, help = "Disable ANSI color output")]
    pub no_color: bool,

    #[arg(long, global = true, help = "Hide language ASCII art")]
    pub no_ascii: bool,

    #[arg(
        long,
        global = true,
        value_name = "LANG",
        help = "Override ASCII art language (e.g. rust, python, pado)"
    )]
    pub ascii: Option<String>,

    #[arg(long, global = true, help = "Output structured JSON")]
    pub json: bool,

    #[arg(
        long,
        short = 'w',
        global = true,
        help = "Inspect enclosing workspace/monorepo root"
    )]
    pub workspace: bool,

    #[arg(
        long,
        global = true,
        help = "Include tracked working-tree dirty status (opt-in)"
    )]
    pub dirty: bool,

    #[arg(
        long,
        global = true,
        help = "Include untracked file detection in dirty status (implies --dirty, opt-in)"
    )]
    pub untracked: bool,

    #[arg(
        long,
        global = true,
        help = "Include commit count and contributor history stats (opt-in, expensive on large repos)"
    )]
    pub history: bool,

    #[arg(
        long,
        global = true,
        help = "Enable all opt-in VCS checks (--dirty --untracked --history)"
    )]
    pub full: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
#[command(defer = true)]
pub enum Commands {
    Info,
    Health,
    Deps,
    Outdated,
    /// Show lightweight VCS status across the current project or tracked projects
    Status {
        /// Inspect all tracked projects
        #[arg(long)]
        all: bool,
        /// Filter tracked projects by tag
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Filter tracked projects by type
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        /// Filter tracked projects to starred only
        #[arg(long)]
        starred: bool,
        /// Include all physical checkouts rather than grouping logical projects
        #[arg(long)]
        checkouts: bool,
        /// Check local upstream ahead/behind divergence (never touches network)
        #[arg(long)]
        upstream: bool,
    },
}
