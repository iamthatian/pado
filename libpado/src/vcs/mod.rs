//! Version control detection and cost-separated repository introspection.
//!
//! Marker-based VCS detection (`detect`, `detect_from_entries`, `find_vcs_root`) is always
//! available and performs zero subprocesses or repository opens, keeping project discovery fast.
//!
//! Introspection operations are separated by cost:
//! - [`inspect_metadata`] / [`inspect_metadata_for`]: low-cost HEAD revision, timestamp, remote URL.
//! - [`inspect_status`] / [`inspect_status_for`]: variable/high-cost tracked dirty and optional untracked checks.
//! - [`inspect_history`] / [`inspect_history_for`]: high-cost commit count and contributor traversal.
//!
//! Git introspection uses `gitoxide` (`gix`) when compiled with the `vcs-git` crate feature.
//! Other VCS backends use their official CLI interfaces without reverse-engineering storage formats.

use std::path::{Path, PathBuf};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::error::PadoError;
use crate::project::RootEntries;

pub(crate) mod command;
pub(crate) mod fossil;
#[cfg(feature = "vcs-git")]
pub(crate) mod git;
pub(crate) mod hg;
pub(crate) mod jj;
pub(crate) mod sl;
pub(crate) mod svn;

/// Version control systems with first-class detection and introspection dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Vcs {
    Git,
    Jujutsu,
    Mercurial,
    Sapling,
    Fossil,
    Subversion,
}

impl Vcs {
    /// Stable lowercase identifier suitable for CLI/JSON output.
    pub fn as_str(&self) -> &'static str {
        match self {
            Vcs::Git => "git",
            Vcs::Jujutsu => "jujutsu",
            Vcs::Mercurial => "mercurial",
            Vcs::Sapling => "sapling",
            Vcs::Fossil => "fossil",
            Vcs::Subversion => "subversion",
        }
    }

    /// Human-readable display label (e.g. `"Git"`, `"Jujutsu"`).
    pub fn display_name(&self) -> &'static str {
        match self {
            Vcs::Git => "Git",
            Vcs::Jujutsu => "Jujutsu",
            Vcs::Mercurial => "Mercurial",
            Vcs::Sapling => "Sapling",
            Vcs::Fossil => "Fossil",
            Vcs::Subversion => "Subversion",
        }
    }

    /// Filesystem root markers associated with this VCS.
    pub fn markers(&self) -> &'static [&'static str] {
        match self {
            Vcs::Git => &[".git"],
            Vcs::Jujutsu => &[".jj"],
            Vcs::Mercurial => &[".hg"],
            Vcs::Sapling => &[".sl"],
            Vcs::Fossil => &[".fslckout", "_FOSSIL_"],
            Vcs::Subversion => &[".svn", "_svn"],
        }
    }
}

/// Additional marker-only VCS root indicators recognized as workspace boundaries.
const OTHER_VCS_ROOT_MARKERS: &[&str] = &[
    ".pijul",
    ".bzr",
    "_darcs",
    ".plastic",
    ".got",
    ".p4config",
    ".diversion",
    ".osc",
    ".citc",
    "_MTN",
    ".bk",
    "$tf",
    ".tfvc",
];

/// VCS-specific current revision identity.
///
/// Semantics differ across VCSs (for instance, Jujutsu has a working-copy change ID and zero or
/// more bookmarks rather than a single active branch), so each backend preserves its native model.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "vcs", rename_all = "lowercase"))]
pub enum Revision {
    Git {
        branch: Option<String>,
        commit: Option<String>,
        detached: bool,
    },
    Jujutsu {
        change_id: String,
        commit_id: String,
        bookmarks: Vec<String>,
    },
    Mercurial {
        branch: String,
        commit: String,
        bookmarks: Vec<String>,
    },
    Sapling {
        commit: String,
        bookmarks: Vec<String>,
    },
    Fossil {
        branch: String,
        commit: String,
    },
    Subversion {
        revision: String,
        branch: Option<String>,
    },
}

