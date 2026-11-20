//! Workspace manifest parsing, member resolution, and multi-root separation.
//!
//! Distinguishes three distinct boundaries for any file or directory:
//! - `package_root`: the nearest enclosing project/package root.
//! - `workspace_root`: the enclosing workspace/monorepo root (if any).
//! - `repo_root`: the nearest enclosing VCS repository root (if any).
//!
//! Also distinguishes explicitly declared workspace members (from `Cargo.toml`,
//! `package.json`, `pnpm-workspace.yaml`, or `.pado.toml`) from heuristic nested projects.

use super::detection::{
    RootEntries, WorkspaceKind, detect_workspace_kind_from_entries, find_project_root_with_markers,
};
use super::discovery::discover_subprojects;
use super::markers::DISCOVERY_IGNORED_DIRS;
use crate::error::PadoError;
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Separate project, workspace, and VCS repository roots resolved for a path.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ProjectRoots {
    /// Nearest enclosing package/project root containing the starting path.
    pub package_root: Option<PathBuf>,
    /// Enclosing workspace/monorepo root, if the path is inside a workspace.
    pub workspace_root: Option<PathBuf>,
    /// Nearest enclosing VCS repository root, if any.
    pub repo_root: Option<PathBuf>,
    /// Workspace kind detected at `workspace_root`, if any.
    pub workspace_kind: Option<WorkspaceKind>,
}

/// An explicitly declared member of a workspace.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorkspaceMember {
    pub path: PathBuf,
    pub name: String,
}

/// Structured workspace layout distinguishing declared members from nested projects.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorkspaceLayout {
    pub root: PathBuf,
    pub kind: WorkspaceKind,
    /// Members explicitly declared by workspace manifests or `.pado.toml`.
    pub declared_members: Vec<WorkspaceMember>,
    /// Heuristic nested projects under `root` that are not declared workspace members.
    pub nested_projects: Vec<PathBuf>,
}

/// Resolves the nearest package root containing `path` (which may be a file or directory).
pub fn resolve_nearest_package(path: &Path) -> Result<PathBuf, PadoError> {
    resolve_nearest_package_with_markers(path, &[])
}

/// Resolves the nearest package root containing `path`, including custom markers.
pub fn resolve_nearest_package_with_markers(
    path: &Path,
    additional_markers: &[String],
) -> Result<PathBuf, PadoError> {
    let start_dir = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    find_project_root_with_markers(start_dir, additional_markers)
}

/// Resolves `package_root`, `workspace_root`, and `repo_root` separately for `path`
/// (which may be either a file or a directory).
pub fn resolve_roots(path: &Path) -> Result<ProjectRoots, PadoError> {
    resolve_roots_with_markers(path, &[])
}

/// Resolves `package_root`, `workspace_root`, and `repo_root` separately, honoring custom markers.
pub fn resolve_roots_with_markers(
    path: &Path,
    additional_markers: &[String],
) -> Result<ProjectRoots, PadoError> {
    let start_dir = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };

    let package_root = find_project_root_with_markers(start_dir, additional_markers).ok();
    let repo_root = crate::vcs::find_vcs_root(start_dir).map(|(r, _)| r);

    let mut workspace_root: Option<PathBuf> = None;
    let mut workspace_kind: Option<WorkspaceKind> = None;

    for ancestor in start_dir.ancestors() {
        if let Ok(entries) = RootEntries::scan(ancestor) {
            if let Some(kind) = detect_effective_workspace_kind(ancestor, &entries) {
                workspace_root = Some(ancestor.to_path_buf());
                workspace_kind = Some(kind);
            }
            if crate::vcs::has_any_vcs_marker(&entries) {
                break;
            }
        }
    }

    if package_root.is_none() && workspace_root.is_none() && repo_root.is_none() {
        return Err(PadoError::NoProjectRoot(path.to_path_buf()));
    }

    Ok(ProjectRoots {
        package_root,
        workspace_root,
        repo_root,
        workspace_kind,
    })
}

