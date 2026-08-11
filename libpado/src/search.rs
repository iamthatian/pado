//! Configurable, deterministic project-wide search presets (including the built-in `todo` preset).
//!
//! Presets expand `{keywords}` into a regex-escaped literal alternation, enforce explicit
//! case sensitivity (never implicit smart-case), and merge global + per-project overrides
//! deterministically.

use crate::error::PadoError;
use globset::Glob;
use std::collections::BTreeMap;

/// Default keywords for the built-in `todo` search preset.
pub const DEFAULT_TODO_KEYWORDS: &[&str] = &["TODO", "FIXME", "BUG", "HACK", "XXX", "NOTE"];

/// Default regex template for the built-in `todo` search preset.
///
/// Matches case-sensitive, colon-terminated annotations with an optional `(scope)` suffix,
/// e.g. `// TODO: ...` or `// FIXME(ian): ...`.
pub const DEFAULT_TODO_PATTERN: &str = r"\b(?P<keyword>{keywords})(?:\([^()\r\n]+\))?[ \t]*:";

/// Partial search preset configuration as written in `config.toml` or `.pado.toml`.
///
/// Unspecified fields (`None`) inherit from lower-precedence layers (built-in -> global -> project).
/// Specified `keywords` lists replace the inherited list rather than silently appending.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SearchPresetConfig {
    #[cfg_attr(feature = "serde", serde(default))]
    pub keywords: Option<Vec<String>>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub pattern: Option<String>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub case_sensitive: Option<bool>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub include: Option<Vec<String>>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub exclude: Option<Vec<String>>,
}

/// Container for `[search]` configuration tables (`[search.presets.<name>]`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SearchConfig {
    #[cfg_attr(feature = "serde", serde(default))]
    pub presets: BTreeMap<String, SearchPresetConfig>,
}

/// Fully resolved, validated search preset ready for deterministic execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSearchPreset {
    pub name: String,
    pub pattern: String,
    pub keywords: Vec<String>,
    pub case_sensitive: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

/// Escapes all Rust regex metacharacters in `literal` so it matches verbatim.
pub fn escape_regex_literal(literal: &str) -> String {
    let mut escaped = String::with_capacity(literal.len());
    for ch in literal.chars() {
        if matches!(
            ch,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// Returns the built-in default configuration for known built-in presets (currently `todo`).
pub fn builtin_search_preset(name: &str) -> Option<SearchPresetConfig> {
    if name == "todo" {
        Some(SearchPresetConfig {
            keywords: Some(
                DEFAULT_TODO_KEYWORDS
                    .iter()
                    .map(|k| (*k).to_string())
                    .collect(),
            ),
            pattern: Some(DEFAULT_TODO_PATTERN.to_string()),
            case_sensitive: Some(true),
            include: Some(Vec::new()),
            exclude: Some(Vec::new()),
        })
    } else {
        None
    }
}

fn merge_preset(base: &mut SearchPresetConfig, overlay: &SearchPresetConfig) {
    if let Some(ref kws) = overlay.keywords {
        base.keywords = Some(kws.clone());
    }
    if let Some(ref pat) = overlay.pattern {
        base.pattern = Some(pat.clone());
    }
    if let Some(cs) = overlay.case_sensitive {
        base.case_sensitive = Some(cs);
    }
    if let Some(ref inc) = overlay.include {
        base.include = Some(inc.clone());
    }
    if let Some(ref exc) = overlay.exclude {
        base.exclude = Some(exc.clone());
    }
}

/// Resolves a named search preset by layering:
/// built-in default -> global `config.toml` -> per-project `.pado.toml` -> CLI keyword override.
pub fn resolve_search_preset(
    name: &str,
    global: Option<&SearchConfig>,
    project: Option<&SearchConfig>,
    keyword_override: Option<&[String]>,
) -> Result<ResolvedSearchPreset, PadoError> {
    let mut found = false;
    let mut merged = SearchPresetConfig::default();

    if let Some(builtin) = builtin_search_preset(name) {
        merge_preset(&mut merged, &builtin);
        found = true;
    }
    if let Some(g) = global.and_then(|c| c.presets.get(name)) {
        merge_preset(&mut merged, g);
        found = true;
    }
    if let Some(p) = project.and_then(|c| c.presets.get(name)) {
        merge_preset(&mut merged, p);
        found = true;
    }

    if !found {
        return Err(PadoError::ConfigParse(format!(
            "unknown search preset '{name}'"
        )));
    }

    let keywords: Vec<String> = if let Some(ov) = keyword_override
        && !ov.is_empty()
    {
        ov.to_vec()
    } else {
        merged.keywords.unwrap_or_default()
    };

    let template = match merged.pattern {
        Some(pat) if !pat.trim().is_empty() => pat,
        _ if !keywords.is_empty() => r"\b(?P<keyword>{keywords})\b".to_string(),
        _ => {
            return Err(PadoError::ConfigParse(format!(
                "search preset '{name}' must define a non-empty 'pattern' or 'keywords'"
            )));
        }
    };

    let pattern = if template.contains("{keywords}") {
        let non_empty: Vec<String> = keywords
            .iter()
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .map(escape_regex_literal)
            .collect();
        if non_empty.is_empty() {
            return Err(PadoError::ConfigParse(format!(
                "search preset '{name}' references {{keywords}} but keyword list is empty"
            )));
        }
        template.replace("{keywords}", &non_empty.join("|"))
    } else {
        template
    };

    let include = merged.include.unwrap_or_default();
    let exclude = merged.exclude.unwrap_or_default();
    for g in include.iter().chain(exclude.iter()) {
        Glob::new(g).map_err(|e| {
            PadoError::ConfigParse(format!(
                "search preset '{name}' has invalid glob '{g}': {e}"
            ))
        })?;
    }

    Ok(ResolvedSearchPreset {
        name: name.to_string(),
        pattern,
        keywords,
        case_sensitive: merged.case_sensitive.unwrap_or(true),
        include,
        exclude,
    })
}

/// Extracts the matching keyword from a matched substring, if the preset defines keywords.
pub fn extract_matched_keyword(
    matched_text: &str,
    keywords: &[String],
    case_sensitive: bool,
) -> Option<String> {
    if keywords.is_empty() {
        return None;
    }
    // Prefer longest keyword match first to avoid prefix shadowing (e.g. FIXIT vs FIX).
    let mut sorted: Vec<&String> = keywords.iter().collect();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.len()));

    for kw in sorted {
        if case_sensitive {
            if matched_text.starts_with(kw.as_str()) || matched_text.contains(kw.as_str()) {
                return Some(kw.clone());
            }
        } else {
            let lower_match = matched_text.to_lowercase();
            let lower_kw = kw.to_lowercase();
            if lower_match.starts_with(&lower_kw) || lower_match.contains(&lower_kw) {
                return Some(kw.clone());
            }
        }
    }
    None
}
