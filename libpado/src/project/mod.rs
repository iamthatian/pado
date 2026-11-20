//! Project detection, discovery, and metadata inspection.

pub mod detection;
pub mod discovery;
pub mod markers;
pub mod metadata;
pub mod predicates;
pub mod registry;
pub mod rules;
pub mod workspace;

pub use crate::index::list_project_files;
pub use detection::{
    ProjectType, RootEntries, WorkspaceKind, contains_project_file,
    contains_project_file_with_markers, detect_monorepo, detect_project_type, detect_project_types,
    detect_project_types_from_entries, detect_workspace_kind, detect_workspace_kind_from_entries,
    find_project_root, find_project_root_with_markers, find_workspace_root,
    find_workspace_root_with_markers, is_project_root, is_project_root_with_markers,
};
pub use discovery::{discover_projects, discover_projects_with_markers, discover_subprojects};
pub use markers::default_project_markers;
pub use metadata::{
    ProjectInfo, get_project_info, inspect_project, inspect_project_root,
    inspect_project_root_with_entries,
};
pub use predicates::{
    MAX_MANIFEST_BYTES, ManifestCache, ManifestPredicate, MatchHit, MatchRule,
    StaticManifestPredicate, evaluate_manifest_predicate, evaluate_match_rule, json_has_key_path,
    toml_has_key_path, toml_key_equals, yaml_has_top_level_key,
};
pub use registry::{
    BUILTIN_DETECTORS, DetectionEvidence, DetectionResult, DetectorCategory, DetectorCommand,
    DetectorDefinition, DetectorId, DetectorRegistry, DetectorSource, StaticDetectorDef,
    detect_project, validate_detector_definitions, validate_detector_id,
};
pub use rules::{
    CustomProjectTypeRule, collect_effective_markers, detect_project_type_names, matches_markers,
    validate_project_type_rules,
};
pub use workspace::{
    ProjectRoots, WorkspaceLayout, WorkspaceMember, inspect_workspace, resolve_declared_members,
    resolve_nearest_package, resolve_nearest_package_with_markers, resolve_roots,
    resolve_roots_with_markers,
};
