//! Deterministic, bounded predicate evaluation for project detection.
//!
//! Supports exact file/directory checks, `globset` filename/directory globs, relative
//! subpaths, boolean combinations (`all`, `any`, `not`), and bounded lazy structured
//! manifest checks (JSON, TOML, YAML) without invoking external processes or network I/O.

use super::detection::RootEntries;
use globset::Glob;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Maximum bytes read from any single manifest file during detection (256 KiB).
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// Structured manifest predicate evaluated lazily on a bounded read of a manifest file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "kebab-case"))]
pub enum ManifestPredicate {
    /// Checks that a JSON file has a given dotted object key path (e.g. `workspaces`).
    JsonHas { file: String, path: String },
    /// Checks that a TOML file has a given dotted table/key path (e.g. `tool.poetry`).
    TomlHas { file: String, path: String },
    /// Checks that a TOML file has a string key equal to `value`.
    TomlEq {
        file: String,
        path: String,
        value: String,
    },
    /// Checks that a YAML file has a given top-level key (e.g. `packages`).
    YamlHas { file: String, path: String },
}

/// Static equivalent of [`ManifestPredicate`] emitted by `build.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticManifestPredicate {
    JsonHas {
        file: &'static str,
        path: &'static str,
    },
    TomlHas {
        file: &'static str,
        path: &'static str,
    },
    TomlEq {
        file: &'static str,
        path: &'static str,
        value: &'static str,
    },
    YamlHas {
        file: &'static str,
        path: &'static str,
    },
}

impl StaticManifestPredicate {
    pub fn to_owned_predicate(self) -> ManifestPredicate {
        match self {
            StaticManifestPredicate::JsonHas { file, path } => ManifestPredicate::JsonHas {
                file: file.to_string(),
                path: path.to_string(),
            },
            StaticManifestPredicate::TomlHas { file, path } => ManifestPredicate::TomlHas {
                file: file.to_string(),
                path: path.to_string(),
            },
            StaticManifestPredicate::TomlEq { file, path, value } => ManifestPredicate::TomlEq {
                file: file.to_string(),
                path: path.to_string(),
                value: value.to_string(),
            },
            StaticManifestPredicate::YamlHas { file, path } => ManifestPredicate::YamlHas {
                file: file.to_string(),
                path: path.to_string(),
            },
        }
    }
}

/// Declarative match specification for a detector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MatchRule {
    /// At least one matching file (exact name or `globset` pattern).
    #[cfg_attr(feature = "serde", serde(default))]
    pub any_files: Vec<String>,
    /// All listed file patterns must match.
    #[cfg_attr(feature = "serde", serde(default))]
    pub all_files: Vec<String>,
    /// At least one matching directory (exact name or `globset` pattern).
    #[cfg_attr(feature = "serde", serde(default))]
    pub any_directories: Vec<String>,
    /// All listed directory patterns must match.
    #[cfg_attr(feature = "serde", serde(default))]
    pub all_directories: Vec<String>,
    /// At least one relative subpath must exist under the root (e.g. `debian/control`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub any_subpaths: Vec<String>,
    /// All listed relative subpaths must exist under the root.
    #[cfg_attr(feature = "serde", serde(default))]
    pub all_subpaths: Vec<String>,
    /// Negative file patterns: if any matches, the rule fails.
    #[cfg_attr(feature = "serde", serde(default))]
    pub not_files: Vec<String>,
    /// Negative directory patterns: if any matches, the rule fails.
    #[cfg_attr(feature = "serde", serde(default))]
    pub not_directories: Vec<String>,
    /// Structured manifest predicates (all must succeed).
    #[cfg_attr(feature = "serde", serde(default))]
    pub manifest: Vec<ManifestPredicate>,
}

impl MatchRule {
    pub fn is_empty(&self) -> bool {
        self.any_files.is_empty()
            && self.all_files.is_empty()
            && self.any_directories.is_empty()
            && self.all_directories.is_empty()
            && self.any_subpaths.is_empty()
            && self.all_subpaths.is_empty()
            && self.manifest.is_empty()
    }
}

