//! Configuration-driven project type detection and marker matching.
//!
//! Allows users to define custom project types (such as `jai`, `zig`, or internal tools)
//! with glob/exact/subpath markers and optional default commands, or override/disable
//! built-in project type rules deterministically without modifying Rust source code.

use super::detection::{RootEntries, detect_project_types_from_entries};
use crate::error::PadoError;
use globset::Glob;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[cfg(feature = "serde")]
fn default_true() -> bool {
    true
}

/// User-defined project type rule configured under `[project_types.<name>]` in `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CustomProjectTypeRule {
    /// File/directory markers (exact names, relative subpaths, or `globset` globs like `*.jai`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub markers: Vec<String>,
    /// Optional default commands associated with this project type (`build`, `test`, `run`, etc.).
    #[cfg_attr(feature = "serde", serde(default))]
    pub commands: BTreeMap<String, String>,
    /// Set to `false` to disable a built-in project type with the same name.
    #[cfg_attr(feature = "serde", serde(default = "default_true"))]
    pub enabled: bool,
}

impl Default for CustomProjectTypeRule {
    fn default() -> Self {
        Self {
            markers: Vec::new(),
            commands: BTreeMap::new(),
            enabled: true,
        }
    }
}

/// Validates a map of `[project_types.<name>]` rules for malformed names or invalid glob markers.
pub fn validate_project_type_rules(
    rules: &BTreeMap<String, CustomProjectTypeRule>,
) -> Result<(), PadoError> {
    for (name, rule) in rules {
        if name.trim().is_empty() {
            return Err(PadoError::ConfigParse(
                "project_types contains an empty type name".to_string(),
            ));
        }
        for marker in &rule.markers {
            let trimmed = marker.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                return Err(PadoError::ConfigParse(format!(
                    "project_types.{name} contains an empty marker"
                )));
            }
            if trimmed.contains(['*', '?', '[', '{']) {
                Glob::new(trimmed).map_err(|e| {
                    PadoError::ConfigParse(format!(
                        "project_types.{name} has invalid marker glob '{marker}': {e}"
                    ))
                })?;
            }
        }
    }
    Ok(())
}

/// Collects all active markers from `extra_markers` and enabled `custom_types`.
pub fn collect_effective_markers(
    extra_markers: &[String],
    custom_types: &BTreeMap<String, CustomProjectTypeRule>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(extra_markers.len());
    let mut seen = HashSet::new();

    for m in extra_markers {
        if seen.insert(m.clone()) {
            out.push(m.clone());
        }
    }
    for rule in custom_types.values() {
        if !rule.enabled {
            continue;
        }
        for m in &rule.markers {
            if seen.insert(m.clone()) {
                out.push(m.clone());
            }
        }
    }
    out
}

/// Checks whether any marker in `markers` matches `root` / `entries` (supporting exact names,
/// relative subpaths, and `globset` globs).
pub fn matches_markers(root: &Path, entries: &RootEntries, markers: &[String]) -> bool {
    for marker in markers {
        let trimmed = marker.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('/') {
            if root.join(trimmed).exists() {
                return true;
            }
        } else if trimmed.contains(['*', '?', '[', '{']) {
            if let Ok(glob) = Glob::new(trimmed) {
                let matcher = glob.compile_matcher();
                if entries.iter().any(|name| matcher.is_match(name)) {
                    return true;
                }
            }
        } else if entries.contains(trimmed) {
            return true;
        }
    }
    false
}

/// Detects project type names for `root` using deterministic precedence:
///
/// 1. Explicit per-project `override_language` (e.g. `.pado.toml` `language = "..."`).
/// 2. Enabled custom `[project_types.<name>]` rules whose markers match (sorted by name).
/// 3. Built-in project type rules not disabled (`enabled = false`) or already matched.
pub fn detect_project_type_names(
    root: &Path,
    entries: &RootEntries,
    custom_types: &BTreeMap<String, CustomProjectTypeRule>,
    override_language: Option<&str>,
) -> Vec<String> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();

    // 1. Per-project override language comes first.
    if let Some(lang) = override_language
        && !lang.trim().is_empty()
    {
        let normalized = lang.trim().to_string();
        let lower = normalized.to_ascii_lowercase();
        if seen.insert(lower) {
            result.push(normalized);
        }
    }

    // Build set of disabled built-in type names (case-insensitive).
    let disabled: HashSet<String> = custom_types
        .iter()
        .filter(|(_, rule)| !rule.enabled)
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();

    // 2. Enabled custom project types with matching markers.
    for (name, rule) in custom_types {
        if !rule.enabled || rule.markers.is_empty() {
            continue;
        }
        if matches_markers(root, entries, &rule.markers) {
            let lower = name.to_ascii_lowercase();
            if seen.insert(lower) {
                result.push(name.clone());
            }
        }
    }

    // 3. Built-in project types (unless disabled or already matched).
    for builtin in detect_project_types_from_entries(root, entries) {
        let label = builtin.as_str();
        let lower = label.to_ascii_lowercase();
        if !disabled.contains(&lower) && seen.insert(lower) {
            result.push(label.to_string());
        }
    }

    result
}
