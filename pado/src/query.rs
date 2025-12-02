use crate::tracking::{ProjectList, TrackedProject};
use chrono::{DateTime, Utc};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct QueryOptions {
    pub keywords: Vec<String>,
    pub exclude: Option<PathBuf>,
    pub project_type: Option<String>,
    pub starred_only: bool,
}

#[derive(Debug, Clone)]
pub struct QueryMatch<'a> {
    pub project: &'a TrackedProject,
    pub score: f64,
}

fn find_substring_span(
    haystack: &str,
    needle: &str,
    case_sensitive: bool,
) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return Some((0, 0));
    }
    if case_sensitive {
        return haystack.find(needle).map(|idx| (idx, idx + needle.len()));
    }
    if haystack.is_ascii() && needle.is_ascii() {
        return haystack
            .as_bytes()
            .windows(needle.len())
            .position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
            .map(|idx| (idx, idx + needle.len()));
    }

    for (start_byte, _) in haystack.char_indices() {
        let mut h_iter = haystack[start_byte..].char_indices().peekable();
        let mut matched_all = true;
        let mut end_byte = start_byte;

        let mut h_buf: [char; 3] = ['\0'; 3];
        let mut h_len = 0usize;
        let mut h_pos = 0usize;

        for n_ch in needle.chars().flat_map(char::to_lowercase) {
            if h_pos >= h_len {
                let Some((rel_idx, h_ch)) = h_iter.next() else {
                    matched_all = false;
                    break;
                };
                end_byte = start_byte + rel_idx + h_ch.len_utf8();
                h_len = 0;
                for lc in h_ch.to_lowercase() {
                    if h_len < h_buf.len() {
                        h_buf[h_len] = lc;
                        h_len += 1;
                    }
                }
                h_pos = 0;
            }
            if h_buf[h_pos] != n_ch {
                matched_all = false;
                break;
            }
            h_pos += 1;
        }

        if matched_all {
            return Some((start_byte, end_byte));
        }
    }

    None
}

#[inline]
fn eq_str(a: &str, b: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.chars()
            .flat_map(char::to_lowercase)
            .eq(b.chars().flat_map(char::to_lowercase))
    }
}

fn match_ordered_substrings(haystack: &str, keywords: &[&str], case_sensitive: bool) -> bool {
    let mut pos = 0;
    for kw in keywords {
        if kw.is_empty() {
            continue;
        }
        match find_substring_span(&haystack[pos..], kw, case_sensitive) {
            Some((_, end)) => pos += end,
            None => return false,
        }
    }
    true
}

fn is_subsequence(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        let mut needle_chars = needle.chars();
        let Some(mut current) = needle_chars.next() else {
            return true;
        };
        for ch in haystack.chars() {
            if ch == current {
                match needle_chars.next() {
                    Some(next) => current = next,
                    None => return true,
                }
            }
        }
        false
    } else if haystack.is_ascii() && needle.is_ascii() {
        let mut n_bytes = needle.as_bytes().iter();
        let Some(mut current) = n_bytes.next() else {
            return true;
        };
        for b in haystack.as_bytes() {
            if b.eq_ignore_ascii_case(current) {
                match n_bytes.next() {
                    Some(next) => current = next,
                    None => return true,
                }
            }
        }
        false
    } else {
        let mut needle_chars = needle.chars().flat_map(char::to_lowercase);
        let Some(mut current) = needle_chars.next() else {
            return true;
        };
        for ch in haystack.chars().flat_map(char::to_lowercase) {
            if ch == current {
                match needle_chars.next() {
                    Some(next) => current = next,
                    None => return true,
                }
            }
        }
        false
    }
}

/// Queries tracked projects using zoxide-style multi-keyword matching and frecency ranking.
pub fn query_projects<'a>(
    list: &'a ProjectList,
    opts: &QueryOptions,
    now: DateTime<Utc>,
) -> Vec<QueryMatch<'a>> {
    let excluded_canon = opts
        .exclude
        .as_ref()
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()));
    let excluded_raw = opts.exclude.as_deref();

    let non_empty_keywords: Vec<&str> = opts
        .keywords
        .iter()
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .collect();

    let is_included = |project: &TrackedProject| -> bool {
        if opts.starred_only && !project.starred {
            return false;
        }
        if let Some(ref ptype) = opts.project_type
            && !project.project_type.eq_ignore_ascii_case(ptype)
        {
            return false;
        }
        if let Some(ref excl) = excluded_canon
            && (&project.path == excl || excluded_raw == Some(project.path.as_path()))
        {
            return false;
        }
        true
    };

    if non_empty_keywords.is_empty() {
        let mut matches: Vec<QueryMatch<'a>> = list
            .projects
            .values()
            .filter(|p| is_included(p))
            .map(|project| QueryMatch {
                project,
                score: project.frecency_score(now),
            })
            .collect();
        sort_matches(&mut matches);
        return matches;
    }

    let case_sensitive = non_empty_keywords
        .iter()
        .any(|k| k.chars().any(|c| c.is_uppercase()));

    let last_kw = non_empty_keywords.last().copied().unwrap_or("");

    let mut matches: Vec<QueryMatch<'a>> = Vec::new();
    for project in list.projects.values() {
        if !is_included(project) {
            continue;
        }
        let Some(path_str) = project.path.to_str() else {
            let owned = project.path.to_string_lossy();
            if match_ordered_substrings(&owned, &non_empty_keywords, case_sensitive) {
                matches.push(score_primary(project, last_kw, case_sensitive, now));
            }
            continue;
        };

        if match_ordered_substrings(path_str, &non_empty_keywords, case_sensitive) {
            matches.push(score_primary(project, last_kw, case_sensitive, now));
        }
    }

    if matches.is_empty() && non_empty_keywords.len() == 1 {
        let kw = non_empty_keywords[0];
        for project in list.projects.values() {
            if !is_included(project) {
                continue;
            }
            if is_subsequence(&project.name, kw, case_sensitive) {
                matches.push(QueryMatch {
                    project,
                    score: 0.5 * project.frecency_score(now),
                });
            }
        }
    }

    sort_matches(&mut matches);
    matches
}

#[inline]
fn score_primary<'a>(
    project: &'a TrackedProject,
    last_kw: &str,
    case_sensitive: bool,
    now: DateTime<Utc>,
) -> QueryMatch<'a> {
    let mut score = project.frecency_score(now);
    if eq_str(&project.name, last_kw, case_sensitive) {
        score *= 4.0;
    } else if find_substring_span(&project.name, last_kw, case_sensitive).is_some() {
        score *= 2.0;
    }
    QueryMatch { project, score }
}

fn sort_matches(matches: &mut [QueryMatch<'_>]) {
    matches.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.project.last_accessed.cmp(&a.project.last_accessed))
            .then_with(|| a.project.path.cmp(&b.project.path))
    });
}
