use anyhow::Result;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[allow(dead_code)]
pub struct LanguageStats {
    #[serde(skip)]
    pub kind: tokei::LanguageType,
    pub name: String,
    pub lines: usize,
    pub code: usize,
    pub comments: usize,
    pub blanks: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectStats {
    pub languages: Vec<LanguageStats>,
    pub total_lines: usize,
    pub total_code: usize,
    pub total_comments: usize,
    pub total_blanks: usize,
}

/// Source-code statistics policy: extends `libpado::COMMON_IGNORED_DIRS` with
/// frontend build/coverage artifacts that should not skew language line counts.
const STATS_EXTRA_IGNORED_DIRS: &[&str] = &[".next", ".nuxt", "coverage"];

fn stats_ignored_dirs() -> Vec<&'static str> {
    let mut dirs =
        Vec::with_capacity(libpado::COMMON_IGNORED_DIRS.len() + STATS_EXTRA_IGNORED_DIRS.len());
    dirs.extend_from_slice(libpado::COMMON_IGNORED_DIRS);
    dirs.extend_from_slice(STATS_EXTRA_IGNORED_DIRS);
    dirs
}

pub fn get_language_stats(root: &Path) -> Result<ProjectStats> {
    use tokei::{Config, Languages};

    let config = Config::default();
    let mut languages = Languages::new();
    let ignored = stats_ignored_dirs();
    languages.get_statistics(&[root], &ignored, &config);

    let mut lang_stats = Vec::new();
    let mut total_lines = 0;
    let mut total_code = 0;
    let mut total_comments = 0;
    let mut total_blanks = 0;

    for (lang_type, language) in languages.iter() {
        let lines = language.lines();
        let code = language.code;
        let comments = language.comments;
        let blanks = language.blanks;

        if lines > 0 {
            lang_stats.push(LanguageStats {
                kind: *lang_type,
                name: lang_type.to_string(),
                lines,
                code,
                comments,
                blanks,
            });

            total_lines += lines;
            total_code += code;
            total_comments += comments;
            total_blanks += blanks;
        }
    }

    lang_stats.sort_by_key(|a| std::cmp::Reverse(a.lines));

    Ok(ProjectStats {
        languages: lang_stats,
        total_lines,
        total_code,
        total_comments,
        total_blanks,
    })
}
