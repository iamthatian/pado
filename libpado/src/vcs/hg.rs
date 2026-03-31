use std::collections::HashMap;
use std::path::Path;

use crate::error::PadoError;

use super::command::{CommandOutcome, run_command, run_command_stdout};
use super::{Contributor, DirtyStatus, HistoryStats, Revision, StatusOptions, Vcs, VcsMetadata};

const HG_HEAD_TEMPLATE: &str = r#"{branch}\t{node|short}\t{join(bookmarks, ",")}\t{date|hgdate}\n"#;
const HG_HISTORY_TEMPLATE: &str = r#"{author|person}\t{author|email}\n"#;

pub(crate) fn parse_hg_head_line(line: &str) -> Option<(Revision, Option<i64>)> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('\t');
    let branch = parts.next()?.trim().to_string();
    let commit = parts.next()?.trim().to_string();
    if commit.is_empty() {
        return None;
    }
    let bookmarks: Vec<String> = parts
        .next()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    // `hgdate` format is "<unix_seconds> <tz_offset>".
    let timestamp = parts
        .next()
        .and_then(|d| d.split_whitespace().next())
        .and_then(|s| s.parse::<i64>().ok());

    Some((
        Revision::Mercurial {
            branch,
            commit,
            bookmarks,
        },
        timestamp,
    ))
}

pub(crate) fn parse_hg_status(output: &str, include_untracked: bool) -> DirtyStatus {
    let mut tracked_dirty = false;
    let mut untracked = false;

    for line in output.lines() {
        match line.as_bytes().first().copied() {
            Some(b'M' | b'A' | b'R' | b'!') => tracked_dirty = true,
            Some(b'?') => untracked = true,
            _ => {}
        }
    }

    DirtyStatus {
        tracked_dirty,
        has_untracked: if include_untracked {
            Some(untracked)
        } else {
            None
        },
    }
}

pub(crate) fn parse_tab_history(output: &str) -> HistoryStats {
    let mut map: HashMap<(String, String), Contributor> = HashMap::new();
    let mut total_commits = 0usize;

    for line in output.lines() {
        if line.is_empty() {
            continue;
        }
        total_commits += 1;
        let mut parts = line.splitn(2, '\t');
        let name = parts.next().unwrap_or("").trim().to_string();
        let email = parts.next().unwrap_or("").trim().to_string();
        if name.is_empty() && email.is_empty() {
            continue;
        }
        map.entry((name.clone(), email.clone()))
            .and_modify(|c| c.commits += 1)
            .or_insert(Contributor {
                name,
                email,
                commits: 1,
            });
    }

    let mut contributors: Vec<Contributor> = map.into_values().collect();
    contributors.sort_by(|a, b| b.commits.cmp(&a.commits).then_with(|| a.name.cmp(&b.name)));

    HistoryStats {
        total_commits,
        contributors,
    }
}

pub(crate) fn inspect_metadata(root: &Path) -> Result<Option<VcsMetadata>, PadoError> {
    let head_out = run_command(
        "hg",
        &["log", "-r", ".", "--template", HG_HEAD_TEMPLATE],
        root,
    );

    let (revision, head_timestamp) = match head_out {
        CommandOutcome::Stdout(out) => match out.lines().find_map(parse_hg_head_line) {
            Some((rev, ts)) => (Some(rev), ts),
            None => (None, None),
        },
        CommandOutcome::NotInstalled => {
            return Ok(Some(VcsMetadata {
                vcs: Vcs::Mercurial,
                revision: None,
                head_timestamp: None,
                remote_url: None,
            }));
        }
        CommandOutcome::Failed { .. } => (None, None),
    };

    let remote_url = run_command_stdout("hg", &["paths", "default"], root)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(Some(VcsMetadata {
        vcs: Vcs::Mercurial,
        revision,
        head_timestamp,
        remote_url,
    }))
}

pub(crate) fn inspect_status(
    root: &Path,
    opts: StatusOptions,
) -> Result<Option<DirtyStatus>, PadoError> {
    let flags = if opts.include_untracked {
        "-mardu"
    } else {
        "-mard"
    };
    match run_command("hg", &["status", flags], root) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_hg_status(&out, opts.include_untracked))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

pub(crate) fn inspect_history(root: &Path) -> Result<Option<HistoryStats>, PadoError> {
    match run_command("hg", &["log", "--template", HG_HISTORY_TEMPLATE], root) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_tab_history(&out))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hg_head_line() {
        let (rev, ts) =
            parse_hg_head_line("default\t1a2b3c4d5e6f\tmain,wip\t1700000000 0\n").unwrap();
        assert_eq!(ts, Some(1700000000));
        assert_eq!(
            rev,
            Revision::Mercurial {
                branch: "default".into(),
                commit: "1a2b3c4d5e6f".into(),
                bookmarks: vec!["main".into(), "wip".into()],
            }
        );
    }

    #[test]
    fn test_parse_hg_status() {
        let st = parse_hg_status("M src/lib.rs\n? scratch.txt\n", true);
        assert!(st.tracked_dirty);
        assert_eq!(st.has_untracked, Some(true));

        let st_tracked_only = parse_hg_status("", false);
        assert!(!st_tracked_only.tracked_dirty);
        assert_eq!(st_tracked_only.has_untracked, None);
    }
}
