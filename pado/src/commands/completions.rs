use chrono::Utc;
use clap_complete::engine::CompletionCandidate;
use pado::{QueryOptions, TrackedProject};
use std::collections::HashMap;
use std::ffi::OsStr;

fn os_str_matches(candidate: &OsStr, current: &OsStr) -> bool {
    if current.is_empty() {
        return true;
    }
    if let (Some(cand), Some(cur)) = (candidate.to_str(), current.to_str()) {
        if cur.chars().any(|c| c.is_uppercase()) {
            return cand.contains(cur);
        }
        return cand.to_lowercase().contains(&cur.to_lowercase());
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let cand_bytes = candidate.as_bytes();
        let cur_bytes = current.as_bytes();
        cand_bytes.windows(cur_bytes.len()).any(|w| w == cur_bytes)
    }
    #[cfg(not(unix))]
    {
        candidate
            .to_string_lossy()
            .contains(current.to_string_lossy().as_ref())
    }
}

fn ranked_projects_for_current(current: &OsStr) -> Vec<TrackedProject> {
    let Ok(list) = pado::load_project_list_readonly() else {
        return Vec::new();
    };
    let now = Utc::now();

    if let Some(cur_str) = current.to_str() {
        let opts = QueryOptions {
            keywords: if cur_str.is_empty() {
                Vec::new()
            } else {
                vec![cur_str.to_string()]
            },
            ..Default::default()
        };
        pado::query_projects(&list, &opts, now)
            .into_iter()
            .map(|m| m.project.clone())
            .collect()
    } else {
        // Non-UTF-8 current token: rank all tracked projects by frecency and filter by raw bytes.
        let opts = QueryOptions::default();
        pado::query_projects(&list, &opts, now)
            .into_iter()
            .map(|m| m.project.clone())
            .filter(|p| os_str_matches(p.path.as_os_str(), current))
            .collect()
    }
}

/// Dynamic completer for `pado query`: returns tracked projects ranked by frecency.
/// Uses the project name when unique and the current token has no path separator,
/// or the full `OsStr` path when disambiguation or non-UTF-8 handling is needed.
pub fn complete_query_projects(current: &OsStr) -> Vec<CompletionCandidate> {
    let ranked = ranked_projects_for_current(current);
    let prefer_path = current
        .to_str()
        .map(|s| s.contains('/') || s.contains('\\'))
        .unwrap_or(true);

    let mut name_counts: HashMap<&str, usize> = HashMap::new();
    for p in &ranked {
        *name_counts.entry(p.name.as_str()).or_insert(0) += 1;
    }

    ranked
        .iter()
        .map(|p| {
            let duplicate_name = name_counts.get(p.name.as_str()).copied().unwrap_or(0) > 1;
            let help = format!("{} ({})", p.project_type, p.path.display());
            if prefer_path || duplicate_name {
                CompletionCandidate::new(p.path.as_os_str()).help(Some(help.into()))
            } else {
                CompletionCandidate::new(p.name.as_str()).help(Some(help.into()))
            }
        })
        .collect()
}

/// Dynamic completer for `pado remove`: returns tracked project paths ranked by frecency.
pub fn complete_tracked_project_paths(current: &OsStr) -> Vec<CompletionCandidate> {
    ranked_projects_for_current(current)
        .into_iter()
        .map(|p| {
            let help = format!("{} ({})", p.name, p.project_type);
            CompletionCandidate::new(p.path.into_os_string()).help(Some(help.into()))
        })
        .collect()
}

fn has_unstar_flag(args: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    let mut iter = args.into_iter();
    // In clap_complete's dynamic protocol, args arrive as: `<bin> -- <argv[0]> <argv[1]> ...`
    if iter.find(|a| a == "--").is_none() {
        return false;
    }
    iter.skip(1)
        .take_while(|a| a != "--")
        .any(|a| a == "--unstar")
}

/// Dynamic completer for `pado star`:
/// - returns unstarred tracked projects by default
/// - returns starred tracked projects when `--unstar` is present on the command line
pub fn complete_star_projects(current: &OsStr) -> Vec<CompletionCandidate> {
    let unstarring = has_unstar_flag(std::env::args_os());
    ranked_projects_for_current(current)
        .into_iter()
        .filter(|p| p.starred == unstarring)
        .map(|p| {
            let help = format!("{} ({})", p.name, p.project_type);
            CompletionCandidate::new(p.path.into_os_string()).help(Some(help.into()))
        })
        .collect()
}

/// Dynamic completer for `pado exec`: returns custom commands defined in the current
/// project's `.pado.toml` without scanning directories or invoking Git.
pub fn complete_exec_commands(current: &OsStr) -> Vec<CompletionCandidate> {
    let Ok(cwd) = std::env::current_dir() else {
        return Vec::new();
    };
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let Ok(root) = libpado::find_project_root_with_markers(&cwd, &config.markers.additional) else {
        return Vec::new();
    };
    let Ok(Some(project_cfg)) = pado::ProjectConfig::load(&root) else {
        return Vec::new();
    };

    let mut entries: Vec<(String, String)> = project_cfg.commands.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    entries
        .into_iter()
        .filter(|(name, _)| os_str_matches(OsStr::new(name), current))
        .map(|(name, cmd)| CompletionCandidate::new(name).help(Some(cmd.into())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn test_has_unstar_flag_respects_protocol_and_end_of_options() {
        assert!(!has_unstar_flag(args(&["pado", "--", "pado", "star", ""])));
        assert!(has_unstar_flag(args(&[
            "pado", "--", "pado", "star", "--unstar", ""
        ])));
        assert!(has_unstar_flag(args(&[
            "pado", "--", "pado", "star", "", "--unstar"
        ])));
        assert!(!has_unstar_flag(args(&[
            "pado", "--", "pado", "star", "--", "--unstar", ""
        ])));
        assert!(!has_unstar_flag(args(&["pado", "star", "--unstar"])));
    }
}
