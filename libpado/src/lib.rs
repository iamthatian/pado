//! Fast, zero-allocation project root detection, ecosystem identification, and build-system discovery.
//!
//! # Examples
//!
//! Detect a project root and its build system from a nested subdirectory:
//! ```
//! use libpado::{BuildSystem, ProjectType, detect_project_types, find_project_root};
//! use std::fs;
//!
//! let tmp = tempfile::tempdir().unwrap();
//! let root = tmp.path().join("demo");
//! let nested = root.join("src").join("nested");
//! fs::create_dir_all(&nested).unwrap();
//! fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
//!
//! let found = find_project_root(&nested).unwrap();
//! assert_eq!(found, root);
//! assert!(detect_project_types(&found).contains(&ProjectType::Rust));
//! assert_eq!(BuildSystem::detect(&found), BuildSystem::Cargo);
//! ```
//!
//! Discover projects using custom workspace markers:
//! ```
//! use libpado::discover_projects_with_markers;
//! use std::fs;
//!
//! let tmp = tempfile::tempdir().unwrap();
//! let proj = tmp.path().join("custom-app");
//! fs::create_dir(&proj).unwrap();
//! fs::write(proj.join(".workspace-root"), "").unwrap();
//!
//! let markers = vec![".workspace-root".to_string()];
//! let discovered = discover_projects_with_markers(tmp.path(), 2, &markers).unwrap();
//! assert_eq!(discovered, vec![proj]);
//! ```

pub mod build;
pub mod command;
#[cfg(feature = "config")]
pub mod config;
pub mod error;
pub mod exclude;
pub mod index;
#[cfg(feature = "inspection")]
pub mod inspection;
pub mod project;
#[cfg(feature = "registry")]
pub mod registry;
pub mod search;
pub mod vcs;

pub use build::BuildSystem;
pub use command::{
    CommandAction, CommandOrigin, CommandSpec, Invocation, discover_tasks, resolve_builtin_command,
    resolve_builtin_command_for,
};
#[cfg(feature = "config")]
pub use command::{
    list_commands, list_commands_with_registry, resolve_command, resolve_command_full,
    resolve_command_with_config,
};
#[cfg(feature = "config")]
pub use config::ProjectConfig;
pub use error::PadoError;
pub use exclude::{
    COMMON_IGNORED_DIRS, ExcludeMatcher, expand_tilde, expand_tilde_with_home, is_excluded,
};
pub use index::list_project_files;
pub use project::{
    BUILTIN_DETECTORS, CustomProjectTypeRule, DetectionEvidence, DetectionResult, DetectorCategory,
    DetectorCommand, DetectorDefinition, DetectorId, DetectorRegistry, DetectorSource,
    MAX_MANIFEST_BYTES, ManifestCache, ManifestPredicate, MatchHit, MatchRule, ProjectInfo,
    ProjectRoots, ProjectType, RootEntries, StaticDetectorDef, StaticManifestPredicate,
    WorkspaceKind, WorkspaceLayout, WorkspaceMember, collect_effective_markers,
    contains_project_file, contains_project_file_with_markers, default_project_markers,
    detect_monorepo, detect_project, detect_project_type, detect_project_type_names,
    detect_project_types, detect_project_types_from_entries, detect_workspace_kind,
    detect_workspace_kind_from_entries, discover_projects, discover_projects_with_markers,
    discover_subprojects, evaluate_manifest_predicate, evaluate_match_rule, find_project_root,
    find_project_root_with_markers, find_workspace_root, find_workspace_root_with_markers,
    get_project_info, inspect_project, inspect_project_root, inspect_project_root_with_entries,
    inspect_workspace, is_project_root, is_project_root_with_markers, json_has_key_path,
    matches_markers, resolve_declared_members, resolve_nearest_package,
    resolve_nearest_package_with_markers, resolve_roots, resolve_roots_with_markers,
    toml_has_key_path, toml_key_equals, validate_detector_definitions, validate_detector_id,
    validate_project_type_rules, yaml_has_top_level_key,
};
#[cfg(feature = "persistence-json")]
pub use registry::JsonProjectStore;
#[cfg(feature = "registry")]
pub use registry::{
    InMemoryProjectStore, LogicalProjectView, ProjectFilter, ProjectId, ProjectMetadata,
    ProjectRegistry, ProjectStore, QueryMatch, QueryOptions, SortOrder, TrackedProject,
    query_projects,
};
pub use search::{
    DEFAULT_TODO_KEYWORDS, DEFAULT_TODO_PATTERN, ResolvedSearchPreset, SearchConfig,
    SearchPresetConfig, builtin_search_preset, escape_regex_literal, extract_matched_keyword,
    resolve_search_preset,
};
pub use vcs::{
    CheckState, CheckoutRole, Contributor, DirtyStatus, DiscoveredWorktree, GitWorktreeInfo,
    HistoryStats, Revision, StatusOptions, UpstreamDivergence, Vcs, VcsMetadata, VcsStatusOptions,
    VcsStatusReport, discover_git_worktrees, inspect_git_worktree, inspect_vcs_status,
    inspect_vcs_status_for,
};
