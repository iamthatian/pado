use anyhow::Result;
use clap::{Parser, Subcommand};
use clap_complete::engine::ArgValueCompleter;
use std::path::PathBuf;

pub trait Run {
    fn run(self) -> Result<()>;
}

#[derive(Parser)]
#[command(name = "pado")]
#[command(version)]
#[command(about = "A tidal flow through your projects — project-aware navigation and tooling")]
#[command(after_help = "Use 'pado <command> --help' for more information on a specific command.")]
#[command(help_template = "\
{about-with-newline}
{usage-heading} {usage}

{before-help}Navigation & Query:
  query        Query tracked projects using frecency & keyword matching
  switch       Interactive project switcher (fzf)
  recent       Show recently accessed projects

Shell Integration:
  init         Output shell integration script (zsh, bash, fish, nushell, powershell)
  prompt       Get prompt string for shell integration
  completions  Generate shell completion scripts

Project Management:
  list         List all known projects
  checkouts    List physical checkouts / worktrees for a project
  alias        Manage project aliases
  stats        Show project statistics
  star         Star/unstar a project
  tag          Manage project tags
  add          Add or bump project in known projects list
  remove       Remove project(s) from list
  clear        Clear all known projects
  cleanup      Remove missing/non-existent projects
  discover     Discover projects recursively
  import       Import projects from zoxide or projectile

Build & Execution:
  actions      List discovered project commands without executing them
  action       Inspect or resolve a specific project command
  build        Build the current project (autodetects or uses .pado.toml)
  test         Test the current project (autodetects or uses .pado.toml)
  run          Run the current project (autodetects or uses .pado.toml)
  exec         Execute a custom command from .pado.toml
  exec-all     Execute command in all tracked projects

Project Insight:
  detect       Fast multi-dimensional project detection with evidence
  inspect      Inspect project, workspace, and VCS metadata
  types        List registered built-in and custom detectors
  health       Inspect project or portfolio health and actionable findings
  deps         Inspect normalized dependency inventory, graph, and SBOMs
  outdated     Inspect ecosystem-aware dependency update candidates
  audit        Audit resolved dependencies for known security advisories
  toolchains   Inspect declared and available project toolchains
  status       Inspect local and optionally remote repository/CI state
  type         Detect and print project type
  files        List project files respecting .gitignore
  find         Find project files matching a pattern
  search       Search project contents with ripgrep or named presets
  todo         Find TODO/FIXME/BUG/HACK/XXX/NOTE annotations (preset shorthand)
  tree         Show project directory tree

Configuration & Diagnostics:
  config       Show or edit configuration
  doctor       Check pado configuration, data store, and integrations

{options}{after-help}
")]
pub struct Cli {
    #[arg(long, short = 'w', help = "Resolve enclosing workspace/monorepo root")]
    pub workspace: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
#[command(defer = true)]
pub enum Commands {
    #[command(display_order = 1)]
    Query {
        #[arg(add = ArgValueCompleter::new(completions::complete_query_projects))]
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
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        null: bool,
    },

    #[command(display_order = 2)]
    Init {
        shell: Option<String>,
        #[arg(long, default_value = "p")]
        cmd: String,
        #[arg(long)]
        no_cmd: bool,
        #[arg(long, default_value = "pwd")]
        hook: String,
    },

    #[command(display_order = 3)]
    Prompt,

    #[command(display_order = 4)]
    Completions { shell: clap_complete::Shell },

    #[command(display_order = 8)]
    Detect {
        path: Option<PathBuf>,
        #[arg(long, help = "Explain why each dimension and marker matched")]
        explain: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Inspect {
        path: Option<PathBuf>,
        #[arg(long, help = "Explain why each dimension and marker matched")]
        explain: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 10)]
    Types {
        #[arg(
            long,
            help = "Filter by category (ecosystem, build-system, task-runner, framework, infrastructure, workspace, generic)"
        )]
        category: Option<String>,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Health {
        #[arg(long)]
        local: bool,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        online: bool,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        only: Option<String>,
        #[arg(long, value_enum)]
        severity: Option<intel::SeverityArg>,
        #[arg(long)]
        explain: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        require_complete: bool,
        #[arg(long, value_enum)]
        fail_on: Option<intel::SeverityArg>,
        #[arg(long)]
        probe_toolchains: bool,
        #[arg(long)]
        allow_external_tools: bool,
        #[arg(long)]
        allow_repo_checks: bool,
    },

