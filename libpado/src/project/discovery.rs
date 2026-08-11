//! Recursive project and subproject discovery.

use super::detection::{contains_project_file, is_project_root_with_markers};
use super::markers::DISCOVERY_IGNORED_DIRS;
use super::workspace::inspect_workspace;
use crate::error::PadoError;
use ignore::WalkBuilder;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub fn discover_subprojects(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    scan_projects(root, max_depth, false, |p| {
        contains_project_file(p).unwrap_or(false)
    })
    .unwrap_or_default()
}

pub fn discover_projects(search_path: &Path, max_depth: usize) -> Result<Vec<PathBuf>, PadoError> {
    discover_projects_with_markers(search_path, max_depth, &[])
}

/// Discovers project roots under `search_path` up to `max_depth`, including custom markers.
///
/// Declared workspace members of an already-discovered workspace root are deduplicated
/// unless they are independent nested VCS repositories/submodules.
pub fn discover_projects_with_markers(
    search_path: &Path,
    max_depth: usize,
    additional_markers: &[String],
) -> Result<Vec<PathBuf>, PadoError> {
    scan_projects(search_path, max_depth, true, |p| {
        is_project_root_with_markers(p, additional_markers)
    })
}

fn scan_projects<F>(
    root: &Path,
    max_depth: usize,
    dedup_workspace_members: bool,
    mut predicate: F,
) -> Result<Vec<PathBuf>, PadoError>
where
    F: FnMut(&Path) -> bool,
{
    let mut found = Vec::new();
    let mut visited = HashSet::new();
    let mut skipped_members = HashSet::new();

    let walker = WalkBuilder::new(root)
        .hidden(true)
        .ignore(true)
        .git_ignore(true)
        .max_depth(Some(max_depth))
        .filter_entry(|entry| {
            entry.depth() == 0
                || entry
                    .file_name()
                    .to_str()
                    .map(|name| !DISCOVERY_IGNORED_DIRS.contains(&name))
                    .unwrap_or(true)
        })
        .build();

    for result in walker {
        let entry =
            result.map_err(|e| std::io::Error::other(format!("walking project tree: {}", e)))?;
        let path = entry.path();

        if path == root {
            continue;
        }

        if path.is_dir() && predicate(path) {
            if dedup_workspace_members
                && skipped_members.contains(path)
                && crate::vcs::detect(path).is_none()
            {
                continue;
            }
            if visited.insert(path.to_path_buf()) {
                if dedup_workspace_members
                    && let Some(layout) = inspect_workspace(path)
                {
                    for member in layout.declared_members {
                        skipped_members.insert(member.path);
                    }
                }
                found.push(path.to_path_buf());
            }
        }
    }

    Ok(found)
}
