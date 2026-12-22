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
use crate::project::{
    CustomProjectTypeRule, DetectorCommand, DetectorRegistry, detect_project_type_names,
};
use crate::project::{MAX_MANIFEST_BYTES, RootEntries};
#[cfg(feature = "config")]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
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
    /// Derived from a declarative built-in or user-configured detector (`[[detectors]]`).
    Detector(String),
    /// Discovered from a task runner manifest (`package.json`, `justfile`, `Taskfile.yml`, `mise.toml`, `Makefile`).
    TaskRunner {
        runner: String,
        source_file: PathBuf,
    },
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
            CommandOrigin::Detector(id) => format!("detector:{id}"),
            CommandOrigin::TaskRunner {
                runner,
                source_file,
            } => {
                let fname = source_file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("manifest");
                format!("{runner}:{fname}")
            }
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

/// Discovers declared tasks from common project manifests (`package.json`, `justfile`,
/// `Taskfile.yml`, `mise.toml`, `Makefile`) using bounded, deterministic reads with zero
/// subprocess execution.
pub fn discover_tasks(root: &Path, entries: &RootEntries) -> Vec<CommandSpec> {
    let mut specs = Vec::new();
    let mut seen_names = BTreeSet::new();

    // 1. package.json scripts
    if entries.contains_file("package.json") {
        let pkg_path = root.join("package.json");
        if let Some(content) = read_bounded(&pkg_path) {
            let runner = if entries.contains_file("bun.lock") || entries.contains_file("bun.lockb")
            {
                "bun"
            } else if entries.contains_file("pnpm-lock.yaml")
                || entries.contains_file("pnpm-workspace.yaml")
            {
                "pnpm"
            } else if entries.contains_file("yarn.lock") {
                "yarn"
            } else {
                "npm"
            };
            for name in extract_package_json_scripts(&content) {
                if seen_names.insert(name.clone()) {
                    specs.push(CommandSpec {
                        action: action_from_name(&name),
                        invocation: Invocation::direct(runner, ["run", name.as_str()]),
                        cwd: root.to_path_buf(),
                        build_system: None,
                        origin: CommandOrigin::TaskRunner {
                            runner: runner.to_string(),
                            source_file: pkg_path.clone(),
                        },
                    });
                }
            }
        }
    }

    // 2. justfile / Justfile / .justfile
    for candidate in ["justfile", "Justfile", ".justfile"] {
        if entries.contains_file(candidate) {
            let just_path = root.join(candidate);
            if let Some(content) = read_bounded(&just_path) {
                for name in extract_justfile_recipes(&content) {
                    if seen_names.insert(name.clone()) {
                        specs.push(CommandSpec {
                            action: action_from_name(&name),
                            invocation: Invocation::direct("just", [name.as_str()]),
                            cwd: root.to_path_buf(),
                            build_system: None,
                            origin: CommandOrigin::TaskRunner {
                                runner: "just".to_string(),
                                source_file: just_path.clone(),
                            },
                        });
                    }
                }
            }
            break;
        }
    }

    // 3. Taskfile.yml / Taskfile.yaml
    for candidate in [
        "Taskfile.yml",
        "Taskfile.yaml",
        "taskfile.yml",
        "taskfile.yaml",
    ] {
        if entries.contains_file(candidate) {
            let tf_path = root.join(candidate);
            if let Some(content) = read_bounded(&tf_path) {
                for name in extract_taskfile_tasks(&content) {
                    if seen_names.insert(name.clone()) {
                        specs.push(CommandSpec {
                            action: action_from_name(&name),
                            invocation: Invocation::direct("task", [name.as_str()]),
                            cwd: root.to_path_buf(),
                            build_system: None,
                            origin: CommandOrigin::TaskRunner {
                                runner: "task".to_string(),
                                source_file: tf_path.clone(),
                            },
                        });
                    }
                }
            }
            break;
        }
    }

    // 4. mise.toml / .mise.toml
    for candidate in ["mise.toml", ".mise.toml"] {
        if entries.contains_file(candidate) {
            let mise_path = root.join(candidate);
            if let Some(content) = read_bounded(&mise_path) {
                for name in extract_mise_tasks(&content) {
                    if seen_names.insert(name.clone()) {
                        specs.push(CommandSpec {
                            action: action_from_name(&name),
                            invocation: Invocation::direct("mise", ["run", name.as_str()]),
                            cwd: root.to_path_buf(),
                            build_system: None,
                            origin: CommandOrigin::TaskRunner {
                                runner: "mise".to_string(),
                                source_file: mise_path.clone(),
                            },
                        });
                    }
                }
            }
            break;
        }
    }

    // 5. Makefile targets
    for candidate in ["Makefile", "makefile", "GNUmakefile", "GNUMakefile"] {
        if entries.contains_file(candidate) {
            let mk_path = root.join(candidate);
            if let Some(content) = read_bounded(&mk_path) {
                for name in extract_makefile_targets(&content) {
                    if seen_names.insert(name.clone()) {
                        specs.push(CommandSpec {
                            action: action_from_name(&name),
                            invocation: Invocation::direct("make", [name.as_str()]),
                            cwd: root.to_path_buf(),
                            build_system: None,
                            origin: CommandOrigin::TaskRunner {
                                runner: "make".to_string(),
                                source_file: mk_path.clone(),
                            },
                        });
                    }
                }
            }
            break;
        }
    }

    specs
}

