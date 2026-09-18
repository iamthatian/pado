//! Git worktree discovery using actual Git metadata (`.git` directory/file, `commondir`, `worktrees/`).
//!
//! Performs zero subprocesses and works without requiring the optional `vcs-git` crate feature.

use std::fs;
use std::path::{Path, PathBuf};

/// Role of a physical checkout within a logical project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum CheckoutRole {
    /// Primary repository checkout (contains the `.git` directory).
    Main,
    /// Secondary linked Git worktree (contains a `.git` file pointing into `.git/worktrees/<name>`).
    LinkedWorktree,
    /// Independent clone explicitly associated with a logical project.
    IndependentClone,
}

impl CheckoutRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            CheckoutRole::Main => "main",
            CheckoutRole::LinkedWorktree => "linked-worktree",
            CheckoutRole::IndependentClone => "independent-clone",
        }
    }
}

/// Git worktree identity metadata inspected from a checkout's `.git` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GitWorktreeInfo {
    /// Canonical path to the shared common Git directory (e.g. `/repo/.git`).
    pub common_dir: PathBuf,
    /// Canonical path to the main checkout (parent of `common_dir` for non-bare repos).
    pub main_worktree: Option<PathBuf>,
    /// Canonical (or given) path of the checkout inspected.
    pub checkout_path: PathBuf,
    /// Role of this checkout (`Main` vs `LinkedWorktree`).
    pub role: CheckoutRole,
    /// Worktree name under `<common_dir>/worktrees/<name>` if this is a linked worktree.
    pub worktree_name: Option<String>,
}

impl GitWorktreeInfo {
    /// Stable logical group key shared by the main checkout and all linked worktrees.
    pub fn logical_group_key(&self) -> String {
        let key_path = self.main_worktree.as_deref().unwrap_or(&self.common_dir);
        key_path.to_string_lossy().into_owned()
    }
}

/// A physical worktree discovered from a repository's Git metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DiscoveredWorktree {
    pub path: PathBuf,
    pub name: String,
    pub role: CheckoutRole,
    pub exists: bool,
}

/// Inspects Git worktree metadata for `checkout_root` (or any subdirectory inside it).
///
/// Returns `None` if `checkout_root` is not inside a Git repository.
pub fn inspect_git_worktree(path: &Path) -> Option<GitWorktreeInfo> {
    let checkout_root = find_git_checkout_root(path)?;
    let dot_git = checkout_root.join(".git");
    let checkout_canon = checkout_root
        .canonicalize()
        .unwrap_or_else(|_| checkout_root.clone());

    if dot_git.is_dir() {
        let common_dir = dot_git.canonicalize().unwrap_or(dot_git);
        return Some(GitWorktreeInfo {
            common_dir,
            main_worktree: Some(checkout_canon.clone()),
            checkout_path: checkout_canon,
            role: CheckoutRole::Main,
            worktree_name: None,
        });
    }

    if dot_git.is_file() {
        let gitdir = parse_gitdir_file(&dot_git, &checkout_root)?;
        let gitdir_canon = gitdir.canonicalize().unwrap_or(gitdir);

        // Linked worktrees have a `commondir` file pointing back to the shared `.git` directory.
        let commondir_file = gitdir_canon.join("commondir");
        if commondir_file.is_file() {
            let rel_common = fs::read_to_string(&commondir_file).ok()?;
            let rel_common = rel_common.trim();
            if rel_common.is_empty() {
                return None;
            }
            let raw_common = if Path::new(rel_common).is_absolute() {
                PathBuf::from(rel_common)
            } else {
                gitdir_canon.join(rel_common)
            };
            let common_dir = raw_common.canonicalize().unwrap_or(raw_common);
            let main_worktree = infer_main_worktree(&common_dir);
            let worktree_name = gitdir_canon
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string);

            return Some(GitWorktreeInfo {
                common_dir,
                main_worktree,
                checkout_path: checkout_canon,
                role: CheckoutRole::LinkedWorktree,
                worktree_name,
            });
        }

        // Submodule `.git` file (points to `../.git/modules/<name>` without a `commondir` file):
        // treat as its own main checkout so submodules are not conflated with linked worktrees.
        return Some(GitWorktreeInfo {
            common_dir: gitdir_canon,
            main_worktree: Some(checkout_canon.clone()),
            checkout_path: checkout_canon,
            role: CheckoutRole::Main,
            worktree_name: None,
        });
    }

    None
}

/// Discovers all Git worktrees (main + linked) associated with the repository at `path`.
pub fn discover_git_worktrees(path: &Path) -> Vec<DiscoveredWorktree> {
    let Some(info) = inspect_git_worktree(path) else {
        return Vec::new();
    };

    let mut results = Vec::new();

    if let Some(ref main_path) = info.main_worktree {
        let name = main_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("main")
            .to_string();
        results.push(DiscoveredWorktree {
            path: main_path.clone(),
            name,
            role: CheckoutRole::Main,
            exists: main_path.exists(),
        });
    }

    let worktrees_dir = info.common_dir.join("worktrees");
    if let Ok(entries) = fs::read_dir(&worktrees_dir) {
        let mut linked = Vec::new();
        for entry in entries.flatten() {
            let wt_meta_dir = entry.path();
            if !wt_meta_dir.is_dir() {
                continue;
            }
            let wt_name = entry.file_name().to_string_lossy().into_owned();
            let gitdir_ptr = wt_meta_dir.join("gitdir");
            let Ok(raw_ptr) = fs::read_to_string(&gitdir_ptr) else {
                continue;
            };
            let trimmed = raw_ptr.trim();
            if trimmed.is_empty() {
                continue;
            }
            let dot_git_path = if Path::new(trimmed).is_absolute() {
                PathBuf::from(trimmed)
            } else {
                wt_meta_dir.join(trimmed)
            };
            let wt_root = if dot_git_path.file_name().and_then(|n| n.to_str()) == Some(".git") {
                dot_git_path.parent().unwrap_or(&dot_git_path).to_path_buf()
            } else {
                dot_git_path
            };
            let exists = wt_root.exists();
            let canonical_or_raw = if exists {
                wt_root.canonicalize().unwrap_or(wt_root)
            } else {
                wt_root
            };
            linked.push(DiscoveredWorktree {
                path: canonical_or_raw,
                name: wt_name,
                role: CheckoutRole::LinkedWorktree,
                exists,
            });
        }
        linked.sort_by(|a, b| a.path.cmp(&b.path));
        results.extend(linked);
    }

    results
}

fn find_git_checkout_root(start: &Path) -> Option<PathBuf> {
    let start_dir = if start.is_file() {
        start.parent().unwrap_or(start)
    } else {
        start
    };
    for ancestor in start_dir.ancestors() {
        if ancestor.join(".git").exists() {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn parse_gitdir_file(dot_git_file: &Path, checkout_root: &Path) -> Option<PathBuf> {
    let contents = fs::read_to_string(dot_git_file).ok()?;
    let first_line = contents.lines().next()?.trim();
    let rest = first_line.strip_prefix("gitdir:")?.trim();
    if rest.is_empty() {
        return None;
    }
    let path = Path::new(rest);
    if path.is_absolute() {
        Some(path.to_path_buf())
    } else {
        Some(checkout_root.join(path))
    }
}

fn infer_main_worktree(common_dir: &Path) -> Option<PathBuf> {
    if common_dir.file_name().and_then(|n| n.to_str()) == Some(".git") {
        let parent = common_dir.parent()?;
        Some(
            parent
                .canonicalize()
                .unwrap_or_else(|_| parent.to_path_buf()),
        )
    } else {
        None
    }
}