/// Evidence produced when a [`MatchRule`] succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchHit {
    pub marker: String,
    pub reason: String,
}

/// Per-root bounded file cache to avoid reading the same manifest multiple times
/// across different detectors during a single detection pass.
#[derive(Debug, Default)]
pub struct ManifestCache {
    files: HashMap<String, Option<String>>,
}

impl ManifestCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lazily reads `root.join(rel_path)` up to [`MAX_MANIFEST_BYTES`].
    pub fn read_bounded(&mut self, root: &Path, rel_path: &str) -> Option<&str> {
        if !self.files.contains_key(rel_path) {
            let content = read_file_bounded(&root.join(rel_path), MAX_MANIFEST_BYTES);
            self.files.insert(rel_path.to_string(), content);
        }
        self.files.get(rel_path).and_then(|opt| opt.as_deref())
    }
}

fn read_file_bounded(path: &Path, limit: usize) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    let mut handle = file.take(limit as u64);
    handle.read_to_end(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

#[inline]
fn is_glob_pattern(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', '{'])
}

/// Finds the first matching file name in `entries` for an exact name or glob pattern.
pub fn match_file_pattern(entries: &RootEntries, pattern: &str) -> Option<String> {
    let trimmed = pattern.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if is_glob_pattern(trimmed) {
        let glob = Glob::new(trimmed).ok()?;
        let matcher = glob.compile_matcher();
        let mut matched: Vec<&str> = entries
            .files()
            .filter(|name| matcher.is_match(name))
            .collect();
        matched.sort_unstable();
        matched.into_iter().next().map(str::to_string)
    } else if entries.contains_file(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Finds the first matching directory name in `entries` for an exact name or glob pattern.
pub fn match_dir_pattern(entries: &RootEntries, pattern: &str) -> Option<String> {
    let trimmed = pattern.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if is_glob_pattern(trimmed) {
        let glob = Glob::new(trimmed).ok()?;
        let matcher = glob.compile_matcher();
        let mut matched: Vec<&str> = entries
            .dirs()
            .filter(|name| matcher.is_match(name))
            .collect();
        matched.sort_unstable();
        matched.into_iter().next().map(str::to_string)
    } else if entries.contains_dir(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Finds the first matching entry name (file or directory) for an exact name or glob pattern.
pub fn match_any_entry_pattern(entries: &RootEntries, pattern: &str) -> Option<String> {
    let trimmed = pattern.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if is_glob_pattern(trimmed) {
        let glob = Glob::new(trimmed).ok()?;
        let matcher = glob.compile_matcher();
        let mut matched: Vec<&str> = entries
            .iter()
            .filter(|name| matcher.is_match(name))
            .collect();
        matched.sort_unstable();
        matched.into_iter().next().map(str::to_string)
    } else if entries.contains(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn subpath_exists(root: &Path, entries: &RootEntries, rel_subpath: &str) -> bool {
    let trimmed = rel_subpath.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    let Some(first) = trimmed.split('/').next() else {
        return false;
    };
    if !entries.contains(first) {
        return false;
    }
    root.join(trimmed).exists()
}

/// Evaluates a [`MatchRule`] deterministically against `root` and `entries`.
pub fn evaluate_match_rule(
    root: &Path,
    entries: &RootEntries,
    rule: &MatchRule,
    cache: &mut ManifestCache,
) -> Option<MatchHit> {
    if rule.is_empty() {
        return None;
    }

    // 1. Negative predicates short-circuit immediately.
    for pat in &rule.not_files {
        if match_file_pattern(entries, pat).is_some() {
            return None;
        }
    }
    for pat in &rule.not_directories {
        if match_dir_pattern(entries, pat).is_some() {
            return None;
        }
    }

    let mut first_hit: Option<MatchHit> = None;

    // 2. All-required clauses.
    for pat in &rule.all_files {
        let matched = match_file_pattern(entries, pat)?;
        if first_hit.is_none() {
            first_hit = Some(MatchHit {
                reason: format!("matched required file '{matched}'"),
                marker: matched,
            });
        }
    }

    for pat in &rule.all_directories {
        let matched = match_dir_pattern(entries, pat)?;
        if first_hit.is_none() {
            first_hit = Some(MatchHit {
                reason: format!("matched required directory '{matched}'"),
                marker: matched,
            });
        }
    }

    for sub in &rule.all_subpaths {
        if !subpath_exists(root, entries, sub) {
            return None;
        }
        if first_hit.is_none() {
            first_hit = Some(MatchHit {
                reason: format!("matched required subpath '{sub}'"),
                marker: sub.clone(),
            });
        }
    }

    // 3. Any-of clauses: if any of `any_files`, `any_directories`, `any_subpaths` are
    //    specified, at least one across the `any_*` group must match.
    let has_any_clause = !rule.any_files.is_empty()
        || !rule.any_directories.is_empty()
        || !rule.any_subpaths.is_empty();

    if has_any_clause {
        let mut any_hit: Option<MatchHit> = None;
        for pat in &rule.any_files {
            if let Some(matched) = match_file_pattern(entries, pat) {
                any_hit = Some(MatchHit {
                    reason: format!("matched file '{matched}'"),
                    marker: matched,
                });
                break;
            }
        }
        if any_hit.is_none() {
            for pat in &rule.any_directories {
                if let Some(matched) = match_dir_pattern(entries, pat) {
                    any_hit = Some(MatchHit {
                        reason: format!("matched directory '{matched}'"),
                        marker: matched,
                    });
                    break;
                }
            }
        }
        if any_hit.is_none() {
            for sub in &rule.any_subpaths {
                if subpath_exists(root, entries, sub) {
                    any_hit = Some(MatchHit {
                        reason: format!("matched subpath '{sub}'"),
                        marker: sub.clone(),
                    });
                    break;
                }
            }
        }
        let hit = any_hit?;
        if first_hit.is_none() {
            first_hit = Some(hit);
        }
    }

    // 4. Structured manifest predicates (all must succeed).
    for pred in &rule.manifest {
        let hit = evaluate_manifest_predicate(root, entries, pred, cache)?;
        if first_hit.is_none() {
            first_hit = Some(hit);
        }
    }

    first_hit
}

/// Evaluates a single [`ManifestPredicate`] using bounded lazy file reads.
pub fn evaluate_manifest_predicate(
    root: &Path,
    entries: &RootEntries,
    pred: &ManifestPredicate,
    cache: &mut ManifestCache,
) -> Option<MatchHit> {
    match pred {
        ManifestPredicate::JsonHas { file, path } => {
            if !entries.contains_file(file) && !file.contains('/') {
                return None;
            }
            let content = cache.read_bounded(root, file)?;
            if json_has_key_path(content, path) {
                Some(MatchHit {
                    marker: format!("{file}:{path}"),
                    reason: format!("matched JSON key '{path}' in '{file}'"),
                })
            } else {
                None
            }
        }
        ManifestPredicate::TomlHas { file, path } => {
            if !entries.contains_file(file) && !file.contains('/') {
                return None;
            }
            let content = cache.read_bounded(root, file)?;
            if toml_has_key_path(content, path) {
                Some(MatchHit {
                    marker: format!("{file}:{path}"),
                    reason: format!("matched TOML key '{path}' in '{file}'"),
                })
            } else {
                None
            }
        }
        ManifestPredicate::TomlEq { file, path, value } => {
            if !entries.contains_file(file) && !file.contains('/') {
                return None;
            }
            let content = cache.read_bounded(root, file)?;
            if toml_key_equals(content, path, value) {
                Some(MatchHit {
                    marker: format!("{file}:{path}={value}"),
                    reason: format!("matched TOML key '{path} = \"{value}\"' in '{file}'"),
                })
            } else {
                None
            }
        }
        ManifestPredicate::YamlHas { file, path } => {
            if !entries.contains_file(file) && !file.contains('/') {
                return None;
            }
            let content = cache.read_bounded(root, file)?;
            if yaml_has_top_level_key(content, path) {
                Some(MatchHit {
                    marker: format!("{file}:{path}"),
                    reason: format!("matched YAML key '{path}' in '{file}'"),
                })
            } else {
                None
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Deterministic, zero-dependency structural manifest checkers
// ---------------------------------------------------------------------------

/// Checks whether a JSON document contains a dotted object key path (e.g. `"workspaces"`
/// or `"scripts.build"`). Properly skips string literals so keys mentioned inside string
/// values (like `"description": "uses \"workspaces\""`) never produce false positives.
pub fn json_has_key_path(input: &str, dotted_path: &str) -> bool {
    let segments: Vec<&str> = dotted_path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return false;
    }
    let mut parser = MiniJsonParser::new(input);
    parser.skip_ws();
    parser.has_path(&segments)
}

struct MiniJsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> MiniJsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() != Some(b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = self.peek()?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            // Advance past 4 hex digits if present
                            let end = (self.pos + 4).min(self.bytes.len());
                            self.pos = end;
                        }
                        other => out.push(other as char),
                    }
                }
                other => out.push(other as char),
            }
        }
        None
    }

    fn skip_value(&mut self) -> bool {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_string().is_some(),
            Some(b'{') => self.skip_object(),
            Some(b'[') => self.skip_array(),
            Some(b't') => self.consume_literal(b"true"),
            Some(b'f') => self.consume_literal(b"false"),
            Some(b'n') => self.consume_literal(b"null"),
            Some(b'-' | b'0'..=b'9') => {
                while let Some(b) = self.peek() {
                    if matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn consume_literal(&mut self, lit: &[u8]) -> bool {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn skip_object(&mut self) -> bool {
        if self.peek() != Some(b'{') {
            return false;
        }
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return true;
        }
        loop {
            if self.parse_string().is_none() {
                return false;
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return false;
            }
            self.pos += 1;
            if !self.skip_value() {
                return false;
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b'}') => {
                    self.pos += 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn skip_array(&mut self) -> bool {
        if self.peek() != Some(b'[') {
            return false;
        }
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return true;
        }
        loop {
            if !self.skip_value() {
                return false;
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b']') => {
                    self.pos += 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn has_path(&mut self, segments: &[&str]) -> bool {
        if segments.is_empty() {
            return true;
        }
        self.skip_ws();
        if self.peek() != Some(b'{') {
            return false;
        }
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return false;
        }
        loop {
            let Some(key) = self.parse_string() else {
                return false;
            };
            self.skip_ws();
            if self.peek() != Some(b':') {
                return false;
            }
            self.pos += 1;
            self.skip_ws();

            if key == segments[0] {
                if segments.len() == 1 {
                    // Reject explicit `null` for existence checks like `"workspaces": null`
                    return !self.bytes[self.pos..].starts_with(b"null");
                }
                return self.has_path(&segments[1..]);
            }

            if !self.skip_value() {
                return false;
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b'}') => {
                    self.pos += 1;
                    return false;
                }
                _ => return false,
            }
        }
    }
}

/// Checks whether a TOML document defines a given dotted table or key path
/// (e.g. `"workspace"`, `"tool.poetry"`, `"tool.uv.workspace"`).
pub fn toml_has_key_path(input: &str, dotted_path: &str) -> bool {
    let target = dotted_path.trim();
    if target.is_empty() {
        return false;
    }

    #[cfg(feature = "config")]
    if let Ok(val) = toml::from_str::<toml::Value>(input) {
        let mut cur = &val;
        for seg in target.split('.') {
            let Some(next) = cur.get(seg) else {
                return false;
            };
            cur = next;
        }
        return true;
    }

    // Structural fallback when `config` feature is disabled.
    let mut current_section = String::new();
    for raw_line in input.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let header = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .replace(' ', "");
            current_section = header;
            if current_section == target || current_section.starts_with(&format!("{target}.")) {
                return true;
            }
            continue;
        }
        if let Some((lhs, _)) = line.split_once('=') {
            let key = lhs.trim().trim_matches('"').trim_matches('\'');
            let full = if current_section.is_empty() {
                key.to_string()
            } else {
                format!("{current_section}.{key}")
            };
            if full == target || full.starts_with(&format!("{target}.")) {
                return true;
            }
        }
    }
    false
}

/// Checks whether a TOML document defines a string key equal to `expected`.
pub fn toml_key_equals(input: &str, dotted_path: &str, expected: &str) -> bool {
    let target = dotted_path.trim();
    if target.is_empty() {
        return false;
    }

    #[cfg(feature = "config")]
    if let Ok(val) = toml::from_str::<toml::Value>(input) {
        let mut cur = &val;
        for seg in target.split('.') {
            let Some(next) = cur.get(seg) else {
                return false;
            };
            cur = next;
        }
        return cur.as_str() == Some(expected);
    }

    let mut current_section = String::new();
    for raw_line in input.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .replace(' ', "");
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            let key = lhs.trim().trim_matches('"').trim_matches('\'');
            let full = if current_section.is_empty() {
                key.to_string()
            } else {
                format!("{current_section}.{key}")
            };
            if full == target {
                let val = rhs.trim().trim_matches('"').trim_matches('\'');
                return val == expected;
            }
        }
    }
    false
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

/// Checks whether a YAML file has a given top-level key (e.g. `packages`).
pub fn yaml_has_top_level_key(input: &str, key: &str) -> bool {
    let target = key.trim();
    if target.is_empty() {
        return false;
    }
    for line in input.lines() {
        if line.starts_with(' ') || line.starts_with('\t') || line.starts_with('#') {
            continue;
        }
        let trimmed = line.trim_end();
        if let Some(rest) = trimmed.strip_prefix(target)
            && rest.trim_start().starts_with(':')
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_has_key_ignores_strings_and_null() {
        let pkg_false =
            r#"{ "name": "demo", "description": "supports \"workspaces\" conceptually" }"#;
        assert!(!json_has_key_path(pkg_false, "workspaces"));

        let pkg_null = r#"{ "name": "demo", "workspaces": null }"#;
        assert!(!json_has_key_path(pkg_null, "workspaces"));

        let pkg_true = r#"{ "name": "demo", "workspaces": ["packages/*"] }"#;
        assert!(json_has_key_path(pkg_true, "workspaces"));

        let pkg_nested = r#"{ "scripts": { "build": "tsc" } }"#;
        assert!(json_has_key_path(pkg_nested, "scripts.build"));
        assert!(!json_has_key_path(pkg_nested, "scripts.test"));
    }

    #[test]
    fn toml_has_key_handles_sections_and_comments() {
        let pyproject = r#"
# [tool.poetry]
[project]
name = "demo"

[tool.uv.workspace]
members = ["crates/*"]
"#;
        assert!(!toml_has_key_path(pyproject, "tool.poetry"));
        assert!(toml_has_key_path(pyproject, "tool.uv"));
        assert!(toml_has_key_path(pyproject, "tool.uv.workspace"));
        assert!(toml_key_equals(pyproject, "project.name", "demo"));
        assert!(!toml_key_equals(pyproject, "project.name", "other"));
    }

    #[test]
    fn yaml_has_top_level_key_checks_indentation() {
        let yaml = "# packages:\nfoo:\n  packages: [a]\npackages:\n  - 'apps/*'\n";
        assert!(yaml_has_top_level_key(yaml, "packages"));
        assert!(!yaml_has_top_level_key(yaml, "other"));
    }
}
