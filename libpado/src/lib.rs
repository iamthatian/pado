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
pub mod error;
pub mod project;

pub use build::BuildSystem;
pub use error::PadoError;
pub use project::{
    PROJECT_EXTENSIONS, PROJECT_FILES, PROJECT_SUBPATHS, ProjectInfo, ProjectType, WorkspaceKind,
    contains_project_file, contains_project_file_with_markers, detect_monorepo,
    detect_project_type, detect_project_types, detect_workspace_kind, discover_projects,
    discover_projects_with_markers, find_project_root, find_project_root_with_markers,
    find_workspace_root, find_workspace_root_with_markers, get_project_info, is_project_root,
    is_project_root_with_markers, list_project_files,
};