    #[command(display_order = 9)]
    Deps {
        #[arg(long)]
        direct: bool,
        #[arg(long)]
        transitive: bool,
        #[arg(long)]
        tree: bool,
        #[arg(long)]
        why: Option<String>,
        #[arg(long, value_enum)]
        format: Option<intel::DepsFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        from_sbom: Option<PathBuf>,
        #[arg(long)]
        extractor: Option<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        name: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
    },

    #[command(display_order = 9)]
    Outdated {
        #[arg(long)]
        local: bool,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        online: bool,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        compatible: bool,
        #[arg(long)]
        direct: bool,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Audit {
        #[arg(long)]
        local: bool,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        online: bool,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long, value_enum)]
        fail_on: Option<intel::SeverityArg>,
        #[arg(long)]
        require_complete: bool,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Toolchains {
        #[arg(long)]
        probe: bool,
        #[arg(long)]
        online: bool,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        unsupported: bool,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Status {
        #[arg(long)]
        online: bool,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Ecosystems {
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 9)]
    Providers {
        #[arg(long)]
        capability: Option<String>,
        #[arg(long)]
        ecosystem: Option<String>,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 10)]
    Type,

    #[command(display_order = 11)]
    Files {
        #[arg(long, short)]
        pattern: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        checkouts: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        null: bool,
    },

    #[command(display_order = 12)]
    Find {
        pattern: String,
        #[arg(long)]
        print: bool,
    },

    #[command(display_order = 13)]
    Search {
        query: Option<String>,
        #[arg(long)]
        preset: Option<String>,
        #[arg(long = "keyword", short = 'k')]
        keywords: Vec<String>,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        null: bool,
    },

    #[command(display_order = 14)]
    Todo {
        #[arg(long = "keyword", short = 'k')]
        keywords: Vec<String>,
        #[arg(long)]
        all: bool,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        null: bool,
    },

    #[command(display_order = 15)]
    Tree,

    #[command(display_order = 18, visible_alias = "commands")]
    Actions {
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 19)]
    Action {
        #[command(subcommand)]
        command: build_cmd::ActionCommands,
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
    Exec {
        #[arg(add = ArgValueCompleter::new(completions::complete_exec_commands))]
        command: String,
    },

    #[command(display_order = 24)]
    ExecAll {
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        checkouts: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        shell: bool,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },

    #[command(display_order = 30)]
    List {
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long, short)]
        verbose: bool,
        #[arg(long)]
        path: bool,
        #[arg(long)]
        null: bool,
        #[arg(long, short)]
        score: bool,
        #[arg(long)]
        sort_by: Option<String>,
        #[arg(long)]
        starred: bool,
        #[arg(long = "type", short = 't')]
        project_type: Option<String>,
        #[arg(long = "ecosystem")]
        ecosystem: Option<String>,
        #[arg(long = "build-system")]
        build_system: Option<String>,
        #[arg(long = "workspace-kind", alias = "workspace")]
        workspace_filter: Option<String>,
        #[arg(long = "infrastructure")]
        infrastructure: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        checkouts: bool,
    },

    #[command(display_order = 31)]
    Checkouts {
        /// Project name, alias, path, or omit for current project
        project: Option<String>,
        /// Set the preferred checkout path for this project
        #[arg(long)]
        prefer: Option<PathBuf>,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        null: bool,
    },

    #[command(display_order = 31)]
    Alias {
        /// Alias name
        name: Option<String>,
        /// Target project name or path
        target: Option<String>,
        /// Remove the named alias
        #[arg(long, short)]
        remove: bool,
        #[arg(long, value_enum)]
        format: Option<output::OutputFormat>,
        #[arg(long)]
        json: bool,
    },

    #[command(display_order = 31)]
    Switch {
        #[arg(long)]
        recent: bool,
        #[arg(long)]
        starred: bool,
        #[arg(long)]
        print_only: bool,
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
        #[arg(add = ArgValueCompleter::new(completions::complete_star_projects))]
        path: Option<PathBuf>,
        #[arg(long)]
        unstar: bool,
    },

    #[command(display_order = 35)]
    Tag {
        #[command(subcommand)]
        command: tag::TagCommands,
    },

    #[command(display_order = 35)]
    Add {
        path: Option<PathBuf>,
        #[arg(long, short)]
        quiet: bool,
        #[arg(long)]
        score: Option<f64>,
    },

    #[command(display_order = 36)]
    Remove {
        #[arg(add = ArgValueCompleter::new(completions::complete_tracked_project_paths))]
        path: Option<PathBuf>,
        #[arg(long)]
        all: bool,
        #[arg(long, short)]
        yes: bool,
    },

    #[command(display_order = 37)]
    Clear {
        #[arg(long, short)]
        yes: bool,
    },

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
mod common;
mod completions;
mod config_cmd;
mod doctor;
mod files;
mod import;
mod info;
mod init;
mod intel;
mod list;
mod output;
mod query;
mod remove;
mod search;
mod tag;
mod worktree_cmd;

