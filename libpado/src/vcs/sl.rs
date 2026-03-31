use std::path::Path;

use crate::error::PadoError;

use super::command::{CommandOutcome, run_command, run_command_stdout};
use super::hg::{parse_hg_status, parse_tab_history};
use super::{DirtyStatus, HistoryStats, Revision, StatusOptions, Vcs, VcsMetadata};

const SL_HEAD_TEMPLATE: &str = r#"{node|short}\t{join(bookmarks, ",")}\t{date|hgdate}\n"#;
const SL_HISTORY_TEMPLATE: &str = r#"{author|person}\t{author|email}\n"#;

pub(crate) fn parse_sl_head_line(line: &str) -> Option<(Revision, Option<i64>)> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('\t');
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
    let timestamp = parts
        .next()
        .and_then(|d| d.split_whitespace().next())
        .and_then(|s| s.parse::<i64>().ok());

    Some((Revision::Sapling { commit, bookmarks }, timestamp))
}

pub(crate) fn inspect_metadata(root: &Path) -> Result<Option<VcsMetadata>, PadoError> {
    let head_out = run_command("sl", &["log", "-r", ".", "-T", SL_HEAD_TEMPLATE], root);

    let (revision, head_timestamp) = match head_out {
        CommandOutcome::Stdout(out) => match out.lines().find_map(parse_sl_head_line) {
            Some((rev, ts)) => (Some(rev), ts),
            None => (None, None),
        },
        CommandOutcome::NotInstalled => {
            return Ok(Some(VcsMetadata {
                vcs: Vcs::Sapling,
                revision: None,
                head_timestamp: None,
                remote_url: None,
            }));
        }
        CommandOutcome::Failed { .. } => (None, None),
    };

    let remote_url = run_command_stdout("sl", &["paths", "default"], root)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(Some(VcsMetadata {
        vcs: Vcs::Sapling,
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
    match run_command("sl", &["status", flags], root) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_hg_status(&out, opts.include_untracked))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

pub(crate) fn inspect_history(root: &Path) -> Result<Option<HistoryStats>, PadoError> {
    match run_command("sl", &["log", "-r", "::.", "-T", SL_HISTORY_TEMPLATE], root) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_tab_history(&out))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sl_head_line() {
        let (rev, ts) = parse_sl_head_line("9f8e7d6c5b4a\tstack-1\t1700001234 0\n").unwrap();
        assert_eq!(ts, Some(1700001234));
        assert_eq!(
            rev,
            Revision::Sapling {
                commit: "9f8e7d6c5b4a".into(),
                bookmarks: vec!["stack-1".into()],
            }
        );
    }
}
