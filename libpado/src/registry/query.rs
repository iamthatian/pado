//! Pure multi-keyword project querying and frecency ranking.

use super::{ProjectRegistry, TrackedProject};
use chrono::{DateTime, Utc};
use std::path::PathBuf;

/// Reusable filter predicate shared across `list`, `query`, and batch operations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFilter {
    pub exclude: Option<PathBuf>,
    pub project_type: Option<String>,
    pub tags: Vec<String>,
    pub starred_only: bool,
}

impl ProjectFilter {
    /// Returns `true` if `project` satisfies all active filter criteria.
    pub fn matches(&self, project: &TrackedProject) -> bool {
        if self.starred_only && !project.starred {
            return false;
        }
        if let Some(ref ptype) = self.project_type
            && !project.project_type.eq_ignore_ascii_case(ptype)
        {
            return false;
        }
        if !self.tags.is_empty()
            && !self.tags.iter().all(|req| {
                project
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(req))
            })
        {
            return false;
        }
        if let Some(ref excl) = self.exclude
            && project.path.as_path() == excl.as_path()
        {
            return false;
        }
        true
    }
}

/// Filtering and keyword options for [`query_projects`].
#[derive(Debug, Clone, Default)]
pub struct QueryOptions {
    pub keywords: Vec<String>,
    pub exclude: Option<PathBuf>,
    pub project_type: Option<String>,
    pub tags: Vec<String>,
    pub starred_only: bool,
}

impl QueryOptions {
    /// Extracts the shared [`ProjectFilter`] criteria from these query options.
    pub fn filter(&self) -> ProjectFilter {
        ProjectFilter {
            exclude: self.exclude.clone(),
            project_type: self.project_type.clone(),
            tags: self.tags.clone(),
            starred_only: self.starred_only,
        }
    }
}

/// A single match returned by [`query_projects`].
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

#[inline]
fn iter_is_subsequence<T, I1, I2, F>(haystack: I1, mut needle: I2, mut eq: F) -> bool
where
    I1: IntoIterator<Item = T>,
    I2: Iterator<Item = T>,
    F: FnMut(&T, &T) -> bool,
{
    let Some(mut current) = needle.next() else {
        return true;
    };
    for item in haystack {
        if eq(&item, &current) {
            match needle.next() {
                Some(next) => current = next,
                None => return true,
            }
        }
    }
    false
}

fn is_subsequence(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        iter_is_subsequence(haystack.chars(), needle.chars(), |a, b| a == b)
    } else if haystack.is_ascii() && needle.is_ascii() {
        iter_is_subsequence(
            haystack.as_bytes().iter().copied(),
            needle.as_bytes().iter().copied(),
            |a, b| a.eq_ignore_ascii_case(b),
        )
    } else {
        iter_is_subsequence(
            haystack.chars().flat_map(char::to_lowercase),
            needle.chars().flat_map(char::to_lowercase),
            |a, b| a == b,
        )
    }
}

/// Queries tracked projects using zoxide-style multi-keyword matching and frecency ranking.
///
/// This function is pure: it performs no filesystem I/O and uses the caller-supplied `now`.
/// Callers wishing to exclude a symlinked path should canonicalize `opts.exclude` beforehand.
pub fn query_projects<'a>(
    registry: &'a ProjectRegistry,
    opts: &QueryOptions,
    now: DateTime<Utc>,
) -> Vec<QueryMatch<'a>> {
    let filter = opts.filter();

    let non_empty_keywords: Vec<&str> = opts
        .keywords
        .iter()
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .collect();

    let is_included = |project: &TrackedProject| -> bool { filter.matches(project) };

    if non_empty_keywords.is_empty() {
        let mut matches: Vec<QueryMatch<'a>> = registry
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

    // Exact single-keyword alias match gets top priority (8x frecency boost).
    if non_empty_keywords.len() == 1
        && let Some(alias_target) = registry.resolve_alias(non_empty_keywords[0])
        && let Some(project) = registry.get(alias_target)
        && is_included(project)
    {
        return vec![QueryMatch {
            project,
            score: project.frecency_score(now) * 8.0,
        }];
    }

    let last_kw = non_empty_keywords.last().copied().unwrap_or("");

    let mut matches: Vec<QueryMatch<'a>> = Vec::new();
    for project in registry.values() {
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
        for project in registry.values() {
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
