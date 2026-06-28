//! Full project metadata inspection combining detection, discovery, and file counting.

use super::detection::{
    ProjectType, RootEntries, WorkspaceKind, detect_project_types_from_entries,
    detect_workspace_kind_from_entries, find_project_root,
};
use super::discovery::discover_subprojects;
use crate::error::PadoError;
use crate::index::list_project_files;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ProjectInfo {
    pub root: PathBuf,
    pub project_types: Vec<ProjectType>,
    pub vcs: Option<crate::vcs::Vcs>,
    pub file_count: usize,
    pub monorepo: bool,
    pub workspace_kind: Option<WorkspaceKind>,
    pub subprojects: Vec<PathBuf>,
}

/// Performs full, recursive inspection of a project starting at `start`.
///
/// This walks the repository tree to count files and (for workspaces) discover subprojects.
/// Callers that only need the project root or types should use [`find_project_root`] and
/// [`crate::detect_project_types`] instead.
pub fn inspect_project(start: &Path) -> Result<ProjectInfo, PadoError> {
    let root = find_project_root(start)?;
    inspect_project_root(&root)
}

/// Performs full, recursive inspection of an already-resolved project `root`.
pub fn inspect_project_root(root: &Path) -> Result<ProjectInfo, PadoError> {
    let entries = RootEntries::scan(root).map_err(PadoError::Io)?;
    inspect_project_root_with_entries(root, &entries)
}

/// Performs full, recursive inspection of `root` using an already-scanned [`RootEntries`].
pub fn inspect_project_root_with_entries(
    root: &Path,
    entries: &RootEntries,
) -> Result<ProjectInfo, PadoError> {
    let project_types = detect_project_types_from_entries(root, entries);
    let vcs = crate::vcs::detect_from_entries(entries);
    let workspace_kind = detect_workspace_kind_from_entries(root, entries);
    let monorepo = workspace_kind.is_some();
    let subprojects = if monorepo {
        discover_subprojects(root, 3)
    } else {
        Vec::new()
    };

    let files = list_project_files(root, None)?;
    let file_count = files.len();

    Ok(ProjectInfo {
        root: root.to_path_buf(),
        project_types,
        vcs,
        file_count,
        monorepo,
        workspace_kind,
        subprojects,
    })
}

/// Backward-compatible alias for [`inspect_project`].
///
/// Prefer [`find_project_root`] + [`crate::detect_project_types`] when file counts and subproject
/// discovery are not needed.
pub fn get_project_info(start: &Path) -> Result<ProjectInfo, PadoError> {
    inspect_project(start)
}
