use std::collections::HashMap;
use std::path::Path;

use crate::error::PadoError;

use super::command::{CommandOutcome, run_command};
use super::fossil::parse_utc_datetime_to_unix;
use super::{Contributor, DirtyStatus, HistoryStats, Revision, StatusOptions, Vcs, VcsMetadata};

pub(crate) struct SvnInfoParsed {
    pub revision: Revision,
    pub head_timestamp: Option<i64>,
    pub remote_url: Option<String>,
}

/// Parses `svn info` output (language-neutral standard fields).
pub(crate) fn parse_svn_info(output: &str) -> Option<SvnInfoParsed> {
    let mut rev_num = None;
    let mut rel_url = None;
    let mut url = None;
    let mut timestamp = None;

    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Revision" => rev_num = Some(value.to_string()),
            "Relative URL" => rel_url = Some(value.to_string()),
            "URL" => url = Some(value.to_string()),
            "Last Changed Date" => {
                // Format: "2024-01-15 12:30:00 +0000 (Mon, 15 Jan 2024)"
                let mut parts = value.split_whitespace();
                if let (Some(date), Some(time)) = (parts.next(), parts.next()) {
                    timestamp = parse_utc_datetime_to_unix(date, time);
                }
            }
            _ => {}
        }
    }

    let revision_str = rev_num?;
    let branch = rel_url
        .as_deref()
        .map(|s| s.trim_start_matches("^/"))
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    Some(SvnInfoParsed {
        revision: Revision::Subversion {
            revision: revision_str,
            branch,
        },
        head_timestamp: timestamp,
        remote_url: url,
    })
}

pub(crate) fn parse_svn_status(output: &str, include_untracked: bool) -> DirtyStatus {
    let mut tracked_dirty = false;
    let mut untracked = false;

    for line in output.lines() {
        match line.as_bytes().first().copied() {
            Some(b'A' | b'C' | b'D' | b'M' | b'R' | b'!' | b'~') => tracked_dirty = true,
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

pub(crate) fn parse_svn_log_quiet(output: &str) -> HistoryStats {
    let mut map: HashMap<String, Contributor> = HashMap::new();
    let mut total_commits = 0usize;

    for line in output.lines() {
        // Lines look like: "r123 | alice | 2024-01-15 12:30:00 +0000 (...)"
        if !line.starts_with('r') {
            continue;
        }
        let mut parts = line.split('|');
        let Some(rev_part) = parts.next() else {
            continue;
        };
        if !rev_part.trim()[1..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        total_commits += 1;
        if let Some(author) = parts.next().map(str::trim)
            && !author.is_empty()
        {
            map.entry(author.to_string())
                .and_modify(|c| c.commits += 1)
                .or_insert(Contributor {
                    name: author.to_string(),
                    email: String::new(),
                    commits: 1,
                });
        }
    }

    let mut contributors: Vec<Contributor> = map.into_values().collect();
    contributors.sort_by(|a, b| b.commits.cmp(&a.commits).then_with(|| a.name.cmp(&b.name)));

    HistoryStats {
        total_commits,
        contributors,
    }
}

pub(crate) fn inspect_metadata(root: &Path) -> Result<Option<VcsMetadata>, PadoError> {
    match run_command("svn", &["info"], root) {
        CommandOutcome::Stdout(out) => {
            if let Some(parsed) = parse_svn_info(&out) {
                Ok(Some(VcsMetadata {
                    vcs: Vcs::Subversion,
                    revision: Some(parsed.revision),
                    head_timestamp: parsed.head_timestamp,
                    remote_url: parsed.remote_url,
                }))
            } else {
                Ok(Some(VcsMetadata {
                    vcs: Vcs::Subversion,
                    revision: None,
                    head_timestamp: None,
                    remote_url: None,
                }))
            }
        }
        CommandOutcome::NotInstalled => Ok(Some(VcsMetadata {
            vcs: Vcs::Subversion,
            revision: None,
            head_timestamp: None,
            remote_url: None,
        })),
        CommandOutcome::Failed { .. } => Ok(None),
    }
}

pub(crate) fn inspect_status(
    root: &Path,
    opts: StatusOptions,
) -> Result<Option<DirtyStatus>, PadoError> {
    let args: &[&str] = if opts.include_untracked {
        &["status"]
    } else {
        &["status", "-q"]
    };
    match run_command("svn", args, root) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_svn_status(&out, opts.include_untracked))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

pub(crate) fn inspect_history(root: &Path) -> Result<Option<HistoryStats>, PadoError> {
    match run_command("svn", &["log", "-q"], root) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_svn_log_quiet(&out))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_svn_info() {
        let sample = "\
Path: .
URL: https://svn.example.com/repo/trunk
Relative URL: ^/trunk
Revision: 42
Last Changed Date: 2024-01-15 12:30:00 +0000 (Mon, 15 Jan 2024)
";
        let parsed = parse_svn_info(sample).unwrap();
        assert_eq!(
            parsed.revision,
            Revision::Subversion {
                revision: "42".into(),
                branch: Some("trunk".into()),
            }
        );
        assert_eq!(
            parsed.remote_url.as_deref(),
            Some("https://svn.example.com/repo/trunk")
        );
        assert_eq!(parsed.head_timestamp, Some(1_705_321_800));
    }

    #[test]
    fn test_parse_svn_status_and_log() {
        let st = parse_svn_status("M       src/main.rs\n?       tmp.txt\n", true);
        assert!(st.tracked_dirty);
        assert_eq!(st.has_untracked, Some(true));

        let log = "\
------------------------------------------------------------------------
r42 | alice | 2024-01-15 12:30:00 +0000 (Mon, 15 Jan 2024)
------------------------------------------------------------------------
r41 | bob | 2024-01-14 10:00:00 +0000 (Sun, 14 Jan 2024)
------------------------------------------------------------------------
r40 | alice | 2024-01-13 09:00:00 +0000 (Sat, 13 Jan 2024)
------------------------------------------------------------------------
";
        let stats = parse_svn_log_quiet(log);
        assert_eq!(stats.total_commits, 3);
        assert_eq!(stats.contributors[0].name, "alice");
        assert_eq!(stats.contributors[0].commits, 2);
    }
}
