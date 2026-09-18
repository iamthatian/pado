use anyhow::{Context, Result};
use pado::GlobalConfig;
use std::env;
use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};

/// Signals that a command should exit with a specific status code without
/// printing an additional `pado: ...` error banner (e.g. after forwarding a
/// child process status or printing a command-specific diagnostic).
#[derive(Debug, Clone, Copy)]
pub struct SilentExit(pub i32);

impl fmt::Display for SilentExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "exited with status {}", self.0)
    }
}

impl std::error::Error for SilentExit {}

/// Converts a non-zero child [`ExitStatus`] into a [`SilentExit`] error.
pub fn check_status(status: ExitStatus) -> Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(SilentExit(status.code().unwrap_or(1)).into())
    }
}

/// Resolves the project (or enclosing workspace) root from the current directory.
pub fn resolve_current_root(config: &GlobalConfig, workspace: bool) -> Result<PathBuf> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let markers = config.effective_markers();
    if workspace {
        libpado::find_workspace_root_with_markers(&cwd, &markers)
            .context("no project or workspace root found")
    } else {
        libpado::find_project_root_with_markers(&cwd, &markers).context("no project root found")
    }
}

/// Best-effort resolution of the current project root, returning `None` if outside a project.
pub fn try_current_root(config: &GlobalConfig) -> Option<PathBuf> {
    let markers = config.effective_markers();
    env::current_dir()
        .ok()
        .and_then(|cwd| libpado::find_project_root_with_markers(&cwd, &markers).ok())
}

/// Removes items whose path is strictly nested inside another item's root path,
/// avoiding duplicate operations across a workspace root and its nested subprojects.
pub fn deduplicate_nested_roots<T, F>(mut items: Vec<T>, path_of: F) -> Vec<T>
where
    F: Fn(&T) -> &std::path::Path,
{
    items.sort_by_key(|item| {
        let p = path_of(item);
        (p.components().count(), p.to_path_buf())
    });

    let mut kept: Vec<T> = Vec::with_capacity(items.len());
    for item in items {
        let p = path_of(&item);
        let is_nested = kept
            .iter()
            .any(|parent| p != path_of(parent) && p.starts_with(path_of(parent)));
        if !is_nested {
            kept.push(item);
        }
    }
    kept
}

/// Configuration for invoking `fzf` with captured stdout.
#[derive(Debug, Default)]
pub struct FzfOptions<'a> {
    pub use_env_opts: bool,
    pub delimiter: Option<&'a str>,
    pub with_nth: Option<&'a str>,
    pub query: Option<&'a str>,
    pub multi: bool,
}

/// Outcome of an interactive `fzf` invocation.
pub enum FzfOutcome {
    Selected(Vec<String>),
    Cancelled(i32),
}

/// Pipes `lines` into `fzf` and captures the selected output line(s).
pub fn run_fzf_capture(opts: &FzfOptions<'_>, lines: &[String]) -> Result<FzfOutcome> {
    let mut cmd = Command::new("fzf");

    if opts.use_env_opts
        && let Ok(extra) = env::var("PADO_FZF_OPTS")
    {
        for arg in extra.split_whitespace() {
            cmd.arg(arg);
        }
    } else {
        cmd.arg("--height=40%").arg("--reverse");
    }

    if let Some(delim) = opts.delimiter {
        cmd.arg(format!("--delimiter={delim}"));
    }
    if let Some(with_nth) = opts.with_nth {
        cmd.arg(format!("--with-nth={with_nth}"));
    }
    if let Some(query) = opts.query
        && !query.is_empty()
    {
        cmd.arg("--query").arg(query);
    }
    if opts.multi {
        cmd.arg("--multi");
    }

    let mut fzf = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("failed to spawn fzf - is it installed?")?;

    if let Some(mut stdin) = fzf.stdin.take() {
        for line in lines {
            let _ = writeln!(stdin, "{line}");
        }
    }

    let output = fzf.wait_with_output()?;
    if !output.status.success() || output.stdout.is_empty() {
        return Ok(FzfOutcome::Cancelled(output.status.code().unwrap_or(1)));
    }

    let selected = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    Ok(FzfOutcome::Selected(selected))
}

/// Pipes `lines` into `fzf` while inheriting stdout (used by `pado find`).
pub fn run_fzf_passthrough(lines: &[String]) -> Result<()> {
    let mut fzf = Command::new("fzf")
        .stdin(Stdio::piped())
        .spawn()
        .context("failed to spawn fzf - is it installed?")?;

    if let Some(mut stdin) = fzf.stdin.take() {
        for line in lines {
            let _ = writeln!(stdin, "{line}");
        }
    }

    let status = fzf.wait()?;
    check_status(status)
}