impl Revision {
    /// Formats a compact human-readable label using the VCS's own terminology.
    pub fn summary(&self) -> String {
        match self {
            Revision::Git {
                branch,
                commit,
                detached,
            } => match (branch, commit, detached) {
                (Some(br), Some(sha), false) => format!("{br} ({sha})"),
                (Some(br), None, false) => format!("{br} (unborn)"),
                (None, Some(sha), true) => format!("detached@{sha}"),
                (Some(br), _, _) => br.clone(),
                (None, Some(sha), false) => sha.clone(),
                (None, None, _) => "unborn".to_string(),
            },
            Revision::Jujutsu {
                change_id,
                bookmarks,
                ..
            } => {
                if bookmarks.is_empty() {
                    change_id.clone()
                } else {
                    format!("{change_id} ({})", bookmarks.join(", "))
                }
            }
            Revision::Mercurial {
                branch,
                commit,
                bookmarks,
            } => {
                if bookmarks.is_empty() {
                    format!("{branch} ({commit})")
                } else {
                    format!("{branch} [{}] ({commit})", bookmarks.join(", "))
                }
            }
            Revision::Sapling { commit, bookmarks } => {
                if bookmarks.is_empty() {
                    commit.clone()
                } else {
                    format!("{} ({commit})", bookmarks.join(", "))
                }
            }
            Revision::Fossil { branch, commit } => format!("{branch} ({commit})"),
            Revision::Subversion { revision, branch } => match branch {
                Some(b) => format!("{b}@r{revision}"),
                None => format!("r{revision}"),
            },
        }
    }
}

/// Low-cost VCS metadata (no commit-graph walk, no working-tree scan).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct VcsMetadata {
    pub vcs: Vcs,
    pub revision: Option<Revision>,
    pub head_timestamp: Option<i64>,
    pub remote_url: Option<String>,
}

/// Controls how expensive working-tree status inspection is allowed to be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusOptions {
    /// Also scan the working tree for untracked files (potentially expensive on large trees).
    pub include_untracked: bool,
}

/// Explicit working-tree dirty status distinguishing tracked changes from untracked files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct DirtyStatus {
    /// Whether tracked files have staged or unstaged modifications.
    pub tracked_dirty: bool,
    /// Whether untracked files exist (`None` when untracked scanning was not requested or unsupported).
    pub has_untracked: Option<bool>,
}

impl DirtyStatus {
    /// Returns `true` if either tracked changes or (when checked) untracked files are present.
    pub fn is_dirty(&self) -> bool {
        self.tracked_dirty || self.has_untracked.unwrap_or(false)
    }
}

/// Commit author statistics returned by opt-in history traversal.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Contributor {
    pub name: String,
    pub email: String,
    pub commits: usize,
}

/// High-cost commit-graph statistics (commit count and contributor breakdown).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct HistoryStats {
    pub total_commits: usize,
    pub contributors: Vec<Contributor>,
}

/// Detects the primary VCS from pre-scanned directory entries without touching disk.
///
/// For colocated repositories at the same root, `.jj` takes precedence over `.git`
/// (and `.sl` over `.git`).
pub fn detect_from_entries(entries: &RootEntries) -> Option<Vcs> {
    if entries.contains(".jj") {
        return Some(Vcs::Jujutsu);
    }
    if entries.contains(".sl") {
        return Some(Vcs::Sapling);
    }
    if entries.contains(".git") {
        return Some(Vcs::Git);
    }
    if entries.contains(".hg") {
        return Some(Vcs::Mercurial);
    }
    if entries.contains(".fslckout") || entries.contains("_FOSSIL_") {
        return Some(Vcs::Fossil);
    }
    if entries.contains(".svn") || entries.contains("_svn") {
        return Some(Vcs::Subversion);
    }
    None
}

/// Returns `true` if `entries` contains any known VCS root marker (including marker-only VCSs
/// such as Pijul, Plastic SCM, Perforce, Got, etc.).
pub fn has_any_vcs_marker(entries: &RootEntries) -> bool {
    detect_from_entries(entries).is_some() || entries.contains_any(OTHER_VCS_ROOT_MARKERS)
}

/// Detects the VCS marker present directly in `dir` (does not walk parent directories).
pub fn detect(dir: &Path) -> Option<Vcs> {
    let entries = RootEntries::scan(dir).ok()?;
    detect_from_entries(&entries)
}

