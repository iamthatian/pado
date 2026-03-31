use std::collections::HashMap;
use std::path::Path;

use crate::error::PadoError;

use super::command::{CommandOutcome, run_command, run_command_stdout};
use super::{Contributor, DirtyStatus, HistoryStats, Revision, StatusOptions, Vcs, VcsMetadata};

/// Parses `fossil info` key-value lines for checkout hash, branch, and timestamp.
pub(crate) fn parse_fossil_info(output: &str) -> Option<(Revision, Option<i64>)> {
    let mut commit = None;
    let mut branch = None;
    let mut timestamp = None;

    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "checkout" => {
                // Format: "<hash> YYYY-MM-DD HH:MM:SS UTC"
                let mut tokens = value.split_whitespace();
                if let Some(hash) = tokens.next() {
                    let short = hash.get(..12).unwrap_or(hash).to_string();
                    commit = Some(short);
                }
                if let (Some(date), Some(time)) = (tokens.next(), tokens.next()) {
                    timestamp = parse_utc_datetime_to_unix(date, time);
                }
            }
            "tags" => {
                // First tag in `fossil info` is the current branch name.
                if let Some(first) = value.split(',').next().map(str::trim)
                    && !first.is_empty()
                {
                    branch = Some(first.to_string());
                }
            }
            _ => {}
        }
    }

    let commit = commit?;
    let branch = branch.unwrap_or_else(|| "trunk".to_string());
    Some((Revision::Fossil { branch, commit }, timestamp))
}

/// Minimal dependency-free UTC `YYYY-MM-DD` + `HH:MM:SS` -> Unix timestamp parser.
pub(crate) fn parse_utc_datetime_to_unix(date: &str, time: &str) -> Option<i64> {
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;

    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.split('.').next()?.parse().ok()?;

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    // Howard Hinnant's civil-from-days inverse algorithm (proleptic Gregorian calendar).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = month;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

pub(crate) fn parse_fossil_timeline(output: &str) -> HistoryStats {
    let mut map: HashMap<String, Contributor> = HashMap::new();
    let mut total_commits = 0usize;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("+++") || trimmed.starts_with("---") {
            continue;
        }
        // `fossil timeline -t ci -n 0 -F "%u"` emits one username per check-in.
        total_commits += 1;
        let user = trimmed.to_string();
        map.entry(user.clone())
            .and_modify(|c| c.commits += 1)
            .or_insert(Contributor {
                name: user,
                email: String::new(),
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
    let info_out = run_command("fossil", &["info"], root);

    let (revision, head_timestamp) = match info_out {
        CommandOutcome::Stdout(out) => match parse_fossil_info(&out) {
            Some((rev, ts)) => (Some(rev), ts),
            None => (None, None),
        },
        CommandOutcome::NotInstalled => {
            return Ok(Some(VcsMetadata {
                vcs: Vcs::Fossil,
                revision: None,
                head_timestamp: None,
                remote_url: None,
            }));
        }
        CommandOutcome::Failed { .. } => (None, None),
    };

    let remote_url = run_command_stdout("fossil", &["remote-url"], root)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "off");

    Ok(Some(VcsMetadata {
        vcs: Vcs::Fossil,
        revision,
        head_timestamp,
        remote_url,
    }))
}

pub(crate) fn inspect_status(
    root: &Path,
    opts: StatusOptions,
) -> Result<Option<DirtyStatus>, PadoError> {
    let tracked_dirty = match run_command("fossil", &["changes"], root) {
        CommandOutcome::Stdout(out) => out.lines().any(|l| !l.trim().is_empty()),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => return Ok(None),
    };

    let has_untracked = if opts.include_untracked {
        match run_command("fossil", &["extras"], root) {
            CommandOutcome::Stdout(out) => Some(out.lines().any(|l| !l.trim().is_empty())),
            CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => None,
        }
    } else {
        None
    };

    Ok(Some(DirtyStatus {
        tracked_dirty,
        has_untracked,
    }))
}

pub(crate) fn inspect_history(root: &Path) -> Result<Option<HistoryStats>, PadoError> {
    match run_command(
        "fossil",
        &["timeline", "-t", "ci", "-n", "0", "-F", "%u"],
        root,
    ) {
        CommandOutcome::Stdout(out) => Ok(Some(parse_fossil_timeline(&out))),
        CommandOutcome::NotInstalled | CommandOutcome::Failed { .. } => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_fossil_info() {
        let sample = "\
project-name: demo
checkout:     abcdef1234567890abcdef 2024-01-15 12:30:00 UTC
tags:         trunk, release
";
        let (rev, ts) = parse_fossil_info(sample).unwrap();
        assert_eq!(
            rev,
            Revision::Fossil {
                branch: "trunk".into(),
                commit: "abcdef123456".into(),
            }
        );
        assert_eq!(ts, Some(1_705_321_800));
    }

    #[test]
    fn test_parse_fossil_timeline() {
        let out = "alice\nbob\nalice\n+++ no more data (3) +++\n";
        let stats = parse_fossil_timeline(out);
        assert_eq!(stats.total_commits, 3);
        assert_eq!(stats.contributors[0].name, "alice");
        assert_eq!(stats.contributors[0].commits, 2);
    }
}
