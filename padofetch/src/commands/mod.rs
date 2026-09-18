use std::fmt;

pub mod deps;
pub mod health;
pub mod info;
pub mod outdated;
pub mod status;

pub use deps::run_deps;
pub use health::run_health;
pub use info::{InfoOptions, run_info};
pub use outdated::run_outdated;
pub use status::{StatusCliOptions, run_status};

/// Signals that a command should terminate with a specific process exit code
/// without printing an additional error banner (e.g. after forwarding a child status).
#[derive(Debug, Clone, Copy)]
pub struct SilentExit(pub i32);

impl fmt::Display for SilentExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "exited with status {}", self.0)
    }
}

impl std::error::Error for SilentExit {}
