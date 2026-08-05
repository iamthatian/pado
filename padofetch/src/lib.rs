//! Project analytics, health inspection, and dependency reporting library.
//!
//! `padofetch` builds on [`libpado`] and adds heavyweight source-code analytics (`tokei`)
//! and structured health/dependency reports without coupling `libpado` or the `pado`
//! navigation CLI to those dependencies.

pub mod dependencies;
pub mod health;
pub mod stats;

pub use dependencies::{
    DependencyReport, DependencySection, DependencySource, inspect_dependencies,
    inspect_dependencies_with_entries,
};
pub use health::{
    HealthCheck, HealthReport, HealthStatus, check_health, check_health_with_entries,
};
pub use stats::{LanguageStats, ProjectStats, get_language_stats};