fn detect_effective_workspace_kind(root: &Path, entries: &RootEntries) -> Option<WorkspaceKind> {
    #[cfg(feature = "config")]
    if entries.contains(".pado.toml")
        && let Ok(Some(cfg)) = crate::config::ProjectConfig::load(root)
    {
        if cfg.workspace == Some(false) {
            return None;
        }
        if cfg.workspace == Some(true) || !cfg.workspace_members.is_empty() {
            return detect_workspace_kind_from_entries(root, entries)
                .or(Some(WorkspaceKind::VcsMonorepo));
        }
    }

    detect_workspace_kind_from_entries(root, entries)
}

/// Inspects a workspace root and returns its declared members alongside any undeclared nested projects.
///
/// Returns `None` if `root` is not a workspace.
pub fn inspect_workspace(root: &Path) -> Option<WorkspaceLayout> {
    let entries = RootEntries::scan(root).ok()?;
    let kind = detect_effective_workspace_kind(root, &entries)?;

    let declared_paths = resolve_declared_members(root, kind, &entries);
    let declared_set: BTreeSet<PathBuf> = declared_paths.iter().cloned().collect();

    let declared_members: Vec<WorkspaceMember> = declared_paths
        .into_iter()
        .map(|p| {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string();
            WorkspaceMember { path: p, name }
        })
        .collect();

    let mut nested_projects: Vec<PathBuf> = discover_subprojects(root, 3)
        .into_iter()
        .filter(|p| !declared_set.contains(p))
        .collect();
    nested_projects.sort();
    nested_projects.dedup();

    Some(WorkspaceLayout {
        root: root.to_path_buf(),
        kind,
        declared_members,
        nested_projects,
    })
}

/// Resolves declared workspace member directories for supported manifest formats and `.pado.toml`.
pub fn resolve_declared_members(
    root: &Path,
    kind: WorkspaceKind,
    entries: &RootEntries,
) -> Vec<PathBuf> {
    // 1. Explicit `.pado.toml` workspace member configuration takes precedence.
    #[cfg(feature = "config")]
    if entries.contains(".pado.toml")
        && let Ok(Some(cfg)) = crate::config::ProjectConfig::load(root)
        && !cfg.workspace_members.is_empty()
    {
        return expand_member_globs(root, &cfg.workspace_members, &cfg.workspace_exclude, None);
    }

    match kind {
        WorkspaceKind::Cargo => parse_cargo_workspace_members(root),
        WorkspaceKind::Pnpm => parse_pnpm_workspace_members(root),
        WorkspaceKind::NpmYarn
        | WorkspaceKind::Turbo
        | WorkspaceKind::Nx
        | WorkspaceKind::Lerna => {
            if entries.contains("pnpm-workspace.yaml") {
                parse_pnpm_workspace_members(root)
            } else {
                parse_package_json_workspaces(root)
            }
        }
        WorkspaceKind::Go => parse_go_work_members(root),
        WorkspaceKind::Uv => parse_uv_workspace_members(root),
        WorkspaceKind::Gradle => parse_gradle_workspace_members(root, entries),
        _ => Vec::new(),
    }
}

