//! Structured command resolution separating *what* to execute from *how* it is executed.
//!
//! Built-in build-system commands resolve to [`Invocation::Direct`] argument vectors with
//! [`CommandOrigin::Builtin`], avoiding shell interpolation and allowing embedders (CLI,
//! editors, agent runtimes) to apply their own sandboxing and authorization policies.
//! Repository-defined commands from `.pado.toml` resolve to [`Invocation::Shell`] with
//! [`CommandOrigin::ProjectConfig`], preserving shell semantics and explicit provenance.

use crate::build::BuildSystem;
#[cfg(feature = "config")]
use crate::config::ProjectConfig;
#[cfg(feature = "config")]
use crate::error::PadoError;
#[cfg(feature = "config")]
use crate::project::{CustomProjectTypeRule, RootEntries, detect_project_type_names};
#[cfg(feature = "config")]
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Logical project command action.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CommandAction {
    Build,
    Test,
    Run,
    Outdated,
    Custom(String),
}

impl CommandAction {
    /// Returns the action name as used in `.pado.toml` `[commands]` and CLI subcommands.
    pub fn as_str(&self) -> &str {
        match self {
            CommandAction::Build => "build",
            CommandAction::Test => "test",
            CommandAction::Run => "run",
            CommandAction::Outdated => "outdated",
            CommandAction::Custom(name) => name.as_str(),
        }
    }
}

/// Provenance of a resolved [`CommandSpec`].
///
/// Embedders can inspect this before execution to distinguish known built-in toolchain
/// invocations from arbitrary repository-provided or user-configured shell scripts.
///
/// **Security note**: Discovered commands (especially from `.pado.toml`) are NOT automatically
/// trusted; callers should inspect `origin` and `invocation` before executing them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOrigin {
    /// Derived from a detected built-in [`BuildSystem`].
    Builtin(BuildSystem),
    /// Loaded from a custom `[project_types.<name>.commands]` rule in global configuration.
    CustomProjectType(String),
    /// Loaded from a `.pado.toml` file at the given path.
    ProjectConfig(PathBuf),
}

impl CommandOrigin {
    /// Returns a concise human/machine-readable source label.
    pub fn source_label(&self) -> String {
        match self {
            CommandOrigin::Builtin(bs) => format!("builtin:{}", bs.as_str()),
            CommandOrigin::CustomProjectType(name) => format!("project_types.{name}"),
            CommandOrigin::ProjectConfig(_) => ".pado.toml".to_string(),
        }
    }
}

/// How a command should be invoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    /// Direct process execution without a shell wrapper.
    Direct {
        program: OsString,
        args: Vec<OsString>,
    },
    /// Shell script execution (used for explicit `.pado.toml` commands).
    Shell { script: String },
}

impl Invocation {
    /// Constructs a [`Invocation::Direct`] plan from a program and argument slice.
    pub fn direct<P, I, A>(program: P, args: I) -> Self
    where
        P: Into<OsString>,
        I: IntoIterator<Item = A>,
        A: Into<OsString>,
    {
        Self::Direct {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
        }
    }

    /// Constructs an [`Invocation::Shell`] plan.
    pub fn shell(script: impl Into<String>) -> Self {
        Self::Shell {
            script: script.into(),
        }
    }

    /// Appends extra user arguments to the invocation.
    ///
    /// - For [`Invocation::Direct`], arguments are appended verbatim without shell parsing.
    /// - For [`Invocation::Shell`], arguments are POSIX-shell-quoted and appended to `script`.
    pub fn with_extra_args(self, extra: &[OsString]) -> Self {
        if extra.is_empty() {
            return self;
        }
        match self {
            Invocation::Direct { program, mut args } => {
                args.extend(extra.iter().cloned());
                Invocation::Direct { program, args }
            }
            Invocation::Shell { mut script } => {
                for arg in extra {
                    script.push(' ');
                    script.push_str(&shell_quote(&arg.to_string_lossy()));
                }
                Invocation::Shell { script }
            }
        }
    }

    /// Returns `"direct"` or `"shell"` describing how this command is executed.
    pub fn mode_label(&self) -> &'static str {
        match self {
            Invocation::Direct { .. } => "direct",
            Invocation::Shell { .. } => "shell",
        }
    }

    /// Formats a human-readable command line suitable for display/logging.
    pub fn display_command(&self) -> String {
        match self {
            Invocation::Direct { program, args } => {
                let mut parts = Vec::with_capacity(1 + args.len());
                parts.push(shell_quote(&program.to_string_lossy()));
                for arg in args {
                    parts.push(shell_quote(&arg.to_string_lossy()));
                }
                parts.join(" ")
            }
            Invocation::Shell { script } => script.clone(),
        }
    }
}

/// Complete, execution-agnostic command plan resolved for a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub action: CommandAction,
    pub invocation: Invocation,
    pub cwd: PathBuf,
    pub build_system: Option<BuildSystem>,
    pub origin: CommandOrigin,
}

impl CommandSpec {
    /// Returns a copy of this spec with `extra` arguments appended.
    pub fn with_extra_args(mut self, extra: &[OsString]) -> Self {
        self.invocation = self.invocation.with_extra_args(extra);
        self
    }
}

/// Resolves a built-in command plan for an explicit `build_system` at `root`.
pub fn resolve_builtin_command_for(
    root: &Path,
    build_system: BuildSystem,
    action: CommandAction,
) -> Option<CommandSpec> {
    let (program, args) = build_system.direct_command(&action)?;
    Some(CommandSpec {
        action,
        invocation: Invocation::direct(program, args.iter().copied()),
        cwd: root.to_path_buf(),
        build_system: Some(build_system),
        origin: CommandOrigin::Builtin(build_system),
    })
}