pub use common::SilentExit;

impl Run for Cli {
    fn run(self) -> Result<()> {
        let workspace = self.workspace;
        match self.command {
            Some(cmd) => cmd.run_with_workspace(workspace),
            None => {
                let config = pado::GlobalConfig::load().unwrap_or_default();
                let root = common::resolve_current_root(&config, self.workspace)?;

                if config.behavior.auto_add_on_cd {
                    let excludes = config.exclude_matcher();
                    if !excludes.matches_lexical(&root)
                        && let Ok(canon) = root.canonicalize()
                        && (canon == root || !excludes.matches_lexical(&canon))
                        && let Ok(store) = pado::default_project_store()
                    {
                        let meta = libpado::ProjectMetadata::inspect(canon);
                        let max_age = config.effective_max_age();
                        let now = chrono::Utc::now();
                        let _ = libpado::ProjectStore::update(&store, |registry| {
                            registry.record_access(meta, 1.0, max_age, now);
                            Ok(())
                        });
                    }
                }

                println!("{}", root.display());
                Ok(())
            }
        }
    }
}

impl Run for Commands {
    fn run(self) -> Result<()> {
        self.run_with_workspace(false)
    }
}

impl Commands {
    fn run_with_workspace(self, workspace: bool) -> Result<()> {
        match self {
            Commands::Query {
                keywords,
                list,
                score,
                interactive,
                exclude,
                project_type,
                tags,
                starred,
                format,
                json,
                null,
            } => query::run_query(query::QueryCliArgs {
                keywords,
                list,
                score,
                interactive,
                exclude,
                project_type,
                tags,
                starred,
                format,
                json,
                null,
            }),
            Commands::Init {
                shell,
                cmd,
                no_cmd,
                hook,
            } => init::run_init(shell, cmd, no_cmd, hook),
            Commands::Prompt => init::run_prompt(),
            Commands::Completions { shell } => init::run_completions(shell),
            Commands::Add { path, quiet, score } => add::run_add(path, quiet, score),
            Commands::Star { path, unstar } => add::run_star(path, unstar),
            Commands::Tag { command } => tag::run_tag(command),
            Commands::Remove { path, all, yes } => remove::run_remove(path, all, yes),
            Commands::Clear { yes } => remove::run_clear(yes),
            Commands::Cleanup => remove::run_cleanup(),
            Commands::Discover { path, depth } => remove::run_discover(path, depth),
            Commands::Import { from, path, merge } => import::run_import(from, path, merge),
            Commands::List {
                format,
                json,
                verbose,
                path,
                null,
                score,
                sort_by,
                starred,
                project_type,
                ecosystem,
                build_system,
                workspace_filter,
                infrastructure,
                tags,
                checkouts,
            } => list::run_list(list::ListCliArgs {
                format,
                json,
                verbose,
                path,
                null,
                score,
                sort_by,
                starred,
                project_type,
                ecosystem,
                build_system,
                workspace_filter,
                infrastructure,
                tags,
                checkouts,
            }),
            Commands::Checkouts {
                project,
                prefer,
                format,
                json,
                null,
            } => worktree_cmd::run_checkouts(project, prefer, format, json, null),
            Commands::Alias {
                name,
                target,
                remove,
                format,
                json,
            } => worktree_cmd::run_alias(name, target, remove, format, json),
            Commands::Recent { limit } => list::run_recent(limit),
            Commands::Stats => list::run_stats(),
            Commands::Switch {
                recent,
                starred,
                print_only,
            } => list::run_switch(recent, starred, print_only),
            Commands::Detect {
                path,
                explain,
                format,
                json,
            } => info::run_detect(path, workspace, explain, format, json),
            Commands::Inspect {
                path,
                explain,
                format,
                json,
            } => info::run_inspect(path, workspace, explain, format, json),
            Commands::Types {
                category,
                format,
                json,
            } => info::run_types(category, format, json),
            Commands::Health {
                local,
                offline,
                online,
                refresh,
                dry_run,
                only,
                severity,
                explain,
                json,
                all,
                tags,
                project_type,
                starred,
                require_complete,
                fail_on,
                probe_toolchains,
                allow_external_tools,
                allow_repo_checks,
            } => intel::run_health(intel::HealthCliArgs {
                local,
                offline,
                online,
                refresh,
                dry_run,
                only,
                severity,
                explain,
                json,
                workspace,
                all,
                tags,
                project_type,
                starred,
                require_complete,
                fail_on,
                probe_toolchains,
                allow_external_tools,
                allow_repo_checks,
            }),
            Commands::Deps {
                direct,
                transitive,
                tree,
                why,
                format,
                json,
                from_sbom,
                extractor,
                kind,
                all,
                name,
                tags,
                project_type,
                starred,
            } => intel::run_deps(intel::DepsCliArgs {
                direct,
                transitive,
                tree,
                why,
                format,
                json,
                from_sbom,
                extractor,
                kind,
                workspace,
                all,
                name,
                tags,
                project_type,
                starred,
            }),
            Commands::Outdated {
                local,
                offline,
                online,
                refresh,
                dry_run,
                compatible,
                direct,
                all,
                tags,
                project_type,
                starred,
                json,
            } => intel::run_outdated(intel::OutdatedCliArgs {
                local,
                offline,
                online,
                refresh,
                dry_run,
                compatible,
                direct,
                workspace,
                all,
                tags,
                project_type,
                starred,
                json,
            }),
            Commands::Audit {
                local,
                offline,
                online,
                refresh,
                dry_run,
                provider,
                fail_on,
                require_complete,
                all,
                tags,
                project_type,
                starred,
                json,
            } => intel::run_audit(intel::AuditCliArgs {
                local,
                offline,
                online,
                refresh,
                dry_run,
                provider,
                fail_on,
                require_complete,
                workspace,
                all,
                tags,
                project_type,
                starred,
                json,
            }),
            Commands::Toolchains {
                probe,
                online,
                offline,
                unsupported,
                all,
                tags,
                project_type,
                starred,
                json,
            } => intel::run_toolchains(intel::ToolchainsCliArgs {
                probe,
                online,
                offline,
                unsupported,
                workspace,
                all,
                tags,
                project_type,
                starred,
                json,
            }),
            Commands::Status {
                online,
                offline,
                all,
                tags,
                project_type,
                starred,
                json,
            } => intel::run_status(intel::StatusCliArgs {
                online,
                offline,
                workspace,
                all,
                tags,
                project_type,
                starred,
                json,
            }),
            Commands::Ecosystems { json } => intel::run_ecosystems(json),
            Commands::Providers {
                capability,
                ecosystem,
                json,
            } => intel::run_providers(capability.as_deref(), ecosystem.as_deref(), json),
            Commands::Type => info::run_type(),
            Commands::Files {
                pattern,
                all,
                tags,
                project_type,
                starred,
                checkouts,
                format,
                json,
                null,
            } => files::run_files(files::FilesCliArgs {
                pattern,
                all,
                tags,
                project_type,
                starred,
                checkouts,
                workspace,
                format,
                json,
                null,
            }),
            Commands::Find { pattern, print } => files::run_find(pattern, print, workspace),
            Commands::Search {
                query,
                preset,
                keywords,
                all,
                tags,
                project_type,
                starred,
                format,
                json,
                null,
            } => search::run_search(search::SearchCliArgs {
                query,
                preset,
                keywords,
                all,
                tags,
                project_type,
                starred,
                format,
                json,
                null,
                workspace,
            }),
            Commands::Todo {
                keywords,
                all,
                tags,
                project_type,
                starred,
                format,
                json,
                null,
            } => search::run_search(search::SearchCliArgs {
                query: None,
                preset: Some("todo".to_string()),
                keywords,
                all,
                tags,
                project_type,
                starred,
                format,
                json,
                null,
                workspace,
            }),
            Commands::Tree => files::run_tree(workspace),
            Commands::Actions { format, json } => build_cmd::run_actions(workspace, format, json),
            Commands::Action { command } => build_cmd::run_action(command, workspace),
            Commands::Build { args } => build_cmd::run_build(args),
            Commands::Test { args } => build_cmd::run_test(args),
            Commands::Run { args } => build_cmd::run_run(args),
            Commands::Exec { command } => build_cmd::run_exec(command),
            Commands::ExecAll {
                tags,
                project_type,
                starred,
                checkouts,
                dry_run,
                shell,
                command,
            } => build_cmd::run_exec_all(build_cmd::ExecAllCliArgs {
                command,
                tags,
                project_type,
                starred,
                checkouts,
                dry_run,
                shell,
            }),
            Commands::Config { path, edit, show } => config_cmd::run_config(path, edit, show),
            Commands::Doctor => doctor::run_doctor(),
        }
    }
}
