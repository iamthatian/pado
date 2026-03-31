use std::collections::HashMap;
use std::path::Path;

use crate::error::PadoError;

use super::{Contributor, DirtyStatus, HistoryStats, Revision, StatusOptions, Vcs, VcsMetadata};

fn open_repo(root: &Path) -> Result<Option<gix::Repository>, PadoError> {
    match gix::discover(root) {
        Ok(repo) => Ok(Some(repo)),
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("could not find repository") || msg.contains("not a git repository") {
                Ok(None)
            } else {
                Err(PadoError::Vcs(format!(
                    "failed to open git repository: {err}"
                )))
            }
        }
    }
}

fn read_revision(repo: &gix::Repository) -> Result<Option<Revision>, PadoError> {
    let branch = repo
        .head_name()
        .map_err(|e| PadoError::Vcs(format!("failed to read HEAD name: {e}")))?
        .map(|name| name.shorten().to_string());

    let commit = repo.head_id().ok().map(|id| id.shorten_or_id().to_string());

    let detached = branch.is_none() && commit.is_some();

    if branch.is_none() && commit.is_none() {
        return Ok(None);
    }

    Ok(Some(Revision::Git {
        branch,
        commit,
        detached,
    }))
}

fn read_head_timestamp(repo: &gix::Repository) -> Option<i64> {
    let commit = repo.head_commit().ok()?;
    commit.time().ok().map(|t| t.seconds)
}

fn read_remote_url(repo: &gix::Repository) -> Option<String> {
    let remote = repo
        .find_default_remote(gix::remote::Direction::Fetch)
        .and_then(Result::ok)
        .or_else(|| repo.try_find_remote("origin").and_then(Result::ok))?;

    remote
        .url(gix::remote::Direction::Fetch)
        .map(|u| u.to_bstring().to_string())
}

/// Cheap Git metadata lookup using `gix` (no history walk, no worktree scan).
pub(crate) fn inspect_metadata(root: &Path) -> Result<Option<VcsMetadata>, PadoError> {
    let Some(repo) = open_repo(root)? else {
        return Ok(None);
    };

    let revision = read_revision(&repo)?;
    let head_timestamp = read_head_timestamp(&repo);
    let remote_url = read_remote_url(&repo);

    Ok(Some(VcsMetadata {
        vcs: Vcs::Git,
        revision,
        head_timestamp,
        remote_url,
    }))
}

/// Opt-in Git dirty status check using `gix`.
///
/// When `opts.include_untracked` is `false`, uses `gix::Repository::is_dirty()` directly
/// (skipping the directory walk) and sets `has_untracked: None`.
/// When `opts.include_untracked` is `true`, uses `gix::Repository::status()` with collapsed
/// untracked directory walking and short-circuits as soon as both flags are determined.
pub(crate) fn inspect_status(
    root: &Path,
    opts: StatusOptions,
) -> Result<Option<DirtyStatus>, PadoError> {
    let Some(repo) = open_repo(root)? else {
        return Ok(None);
    };

    if repo.is_bare() {
        return Ok(Some(DirtyStatus {
            tracked_dirty: false,
            has_untracked: if opts.include_untracked {
                Some(false)
            } else {
                None
            },
        }));
    }

    if !opts.include_untracked {
        let tracked_dirty = repo
            .is_dirty()
            .map_err(|e| PadoError::Vcs(format!("failed to check git dirty status: {e}")))?;
        return Ok(Some(DirtyStatus {
            tracked_dirty,
            has_untracked: None,
        }));
    }

    let iter = repo
        .status(gix::progress::Discard)
        .map_err(|e| PadoError::Vcs(format!("failed to initialize git status: {e}")))?
        .untracked_files(gix::status::UntrackedFiles::Collapsed)
        .into_iter(Vec::new())
        .map_err(|e| PadoError::Vcs(format!("failed to iterate git status: {e}")))?;

    let mut tracked_dirty = false;
    let mut has_untracked = false;

    for item in iter {
        let item = item.map_err(|e| PadoError::Vcs(format!("git status error: {e}")))?;
        match item {
            gix::status::Item::TreeIndex(_) => {
                tracked_dirty = true;
            }
            gix::status::Item::IndexWorktree(iw) => match iw {
                gix::status::index_worktree::Item::Modification { .. }
                | gix::status::index_worktree::Item::Rewrite { .. } => {
                    tracked_dirty = true;
                }
                gix::status::index_worktree::Item::DirectoryContents { entry, .. } => {
                    if matches!(entry.status, gix::dir::entry::Status::Untracked) {
                        has_untracked = true;
                    }
                }
            },
        }
        if tracked_dirty && has_untracked {
            break;
        }
    }

    Ok(Some(DirtyStatus {
        tracked_dirty,
        has_untracked: Some(has_untracked),
    }))
}

/// Opt-in Git commit graph traversal using `gix` (high cost on large repositories).
pub(crate) fn inspect_history(root: &Path) -> Result<Option<HistoryStats>, PadoError> {
    let Some(repo) = open_repo(root)? else {
        return Ok(None);
    };

    let head_id = match repo.head_id() {
        Ok(id) => id,
        // Unborn branch (freshly initialized repo with zero commits).
        Err(_) => {
            return Ok(Some(HistoryStats {
                total_commits: 0,
                contributors: Vec::new(),
            }));
        }
    };

    let mut contributor_map: HashMap<(String, String), Contributor> = HashMap::new();
    let mut total_commits = 0usize;

    let iter = repo
        .rev_walk([head_id])
        .all()
        .map_err(|e| PadoError::Vcs(format!("failed to walk git commits: {e}")))?;

    for commit_info in iter.flatten() {
        if let Ok(commit) = commit_info.object() {
            total_commits += 1;
            if let Ok(author) = commit.author() {
                let name = author.name.to_string();
                let email = author.email.to_string();
                contributor_map
                    .entry((name.clone(), email.clone()))
                    .and_modify(|c| c.commits += 1)
                    .or_insert(Contributor {
                        name,
                        email,
                        commits: 1,
                    });
            }
        }
    }

    let mut contributors: Vec<Contributor> = contributor_map.into_values().collect();
    contributors.sort_by(|a, b| b.commits.cmp(&a.commits).then_with(|| a.name.cmp(&b.name)));

    Ok(Some(HistoryStats {
        total_commits,
        contributors,
    }))
}