/// Resolves all available project commands using a [`DetectorRegistry`], `.pado.toml`,
/// and Level 2 task discovery (`package.json`, `justfile`, `Taskfile.yml`, `mise.toml`, `Makefile`).
#[cfg(feature = "config")]
pub fn list_commands_with_registry(
    root: &Path,
    config: Option<(&ProjectConfig, &Path)>,
    registry: &DetectorRegistry,
) -> Vec<CommandSpec> {
    let Ok(entries) = RootEntries::scan(root) else {
        return Vec::new();
    };
    let mut by_name: BTreeMap<String, CommandSpec> = BTreeMap::new();

    // Lowest precedence: discovered declared tasks.
    for spec in discover_tasks(root, &entries) {
        by_name
            .entry(spec.action.as_str().to_string())
            .or_insert(spec);
    }

    // Middle precedence: declarative built-in and user `[[detectors]]` / `[project_types.*]` commands.
    for action_name in ["build", "test", "run", "outdated"] {
        if let Some((det, cmd)) = registry.find_command_for(root, &entries, action_name) {
            let (invocation, origin) = match cmd {
                DetectorCommand::Direct(argv) if !argv.is_empty() => (
                    Invocation::direct(&argv[0], &argv[1..]),
                    CommandOrigin::Detector(det.id.clone()),
                ),
                DetectorCommand::Shell(script) => (
                    Invocation::shell(script),
                    CommandOrigin::CustomProjectType(det.id.clone()),
                ),
                _ => continue,
            };
            by_name.insert(
                action_name.to_string(),
                CommandSpec {
                    action: action_from_name(action_name),
                    invocation,
                    cwd: root.to_path_buf(),
                    build_system: None,
                    origin,
                },
            );
        }
    }

    // Highest precedence: explicit `.pado.toml` `[commands]`.
    if let Some((cfg, config_path)) = config {
        for (name, script) in &cfg.commands {
            by_name.insert(
                name.clone(),
                CommandSpec {
                    action: action_from_name(name),
                    invocation: Invocation::shell(script),
                    cwd: root.to_path_buf(),
                    build_system: None,
                    origin: CommandOrigin::ProjectConfig(config_path.to_path_buf()),
                },
            );
        }
    }

    by_name.into_values().collect()
}

fn action_from_name(name: &str) -> CommandAction {
    match name {
        "build" => CommandAction::Build,
        "test" => CommandAction::Test,
        "run" => CommandAction::Run,
        "outdated" => CommandAction::Outdated,
        other => CommandAction::Custom(other.to_string()),
    }
}

fn read_bounded(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_MANIFEST_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    String::from_utf8(buf).ok()
}