/// Detects the primary build system at `root` and resolves its built-in command plan.
pub fn resolve_builtin_command(root: &Path, action: CommandAction) -> Option<CommandSpec> {
    let build_system = BuildSystem::detect(root);
    resolve_builtin_command_for(root, build_system, action)
}

/// Resolves a command plan using an optional pre-loaded [`ProjectConfig`] (no config I/O).
///
/// Explicit commands in `config` take precedence over detected built-in commands and
/// produce [`Invocation::Shell`] with [`CommandOrigin::ProjectConfig`].
#[cfg(feature = "config")]
pub fn resolve_command_with_config(
    root: &Path,
    action: CommandAction,
    config: Option<(&ProjectConfig, &Path)>,
    extra_args: &[OsString],
) -> Option<CommandSpec> {
    if let Some((cfg, config_path)) = config
        && let Some(script) = cfg.get_command(action.as_str())
    {
        return Some(
            CommandSpec {
                action,
                invocation: Invocation::shell(script),
                cwd: root.to_path_buf(),
                build_system: None,
                origin: CommandOrigin::ProjectConfig(config_path.to_path_buf()),
            }
            .with_extra_args(extra_args),
        );
    }

    resolve_builtin_command(root, action).map(|spec| spec.with_extra_args(extra_args))
}

/// Resolves a command plan using optional `.pado.toml` config AND custom `[project_types.*]`
/// rules with deterministic precedence:
///
/// 1. Explicit `.pado.toml` `[commands]` (`CommandOrigin::ProjectConfig`, `Invocation::Shell`)
/// 2. Matched `[project_types.<name>.commands]` (`CommandOrigin::CustomProjectType`, `Invocation::Shell`)
/// 3. Built-in `BuildSystem` defaults (`CommandOrigin::Builtin`, `Invocation::Direct`)
#[cfg(feature = "config")]
pub fn resolve_command_full(
    root: &Path,
    action: CommandAction,
    config: Option<(&ProjectConfig, &Path)>,
    custom_types: &BTreeMap<String, CustomProjectTypeRule>,
    extra_args: &[OsString],
) -> Option<CommandSpec> {
    if let Some((cfg, config_path)) = config
        && let Some(script) = cfg.get_command(action.as_str())
    {
        return Some(
            CommandSpec {
                action,
                invocation: Invocation::shell(script),
                cwd: root.to_path_buf(),
                build_system: None,
                origin: CommandOrigin::ProjectConfig(config_path.to_path_buf()),
            }
            .with_extra_args(extra_args),
        );
    }

    if !custom_types.is_empty()
        && let Ok(entries) = RootEntries::scan(root)
    {
        let override_lang = config.and_then(|(cfg, _)| cfg.language.as_deref());
        let matched_types = detect_project_type_names(root, &entries, custom_types, override_lang);
        for type_name in matched_types {
            if let Some(rule) = custom_types.get(&type_name)
                && rule.enabled
                && let Some(script) = rule.commands.get(action.as_str())
            {
                return Some(
                    CommandSpec {
                        action,
                        invocation: Invocation::shell(script),
                        cwd: root.to_path_buf(),
                        build_system: None,
                        origin: CommandOrigin::CustomProjectType(type_name),
                    }
                    .with_extra_args(extra_args),
                );
            }
        }
    }

    resolve_builtin_command(root, action).map(|spec| spec.with_extra_args(extra_args))
}

/// Discovers and resolves all available project commands without executing any of them.
///
/// Combines explicit `.pado.toml` `[commands]`, matched custom `[project_types.*]` commands,
/// and conventional built-in defaults (`build`, `test`, `run`, `outdated`) in deterministic order.
#[cfg(feature = "config")]
pub fn list_commands(
    root: &Path,
    config: Option<(&ProjectConfig, &Path)>,
    custom_types: &BTreeMap<String, CustomProjectTypeRule>,
) -> Vec<CommandSpec> {
    let mut action_names: BTreeSet<String> = BTreeSet::new();
    for builtin_name in ["build", "test", "run", "outdated"] {
        action_names.insert(builtin_name.to_string());
    }
    if let Some((cfg, _)) = config {
        for name in cfg.commands.keys() {
            action_names.insert(name.clone());
        }
    }
    if !custom_types.is_empty()
        && let Ok(entries) = RootEntries::scan(root)
    {
        let override_lang = config.and_then(|(cfg, _)| cfg.language.as_deref());
        let matched = detect_project_type_names(root, &entries, custom_types, override_lang);
        for type_name in matched {
            if let Some(rule) = custom_types.get(&type_name)
                && rule.enabled
            {
                for name in rule.commands.keys() {
                    action_names.insert(name.clone());
                }
            }
        }
    }

    let mut specs = Vec::new();
    for name in action_names {
        let action = match name.as_str() {
            "build" => CommandAction::Build,
            "test" => CommandAction::Test,
            "run" => CommandAction::Run,
            "outdated" => CommandAction::Outdated,
            other => CommandAction::Custom(other.to_string()),
        };
        if let Some(spec) = resolve_command_full(root, action, config, custom_types, &[]) {
            specs.push(spec);
        }
    }
    specs
}

/// Loads `.pado.toml` (if present) from `root` and resolves the command plan for `action`.
///
/// Propagates [`PadoError::ConfigParse`] if `.pado.toml` exists but is malformed.
#[cfg(feature = "config")]
pub fn resolve_command(
    root: &Path,
    action: CommandAction,
    extra_args: &[OsString],
) -> Result<Option<CommandSpec>, PadoError> {
    let config_path = root.join(".pado.toml");
    let config = ProjectConfig::load(root)?;
    Ok(resolve_command_with_config(
        root,
        action,
        config.as_ref().map(|c| (c, config_path.as_path())),
        extra_args,
    ))
}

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