fn parse_go_work_members(root: &Path) -> Vec<PathBuf> {
    let Ok(contents) = fs::read_to_string(root.join("go.work")) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    let mut in_use_block = false;
    for raw in contents.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("use") && line.contains('(') {
            in_use_block = true;
            continue;
        }
        if in_use_block {
            if line.starts_with(')') {
                in_use_block = false;
                continue;
            }
            let dir = line.trim_matches('"').trim_start_matches("./");
            if !dir.is_empty() {
                dirs.push(dir.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("use ") {
            let dir = rest.trim().trim_matches('"').trim_start_matches("./");
            if !dir.is_empty() {
                dirs.push(dir.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for rel in dirs {
        let p = root.join(rel);
        if p.is_dir() {
            out.push(p);
        }
    }
    out.sort();
    out.dedup();
    out
}

fn parse_uv_workspace_members(root: &Path) -> Vec<PathBuf> {
    let Ok(contents) = fs::read_to_string(root.join("pyproject.toml")) else {
        return Vec::new();
    };
    #[cfg(feature = "config")]
    if let Ok(value) = toml::from_str::<toml::Value>(&contents)
        && let Some(ws) = value
            .get("tool")
            .and_then(|t| t.get("uv"))
            .and_then(|u| u.get("workspace"))
            .and_then(|w| w.as_table())
    {
        let includes: Vec<String> = ws
            .get("members")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let excludes: Vec<String> = ws
            .get("exclude")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if !includes.is_empty() {
            return expand_member_globs(root, &includes, &excludes, Some("pyproject.toml"));
        }
    }
    let _ = contents;
    Vec::new()
}

fn parse_gradle_workspace_members(root: &Path, entries: &RootEntries) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for file in ["settings.gradle.kts", "settings.gradle"] {
        if !entries.contains(file) {
            continue;
        }
        let Ok(contents) = fs::read_to_string(root.join(file)) else {
            continue;
        };
        for raw in contents.lines() {
            let line = raw.trim();
            if line.starts_with("//") || !line.contains("include") {
                continue;
            }
            for token in line.split(['\'', '"']).skip(1).step_by(2) {
                let rel = token.trim_start_matches(':').replace(':', "/");
                if !rel.is_empty() {
                    let candidate = root.join(rel);
                    if candidate.is_dir() {
                        out.push(candidate);
                    }
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out.sort();
    out.dedup();
    out
}

fn parse_cargo_workspace_members(root: &Path) -> Vec<PathBuf> {
    let manifest_path = root.join("Cargo.toml");
    let Ok(contents) = fs::read_to_string(&manifest_path) else {
        return Vec::new();
    };

    let (includes, excludes) = extract_cargo_workspace_patterns(&contents);
    if includes.is_empty() {
        return Vec::new();
    }

    expand_member_globs(root, &includes, &excludes, Some("Cargo.toml"))
}

fn extract_cargo_workspace_patterns(contents: &str) -> (Vec<String>, Vec<String>) {
    #[cfg(feature = "config")]
    if let Ok(value) = toml::from_str::<toml::Value>(contents)
        && let Some(ws) = value.get("workspace").and_then(|v| v.as_table())
    {
        let members = ws
            .get("members")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let exclude = ws
            .get("exclude")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        return (members, exclude);
    }

    // Minimal fallback parser when `config` feature (toml crate) is disabled.
    let mut in_workspace = false;
    let mut members = Vec::new();
    let mut exclude = Vec::new();
    let mut active_key: Option<&str> = None;

    for raw_line in contents.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_workspace = line == "[workspace]";
            active_key = None;
            continue;
        }
        if !in_workspace {
            continue;
        }

        let target_text = if let Some(rest) = line.strip_prefix("members")
            && rest.trim_start().starts_with('=')
        {
            active_key = Some("members");
            rest.trim_start().trim_start_matches('=')
        } else if let Some(rest) = line.strip_prefix("exclude")
            && rest.trim_start().starts_with('=')
        {
            active_key = Some("exclude");
            rest.trim_start().trim_start_matches('=')
        } else if active_key.is_some() {
            line
        } else {
            continue;
        };

        let extracted = extract_quoted_strings(target_text);
        match active_key {
            Some("members") => members.extend(extracted),
            Some("exclude") => exclude.extend(extracted),
            _ => {}
        }

        if target_text.contains(']') {
            active_key = None;
        }
    }

    (members, exclude)
}

fn parse_pnpm_workspace_members(root: &Path) -> Vec<PathBuf> {
    let yaml_path = root.join("pnpm-workspace.yaml");
    let Ok(contents) = fs::read_to_string(&yaml_path) else {
        return Vec::new();
    };

    let mut includes = Vec::new();
    let mut excludes = Vec::new();
    let mut in_packages = false;

    for raw_line in contents.lines() {
        let line = raw_line.split('#').next().unwrap_or("");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t', '-']) {
            in_packages = trimmed.starts_with("packages:");
            continue;
        }
        if !in_packages {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix('-') {
            let pat = unquote(item.trim());
            if pat.is_empty() {
                continue;
            }
            if let Some(excl) = pat.strip_prefix('!') {
                excludes.push(excl.to_string());
            } else {
                includes.push(pat);
            }
        }
    }

    if includes.is_empty() {
        return Vec::new();
    }
    expand_member_globs(root, &includes, &excludes, Some("package.json"))
}

fn parse_package_json_workspaces(root: &Path) -> Vec<PathBuf> {
    let pkg_path = root.join("package.json");
    let Ok(contents) = fs::read_to_string(&pkg_path) else {
        return Vec::new();
    };

    let raw_patterns = extract_package_json_workspace_patterns(&contents);
    if raw_patterns.is_empty() {
        return Vec::new();
    }

    let mut includes = Vec::new();
    let mut excludes = Vec::new();
    for pat in raw_patterns {
        if let Some(excl) = pat.strip_prefix('!') {
            excludes.push(excl.to_string());
        } else {
            includes.push(pat);
        }
    }

    expand_member_globs(root, &includes, &excludes, Some("package.json"))
}

fn extract_package_json_workspace_patterns(contents: &str) -> Vec<String> {
    #[cfg(feature = "persistence-json")]
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(contents)
        && let Some(ws) = value.get("workspaces")
    {
        if let Some(arr) = ws.as_array() {
            return arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
        }
        if let Some(arr) = ws.get("packages").and_then(|v| v.as_array()) {
            return arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
        }
    }

    // Lightweight fallback when `serde_json` is not compiled in.
    let Some(ws_idx) = contents.find("\"workspaces\"") else {
        return Vec::new();
    };
    let rest = &contents[ws_idx + "\"workspaces\"".len()..];
    let Some(bracket_start) = rest.find('[') else {
        return Vec::new();
    };
    let after = &rest[bracket_start + 1..];
    let Some(bracket_end) = after.find(']') else {
        return Vec::new();
    };
    extract_quoted_strings(&after[..bracket_end])
}

fn extract_quoted_strings(s: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let mut buf = String::new();
            let mut escaped = false;
            for inner in chars.by_ref() {
                if escaped {
                    buf.push(inner);
                    escaped = false;
                } else if inner == '\\' && quote == '"' {
                    escaped = true;
                } else if inner == quote {
                    break;
                } else {
                    buf.push(inner);
                }
            }
            if !buf.is_empty() {
                results.push(buf);
            }
        }
    }
    results
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn build_globset(patterns: &[String]) -> Option<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    let mut added = false;
    for pat in patterns {
        let normalized = pat.trim().trim_start_matches("./").trim_end_matches('/');
        if normalized.is_empty() {
            continue;
        }
        if let Ok(glob) = Glob::new(normalized) {
            builder.add(glob);
            added = true;
        }
    }
    if !added {
        return None;
    }
    builder.build().ok()
}

fn expand_member_globs(
    root: &Path,
    includes: &[String],
    excludes: &[String],
    required_manifest: Option<&str>,
) -> Vec<PathBuf> {
    let exclude_set = build_globset(excludes);
    let mut members = BTreeSet::new();

    // First handle exact non-glob paths directly (fast path, also handles deep paths).
    let mut glob_patterns = Vec::new();
    for pat in includes {
        let norm = pat.trim().trim_start_matches("./").trim_end_matches('/');
        if norm.is_empty() {
            continue;
        }
        if norm.contains(['*', '?', '[', '{']) {
            glob_patterns.push(norm.to_string());
        } else {
            if let Some(ref excl) = exclude_set
                && excl.is_match(norm)
            {
                continue;
            }
            let candidate = root.join(norm);
            if candidate.is_dir()
                && required_manifest
                    .map(|m| candidate.join(m).is_file())
                    .unwrap_or(true)
            {
                members.insert(candidate);
            }
        }
    }

    if let Some(include_set) = build_globset(&glob_patterns) {
        let max_depth = glob_patterns
            .iter()
            .map(|p| {
                if p.contains("**") {
                    6
                } else {
                    p.split('/').count()
                }
            })
            .max()
            .unwrap_or(3);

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

        for entry in walker.flatten() {
            let path = entry.path();
            if path == root || !path.is_dir() {
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel_str = rel.to_string_lossy().replace('\\', "/");

            if let Some(ref excl) = exclude_set
                && excl.is_match(&rel_str)
            {
                continue;
            }

            if include_set.is_match(&rel_str)
                && required_manifest
                    .map(|m| path.join(m).is_file())
                    .unwrap_or(true)
            {
                members.insert(path.to_path_buf());
            }
        }
    }

    members.into_iter().collect()
}
