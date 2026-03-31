use std::collections::HashMap;
use std::path::Path;

use crate::error::PadoError;

use super::command::{CommandOutcome, run_command, run_command_stdout};
use super::{Contributor, DirtyStatus, HistoryStats, Revision, StatusOptions, Vcs, VcsMetadata};

/// Template returning `change_id\tcommit_id\tbookmarks_csv\tunix_timestamp` for `@`.
const JJ_HEAD_TEMPLATE: &str = r#"change_id.shortest(8) ++ "\t" ++ commit_id.shortest(12) ++ "\t" ++ local_bookmarks.map(|b| b.name()).join(",") ++ "\t" ++ committer.timestamp().utc().format("%s") ++ "\n""#;

/// Template returning `author_name\tauthor_email` per commit for history stats.
const JJ_HISTORY_TEMPLATE: &str = r#"author.name() ++ "\t" ++ author.email() ++ "\n""#;

pub(crate) fn parse_jj_head_line(line: &str) -> Option<(Revision, Option<i64>)> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('\t');
    let change_id = parts.next()?.trim().to_string();
    let commit_id = parts.next()?.trim().to_string();
    if change_id.is_empty() || commit_id.is_empty() {
        return None;
    }
    let bookmarks_raw = parts.next().unwrap_or("");
    let bookmarks: Vec<String> = bookmarks_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let timestamp = parts.next().and_then(|s| s.trim().parse::<i64>().ok());

    Some((
        Revision::Jujutsu {
            change_id,
            commit_id,
            bookmarks,
        },
        timestamp,
    ))
}

pub(crate) fn parse_jj_remote_list(output: &str) -> Option<String> {
    let mut first_url: Option<String> = None;
    for line in output.lines() {
        let mut fields = line.split_whitespace();
        let Some(name) = fields.next() else { continue };
        let Some(url) = fields.next() else { continue };
        if name == "origin" {
            return Some(url.to_string());
        }
        if first_url.is_none() {
            first_url = Some(url.to_string());
        }
    }
    first_url
}

pub(crate) fn parse_jj_history(output: &str) -> HistoryStats {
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

/// Passive Jujutsu metadata lookup using `--ignore-working-copy --at-op=@` so no
/// working-copy snapshot or operation reconciliation occurs.
pub(crate) fn inspect_metadata(root: &Path) -> Result<Option<VcsMetadata>, PadoError> {
    let head_out = run_command(
        "jj",
        &[
            "log",
            "--ignore-working-copy",
            "--at-op=@",
            "--no-graph",
            "-r",
            "@",
            "-T",
            JJ_HEAD_TEMPLATE,
        ],
        root,
    );

    let (revision, head_timestamp) = match head_out {
        CommandOutcome::Stdout(out) => match out.lines().find_map(parse_jj_head_line) {
            Some((rev, ts)) => (Some(rev), ts),
            None => (None, None),
        },
        CommandOutcome::NotInstalled => {
            return Ok(Some(VcsMetadata {
                vcs: Vcs::Jujutsu,
                revision: None,
                head_timestamp: None,
                remote_url: None,
            }));
        }
        CommandOutcome::Failed { .. } => (None, None),
    };

    let remote_url = run_command_stdout(
        "jj",
        &[
            "git",
            "remote",
            "list",
            "--ignore-working-copy",
            "--at-op=@",
        ],
        root,
    )
    .and_then(|out| parse_jj_remote_list(&out));

    Ok(Some(VcsMetadata {
        vcs: Vcs::Jujutsu,
        revision,
        head_timestamp,
        remote_url,
    }))
}

/// Passive Jujutsu dirty status check against the last snapshotted `@` revision
/// (`--ignore-working-copy --at-op=@`). Because snapshotting is intentionally disabled,
/// changes made since the last `jj` command may not yet be reflected.
pub(crate) fn inspect_status(
    root: &Path,
    _opts: StatusOptions,
) -> Result<Option<DirtyStatus>, PadoError> {
    match run_command(
        "jj",
        &["diff", "--ignore-working-copy", "--at-op=@", "--summary"],
        root,
    ) {
        CommandOutcome::Stdout(out) => {
            let tracked_dirty = out.lines().any(|l| !l.trim().is_empty());
            Ok(Some(DirtyStatus {
                tracked_dirty,
                has_untracked: None,
            }))
        }
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

/// Opt-in Jujutsu commit history traversal (`::@`) with `--ignore-working-copy --at-op=@`.
pub(crate) fn inspect_history(root: &Path) -> Result<Option<HistoryStats>, PadoError> {
    match run_command(
        "jj",
        &[
            "log",
            "--ignore-working-copy",
            "--at-op=@",
            "--no-graph",
            "-r",
            "::@",
            "-T",
            JJ_HISTORY_TEMPLATE,
        ],
        root,
    ) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_jj_history(&out))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_jj_head_line() {
        let (rev, ts) =
            parse_jj_head_line("qpvuntsm\tabcdef123456\tmain,feature\t1700000000\n").unwrap();
        assert_eq!(ts, Some(1700000000));
        assert_eq!(
            rev,
            Revision::Jujutsu {
                change_id: "qpvuntsm".into(),
                commit_id: "abcdef123456".into(),
                bookmarks: vec!["main".into(), "feature".into()],
            }
        );

        let (rev_no_bm, ts_none) = parse_jj_head_line("zzzzzzzz\t000000000000\t\t").unwrap();
        assert_eq!(ts_none, None);
        assert_eq!(
            rev_no_bm,
            Revision::Jujutsu {
                change_id: "zzzzzzzz".into(),
                commit_id: "000000000000".into(),
                bookmarks: Vec::new(),
            }
        );
    }

    #[test]
    fn test_parse_jj_remote_list() {
        let out = "upstream https://example.com/up.git\norigin git@github.com:org/repo.git\n";
        assert_eq!(
            parse_jj_remote_list(out).as_deref(),
            Some("git@github.com:org/repo.git")
        );
        let fallback = "upstream https://example.com/up.git\n";
        assert_eq!(
            parse_jj_remote_list(fallback).as_deref(),
            Some("https://example.com/up.git")
        );
    }

    #[test]
    fn test_parse_jj_history() {
        let out = "Alice\talice@example.com\nBob\tbob@example.com\nAlice\talice@example.com\n";
        let stats = parse_jj_history(out);
        assert_eq!(stats.total_commits, 3);
        assert_eq!(stats.contributors.len(), 2);
        assert_eq!(stats.contributors[0].name, "Alice");
        assert_eq!(stats.contributors[0].commits, 2);
        assert_eq!(stats.contributors[1].name, "Bob");
        assert_eq!(stats.contributors[1].commits, 1);
    }
}
