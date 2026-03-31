use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};

/// Result of running an external VCS CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommandOutcome {
    /// The binary was executed and exited with status 0; contains UTF-8 stdout.
    Stdout(String),
    /// The binary was not found on `PATH` (graceful degradation).
    NotInstalled,
    /// The binary exited with a non-zero status.
    Failed { code: Option<i32>, stderr: String },
}

/// Runs `program` with `args` in `cwd`, capturing stdout and stderr without inheriting stdin.
pub(crate) fn run_command(program: &str, args: &[&str], cwd: &Path) -> CommandOutcome {
    let output = match Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(out) => out,
        Err(err) if err.kind() == ErrorKind::NotFound => return CommandOutcome::NotInstalled,
        Err(err) => {
            return CommandOutcome::Failed {
                code: None,
                stderr: err.to_string(),
            };
        }
    };

    if output.status.success() {
        CommandOutcome::Stdout(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        CommandOutcome::Failed {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

/// Convenience helper returning `Some(stdout)` only when the command succeeds.
pub(crate) fn run_command_stdout(program: &str, args: &[&str], cwd: &Path) -> Option<String> {
    match run_command(program, args, cwd) {
        CommandOutcome::Stdout(s) => Some(s),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => None,
    }
}
