use globset::{Glob, GlobSet, GlobSetBuilder};
use std::path::{Path, PathBuf};

/// Common directory names skipped by default during recursive project discovery
/// and shared as a baseline for callers with stricter ignore policies.
pub const COMMON_IGNORED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "vendor",
    "third_party",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
];

/// Expands a leading `~` or `~/` using an explicit `home` directory (no ambient lookup).
pub fn expand_tilde_with_home(pattern: &str, home: Option<&Path>) -> String {
    if pattern == "~" {
        if let Some(home) = home {
            return home.to_string_lossy().to_string();
        }
    } else if let Some(rest) = pattern.strip_prefix("~/")
        && let Some(home) = home
    {
        return home.join(rest).to_string_lossy().to_string();
    }
    pattern.to_string()
}

/// Expands a leading `~` or `~/` to the current user's home directory.
pub fn expand_tilde(pattern: &str) -> String {
    let home = dirs::home_dir();
    expand_tilde_with_home(pattern, home.as_deref())
}

/// Precompiled matcher for directory prefix and glob-based path exclusions.
///
/// Construct once per operation and reuse across all candidate paths to avoid
/// repeated `GlobSet` compilation and prefix canonicalization.
#[derive(Debug, Clone, Default)]
pub struct ExcludeMatcher {
    glob_set: Option<GlobSet>,
    prefix_paths: Vec<PathBuf>,
}

impl ExcludeMatcher {
    /// Constructs a matcher using the current user's home directory for `~` expansion.
    pub fn new(patterns: &[String]) -> Self {
        let home = dirs::home_dir();
        Self::with_home(patterns, home.as_deref())
    }

    /// Constructs a matcher using an explicit `home` directory for `~` expansion,
    /// avoiding ambient home-directory lookups.
    pub fn with_home(patterns: &[String], home: Option<&Path>) -> Self {
        if patterns.is_empty() {
            return Self::default();
        }

        let mut builder = GlobSetBuilder::new();
        let mut has_globs = false;
        let mut prefix_paths = Vec::new();

        for raw in patterns {
            let trimmed = raw.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            let expanded = expand_tilde_with_home(trimmed, home);
            if let Ok(glob) = Glob::new(&expanded) {
                builder.add(glob);
                has_globs = true;
            }
            if !expanded.contains(['*', '?', '[', '{']) {
                let p = PathBuf::from(&expanded);
                if let Ok(canon) = p.canonicalize()
                    && canon != p
                {
                    prefix_paths.push(canon);
                }
                prefix_paths.push(p);
            }
        }

        let glob_set = if has_globs {
            builder.build().ok()
        } else {
            None
        };

        Self {
            glob_set,
            prefix_paths,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.glob_set.is_none() && self.prefix_paths.is_empty()
    }

    /// Checks whether `path` matches any exclusion rule lexically without canonicalizing.
    #[inline]
    pub fn matches_lexical(&self, path: &Path) -> bool {
        !self.is_empty() && self.matches_single(path)
    }

    /// Checks whether `path` or an already-canonicalized `canonical` form matches any exclusion rule.
    pub fn is_excluded_with_canonical(&self, path: &Path, canonical: &Path) -> bool {
        if self.is_empty() {
            return false;
        }
        self.matches_single(path) || (canonical != path && self.matches_single(canonical))
    }

    /// Checks whether `path` (or its canonicalized form) matches any exclusion rule.
    pub fn is_excluded(&self, path: &Path) -> bool {
        if self.is_empty() {
            return false;
        }

        if self.matches_single(path) {
            return true;
        }

        if let Ok(canon) = path.canonicalize()
            && canon != path
            && self.matches_single(&canon)
        {
            return true;
        }

        false
    }

    fn matches_single(&self, candidate: &Path) -> bool {
        if self.prefix_paths.iter().any(|p| candidate.starts_with(p)) {
            return true;
        }
        if let Some(ref set) = self.glob_set
            && set.is_match(candidate)
        {
            return true;
        }
        false
    }
}

/// One-shot convenience wrapper around [`ExcludeMatcher::new`] and [`ExcludeMatcher::is_excluded`].
///
/// Prefer constructing an [`ExcludeMatcher`] once when checking multiple paths.
pub fn is_excluded(path: &Path, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    ExcludeMatcher::new(patterns).is_excluded(path)
}