fn extract_package_json_scripts(content: &str) -> Vec<String> {
    #[cfg(feature = "persistence-json")]
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(content)
        && let Some(obj) = val.get("scripts").and_then(|v| v.as_object())
    {
        return obj.keys().cloned().collect();
    }

    // Minimal fallback when `serde_json` is not enabled (handles single-line & multi-line JSON).
    let mut out = Vec::new();
    if let Some(pos) = content.find("\"scripts\"") {
        let rest = &content[pos..];
        if let Some(open) = rest.find('{') {
            let body = &rest[open + 1..];
            let mut depth = 1usize;
            let mut in_str = false;
            let mut escaped = false;
            let mut end = body.len();
            for (i, ch) in body.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                match ch {
                    '\\' if in_str => escaped = true,
                    '"' => in_str = !in_str,
                    '{' if !in_str => depth += 1,
                    '}' if !in_str => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let slice = &body[..end];
            let bytes = slice.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
                    i += 1;
                }
                if i >= bytes.len() || bytes[i] != b'"' {
                    break;
                }
                i += 1;
                let key_start = i;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                let key = &slice[key_start..i.min(bytes.len())];
                if i < bytes.len() {
                    i += 1; // closing quote
                }
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b':' {
                    i += 1;
                    if !key.is_empty() {
                        out.push(key.to_string());
                    }
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    // Skip the string value
                    if i < bytes.len() && bytes[i] == b'"' {
                        i += 1;
                        while i < bytes.len() && bytes[i] != b'"' {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                        if i < bytes.len() {
                            i += 1;
                        }
                    }
                }
            }
        }
    }
    out
}

fn extract_justfile_recipes(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in content.lines() {
        if line.is_empty()
            || line.starts_with(' ')
            || line.starts_with('\t')
            || line.starts_with('#')
            || line.starts_with('[')
            || line.starts_with('@')
        {
            continue;
        }
        let trimmed = line.trim_end();
        if trimmed.starts_with("set ")
            || trimmed.starts_with("alias ")
            || trimmed.starts_with("export ")
            || trimmed.starts_with("import ")
            || trimmed.starts_with("mod ")
        {
            continue;
        }
        // Reject variable assignment `foo := bar`
        if let Some(colon) = trimmed.find(':') {
            if trimmed[colon..].starts_with(":=") {
                continue;
            }
            let head = trimmed[..colon].trim();
            let name = head.split_whitespace().next().unwrap_or("");
            if !name.is_empty()
                && !name.starts_with('_')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                out.push(name.to_string());
            }
        }
    }
    out
}

fn extract_taskfile_tasks(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_tasks = false;
    let mut task_indent: Option<usize> = None;

    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        if indent == 0 {
            in_tasks = trimmed == "tasks:" || trimmed.starts_with("tasks:");
            task_indent = None;
            continue;
        }
        if !in_tasks {
            continue;
        }
        let target_indent = *task_indent.get_or_insert(indent);
        if indent == target_indent
            && let Some(name) = trimmed.strip_suffix(':')
        {
            let clean = name.trim().trim_matches('"').trim_matches('\'');
            if !clean.is_empty() && !clean.starts_with('_') {
                out.push(clean.to_string());
            }
        }
    }
    out
}

fn extract_mise_tasks(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("[tasks.")
            && let Some(end) = rest.find(']')
        {
            let name = rest[..end].trim().trim_matches('"').trim_matches('\'');
            if !name.is_empty() && !name.contains('.') {
                out.push(name.to_string());
            }
        }
    }
    out
}

fn extract_makefile_targets(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in content.lines() {
        if line.is_empty()
            || line.starts_with('\t')
            || line.starts_with(' ')
            || line.starts_with('#')
            || line.starts_with('.')
        {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once(':') else {
            continue;
        };
        // Skip variable assignments like `FOO := bar` or `FOO = bar`
        if rhs.starts_with('=') || lhs.contains('=') {
            continue;
        }
        let target = lhs.trim();
        if target.is_empty() || target.contains('%') || target.contains('$') || target.contains(' ')
        {
            continue;
        }
        if target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            out.push(target.to_string());
        }
    }
    out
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