/// Walks ancestors starting at `start` and returns the nearest enclosing VCS root and its kind.
pub fn find_vcs_root(start: &Path) -> Option<(PathBuf, Vcs)> {
    for ancestor in start.ancestors() {
        if let Ok(entries) = RootEntries::scan(ancestor)
            && let Some(vcs) = detect_from_entries(&entries)
        {
            return Some((ancestor.to_path_buf(), vcs));
        }
    }
    None
}

/// Performs low-cost VCS metadata introspection for a detected VCS root.
///
/// Walks ancestors to find the nearest VCS root if `path` is inside a subdirectory.
pub fn inspect_metadata(path: &Path) -> Result<Option<VcsMetadata>, PadoError> {
    let Some((root, vcs)) = find_vcs_root(path) else {
        return Ok(None);
    };
    inspect_metadata_for(&root, vcs)
}

/// Performs low-cost VCS metadata introspection for a known `(root, vcs)` pair.
pub fn inspect_metadata_for(root: &Path, vcs: Vcs) -> Result<Option<VcsMetadata>, PadoError> {
    match vcs {
        Vcs::Git => {
            #[cfg(feature = "vcs-git")]
            {
                git::inspect_metadata(root)
            }
            #[cfg(not(feature = "vcs-git"))]
            {
                let _ = root;
                Ok(Some(VcsMetadata {
                    vcs: Vcs::Git,
                    revision: None,
                    head_timestamp: None,
                    remote_url: None,
                }))
            }
        }
        Vcs::Jujutsu => jj::inspect_metadata(root),
        Vcs::Mercurial => hg::inspect_metadata(root),
        Vcs::Sapling => sl::inspect_metadata(root),
        Vcs::Fossil => fossil::inspect_metadata(root),
        Vcs::Subversion => svn::inspect_metadata(root),
    }
}

/// Performs opt-in working-tree dirty status inspection.
pub fn inspect_status(path: &Path, opts: StatusOptions) -> Result<Option<DirtyStatus>, PadoError> {
    let Some((root, vcs)) = find_vcs_root(path) else {
        return Ok(None);
    };
    inspect_status_for(&root, vcs, opts)
}

/// Performs opt-in working-tree dirty status inspection for a known `(root, vcs)` pair.
pub fn inspect_status_for(
    root: &Path,
    vcs: Vcs,
    opts: StatusOptions,
) -> Result<Option<DirtyStatus>, PadoError> {
    match vcs {
        Vcs::Git => {
            #[cfg(feature = "vcs-git")]
            {
                git::inspect_status(root, opts)
            }
            #[cfg(not(feature = "vcs-git"))]
            {
                let _ = (root, opts);
                Ok(None)
            }
        }
        Vcs::Jujutsu => jj::inspect_status(root, opts),
        Vcs::Mercurial => hg::inspect_status(root, opts),
        Vcs::Sapling => sl::inspect_status(root, opts),
        Vcs::Fossil => fossil::inspect_status(root, opts),
        Vcs::Subversion => svn::inspect_status(root, opts),
    }
}

/// Performs opt-in commit-graph history traversal (high cost on large repositories).
pub fn inspect_history(path: &Path) -> Result<Option<HistoryStats>, PadoError> {
    let Some((root, vcs)) = find_vcs_root(path) else {
        return Ok(None);
    };
    inspect_history_for(&root, vcs)
}

/// Performs opt-in commit-graph history traversal for a known `(root, vcs)` pair.
pub fn inspect_history_for(root: &Path, vcs: Vcs) -> Result<Option<HistoryStats>, PadoError> {
    match vcs {
        Vcs::Git => {
            #[cfg(feature = "vcs-git")]
            {
                git::inspect_history(root)
            }
            #[cfg(not(feature = "vcs-git"))]
            {
                let _ = root;
                Ok(None)
            }
        }
        Vcs::Jujutsu => jj::inspect_history(root),
        Vcs::Mercurial => hg::inspect_history(root),
        Vcs::Sapling => sl::inspect_history(root),
        Vcs::Fossil => fossil::inspect_history(root),
        Vcs::Subversion => svn::inspect_history(root),
    }
}
