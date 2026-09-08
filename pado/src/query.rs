use crate::tracking::{ProjectList, TrackedProject};
use chrono::{DateTime, Utc};

pub use libpado::{ProjectFilter, QueryMatch, QueryOptions};

/// Queries tracked projects using zoxide-style multi-keyword matching and frecency ranking.
///
/// Compatibility wrapper over [`libpado::query_projects`] for callers holding a [`ProjectList`].
pub fn query_projects<'a>(
    list: &'a ProjectList,
    opts: &QueryOptions,
    now: DateTime<Utc>,
) -> Vec<QueryMatch<'a>> {
    let mut normalized_opts = opts.clone();
    if let Some(ref excl) = opts.exclude
        && let Ok(canon) = excl.canonicalize()
    {
        normalized_opts.exclude = Some(canon);
    }

    let registry = list.to_registry();
    let owned_matches: Vec<(std::path::PathBuf, f64)> =
        libpado::query_projects(&registry, &normalized_opts, now)
            .into_iter()
            .filter(|m| {
                opts.exclude
                    .as_deref()
                    .map(|raw| m.project.path.as_path() != raw)
                    .unwrap_or(true)
            })
            .map(|m| (m.project.path.clone(), m.score))
            .collect();

    owned_matches
        .into_iter()
        .filter_map(|(path, score)| {
            let key = path.to_string_lossy();
            let project: &'a TrackedProject = list
                .projects
                .get(key.as_ref())
                .or_else(|| list.projects.values().find(|p| p.path == path))?;
            Some(QueryMatch { project, score })
        })
        .collect()
}
