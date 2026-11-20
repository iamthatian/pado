//! Declarative detector registry, extensible identifiers, and multi-dimensional detection results.

use super::detection::RootEntries;
use super::predicates::{
    ManifestCache, MatchRule, StaticManifestPredicate, evaluate_match_rule, match_any_entry_pattern,
};
use super::rules::CustomProjectTypeRule;
use crate::error::PadoError;
use globset::Glob;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Closed set of project dimensions modeled independently by Pado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum DetectorCategory {
    Ecosystem,
    BuildSystem,
    TaskRunner,
    Framework,
    Infrastructure,
    Workspace,
    Vcs,
    Language,
    Generic,
}

impl DetectorCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            DetectorCategory::Ecosystem => "ecosystem",
            DetectorCategory::BuildSystem => "build-system",
            DetectorCategory::TaskRunner => "task-runner",
            DetectorCategory::Framework => "framework",
            DetectorCategory::Infrastructure => "infrastructure",
            DetectorCategory::Workspace => "workspace",
            DetectorCategory::Vcs => "vcs",
            DetectorCategory::Language => "language",
            DetectorCategory::Generic => "generic",
        }
    }
}

impl fmt::Display for DetectorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validated extensible identifier for an ecosystem, build system, framework, or tool.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DetectorId(String);

impl DetectorId {
    pub fn new(id: impl Into<String>) -> Result<Self, PadoError> {
        let raw = id.into();
        validate_detector_id(&raw)?;
        Ok(Self(raw))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for DetectorId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DetectorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Validates a detector identifier (`[a-z0-9][a-z0-9_-]*`).
pub fn validate_detector_id(id: &str) -> Result<(), PadoError> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(PadoError::ConfigParse(
            "detector id must not be empty".to_string(),
        ));
    }
    let bytes = trimmed.as_bytes();
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return Err(PadoError::ConfigParse(format!(
            "detector id '{trimmed}' must start with a lowercase ASCII letter or digit"
        )));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
    {
        return Err(PadoError::ConfigParse(format!(
            "detector id '{trimmed}' may only contain lowercase ASCII letters, digits, '-' and '_'"
        )));
    }
    Ok(())
}

/// Provenance of a detector definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum DetectorSource {
    Builtin,
    UserConfig,
}

impl DetectorSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            DetectorSource::Builtin => "builtin",
            DetectorSource::UserConfig => "user-config",
        }
    }
}

/// Static compile-time detector definition emitted by `build.rs`.
#[derive(Debug, Clone, Copy)]
pub struct StaticDetectorDef {
    pub id: &'static str,
    pub category: DetectorCategory,
    pub root_marker: bool,
    pub priority: i32,
    pub any_files: &'static [&'static str],
    pub all_files: &'static [&'static str],
    pub any_directories: &'static [&'static str],
    pub all_directories: &'static [&'static str],
    pub any_subpaths: &'static [&'static str],
    pub all_subpaths: &'static [&'static str],
    pub not_files: &'static [&'static str],
    pub not_directories: &'static [&'static str],
    pub manifest: &'static [StaticManifestPredicate],
    pub commands: &'static [(&'static str, &'static str, &'static [&'static str])],
}

include!(concat!(env!("OUT_DIR"), "/builtin_detectors.rs"));

#[cfg(feature = "serde")]
fn default_true() -> bool {
    true
}

#[cfg(feature = "serde")]
fn default_priority() -> i32 {
    50
}

#[cfg(feature = "serde")]
fn default_category() -> DetectorCategory {
    DetectorCategory::Ecosystem
}

#[cfg(feature = "serde")]
fn default_source() -> DetectorSource {
    DetectorSource::UserConfig
}

/// Declarative detector definition used for both built-in catalog entries and user
/// `[[detectors]]` entries in `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DetectorDefinition {
    pub id: String,
    #[cfg_attr(feature = "serde", serde(default = "default_category"))]
    pub category: DetectorCategory,
    #[cfg_attr(feature = "serde", serde(default))]
    pub root_marker: bool,
    #[cfg_attr(feature = "serde", serde(default = "default_true"))]
    pub enabled: bool,
    #[cfg_attr(feature = "serde", serde(default = "default_priority"))]
    pub priority: i32,
    #[cfg_attr(feature = "serde", serde(rename = "match", default))]
    pub match_rule: MatchRule,
    /// Direct argv commands (`build = ["jai", "build.jai"]`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub commands: BTreeMap<String, Vec<String>>,
    /// Legacy shell-string commands lowered from `[project_types.<name>.commands]`.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub shell_commands: BTreeMap<String, String>,
    #[cfg_attr(feature = "serde", serde(skip, default = "default_source"))]
    pub source: DetectorSource,
}

impl From<&StaticDetectorDef> for DetectorDefinition {
    fn from(def: &StaticDetectorDef) -> Self {
        let mut commands = BTreeMap::new();
        for &(action, program, args) in def.commands {
            let mut argv = Vec::with_capacity(1 + args.len());
            argv.push(program.to_string());
            argv.extend(args.iter().map(|a| (*a).to_string()));
            commands.insert(action.to_string(), argv);
        }

        Self {
            id: def.id.to_string(),
            category: def.category,
            root_marker: def.root_marker,
            enabled: true,
            priority: def.priority,
            match_rule: MatchRule {
                any_files: def.any_files.iter().map(|s| (*s).to_string()).collect(),
                all_files: def.all_files.iter().map(|s| (*s).to_string()).collect(),
                any_directories: def
                    .any_directories
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                all_directories: def
                    .all_directories
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                any_subpaths: def.any_subpaths.iter().map(|s| (*s).to_string()).collect(),
                all_subpaths: def.all_subpaths.iter().map(|s| (*s).to_string()).collect(),
                not_files: def.not_files.iter().map(|s| (*s).to_string()).collect(),
                not_directories: def
                    .not_directories
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                manifest: def
                    .manifest
                    .iter()
                    .map(|m| m.to_owned_predicate())
                    .collect(),
            },
            commands,
            shell_commands: BTreeMap::new(),
            source: DetectorSource::Builtin,
        }
    }
}

/// Validates user-supplied `[[detectors]]` definitions.
pub fn validate_detector_definitions(defs: &[DetectorDefinition]) -> Result<(), PadoError> {
    for def in defs {
        validate_detector_id(&def.id)?;
        for pat in def
            .match_rule
            .any_files
            .iter()
            .chain(&def.match_rule.all_files)
            .chain(&def.match_rule.any_directories)
            .chain(&def.match_rule.all_directories)
            .chain(&def.match_rule.not_files)
            .chain(&def.match_rule.not_directories)
        {
            let trimmed = pat.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                return Err(PadoError::ConfigParse(format!(
                    "detector '{}' contains an empty pattern",
                    def.id
                )));
            }
            if trimmed.contains(['*', '?', '[', '{']) {
                Glob::new(trimmed).map_err(|e| {
                    PadoError::ConfigParse(format!(
                        "detector '{}' has invalid glob '{pat}': {e}",
                        def.id
                    ))
                })?;
            }
        }
        for (action, argv) in &def.commands {
            if argv.is_empty() {
                return Err(PadoError::ConfigParse(format!(
                    "detector '{}' command '{}' must specify at least a program",
                    def.id, action
                )));
            }
        }
    }
    Ok(())
}

/// Single piece of detection evidence explaining why a detector matched.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DetectionEvidence {
    pub id: String,
    pub category: DetectorCategory,
    pub marker: String,
    pub reason: String,
}

/// Structured, multi-dimensional detection output for a project root.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DetectionResult {
    pub root: PathBuf,
    pub vcs: Option<crate::vcs::Vcs>,
    pub ecosystems: Vec<String>,
    pub build_systems: Vec<String>,
    pub task_runners: Vec<String>,
    pub frameworks: Vec<String>,
    pub infrastructure: Vec<String>,
    pub languages: Vec<String>,
    pub workspaces: Vec<String>,
    pub generic: Vec<String>,
    pub evidence: Vec<DetectionEvidence>,
}

impl DetectionResult {
    /// Returns all matched detector IDs across primary dimensions in deterministic order.
    pub fn all_ids(&self) -> Vec<&str> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for id in self
            .languages
            .iter()
            .chain(&self.ecosystems)
            .chain(&self.build_systems)
            .chain(&self.frameworks)
            .chain(&self.infrastructure)
            .chain(&self.task_runners)
            .chain(&self.workspaces)
            .chain(&self.generic)
        {
            if seen.insert(id.as_str()) {
                out.push(id.as_str());
            }
        }
        out
    }

    pub fn has_ecosystem(&self, id: &str) -> bool {
        self.ecosystems
            .iter()
            .any(|e| e.eq_ignore_ascii_case(id))
    }

    pub fn has_build_system(&self, id: &str) -> bool {
        self.build_systems
            .iter()
            .any(|b| b.eq_ignore_ascii_case(id))
    }

    pub fn has_workspace(&self, id: &str) -> bool {
        self.workspaces
            .iter()
            .any(|w| w.eq_ignore_ascii_case(id))
    }

    pub fn has_infrastructure(&self, id: &str) -> bool {
        self.infrastructure
            .iter()
            .any(|i| i.eq_ignore_ascii_case(id))
    }

    pub fn has_any(&self, id: &str) -> bool {
        self.all_ids().iter().any(|x| x.eq_ignore_ascii_case(id))
            || self
                .vcs
                .map(|v| v.as_str().eq_ignore_ascii_case(id))
                .unwrap_or(false)
    }
}

/// Registry combining built-in declarative definitions with user-defined detectors.
#[derive(Debug, Clone)]
pub struct DetectorRegistry {
    detectors: Vec<DetectorDefinition>,
}

impl Default for DetectorRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

impl DetectorRegistry {
    /// Builds the default registry containing all built-in declarative definitions.
    pub fn builtin() -> Self {
        let detectors: Vec<DetectorDefinition> =
            BUILTIN_DETECTORS.iter().map(DetectorDefinition::from).collect();
        Self { detectors }
    }

    /// Builds a registry merging built-in definitions with user `[[detectors]]` and legacy
    /// `[project_types.<name>]` rules.
    pub fn with_user_config(
        user_detectors: &[DetectorDefinition],
        legacy_custom_types: &BTreeMap<String, CustomProjectTypeRule>,
    ) -> Result<Self, PadoError> {
        validate_detector_definitions(user_detectors)?;
        let mut reg = Self::builtin();

        // Apply `[[detectors]]` overrides/additions.
        for user in user_detectors {
            let mut def = user.clone();
            def.source = DetectorSource::UserConfig;
            if let Some(existing) = reg
                .detectors
                .iter_mut()
                .find(|d| d.id.eq_ignore_ascii_case(&def.id))
            {
                if !def.enabled {
                    existing.enabled = false;
                } else {
                    *existing = def;
                }
            } else {
                reg.detectors.push(def);
            }
        }

        // Lower legacy `[project_types.<name>]` rules for backward compatibility.
        for (name, rule) in legacy_custom_types {
            let lower = name.to_ascii_lowercase();
            if !rule.enabled {
                for existing in reg.detectors.iter_mut() {
                    if existing.id.eq_ignore_ascii_case(&lower) {
                        existing.enabled = false;
                    }
                }
                continue;
            }
            if rule.markers.is_empty() && rule.commands.is_empty() {
                continue;
            }
            let mut match_rule = MatchRule::default();
            for marker in &rule.markers {
                let trimmed = marker.trim().trim_end_matches('/');
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed.contains('/') {
                    match_rule.any_subpaths.push(trimmed.to_string());
                } else {
                    match_rule.any_files.push(trimmed.to_string());
                }
            }
            let def = DetectorDefinition {
                id: name.clone(),
                category: DetectorCategory::Ecosystem,
                root_marker: true,
                enabled: true,
                priority: 110,
                match_rule,
                commands: BTreeMap::new(),
                shell_commands: rule.commands.clone(),
                source: DetectorSource::UserConfig,
            };
            if let Some(existing) = reg
                .detectors
                .iter_mut()
                .find(|d| d.id.eq_ignore_ascii_case(&lower))
            {
                *existing = def;
            } else {
                reg.detectors.push(def);
            }
        }

        Ok(reg)
    }

    /// Returns all registered definitions (built-in + user-configured).
    pub fn definitions(&self) -> &[DetectorDefinition] {
        &self.detectors
    }

    /// Checks whether `root` qualifies as a project root according to enabled
    /// `root_marker = true` detectors, VCS markers, or explicit `extra_markers`.
    pub fn is_project_root(
        &self,
        root: &Path,
        entries: &RootEntries,
        extra_markers: &[String],
    ) -> bool {
        if crate::vcs::has_any_vcs_marker(entries) {
            return true;
        }

        for marker in extra_markers {
            let trimmed = marker.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.contains('/') {
                if root.join(trimmed).exists() {
                    return true;
                }
            } else if match_any_entry_pattern(entries, trimmed).is_some() {
                return true;
            }
        }

        let mut cache = ManifestCache::new();
        for det in &self.detectors {
            if !det.enabled || !det.root_marker {
                continue;
            }
            if evaluate_match_rule(root, entries, &det.match_rule, &mut cache).is_some() {
                return true;
            }
        }

        false
    }

    /// Runs full multi-dimensional detection on `root`.
    pub fn detect(&self, root: &Path) -> io::Result<DetectionResult> {
        let entries = RootEntries::scan(root)?;
        Ok(self.detect_from_entries(root, &entries))
    }

    /// Runs full multi-dimensional detection from a pre-scanned [`RootEntries`] snapshot.
    pub fn detect_from_entries(&self, root: &Path, entries: &RootEntries) -> DetectionResult {
        let vcs = crate::vcs::detect_from_entries(entries);
        let mut cache = ManifestCache::new();

        let mut ecosystems = Vec::new();
        let mut build_systems = Vec::new();
        let mut task_runners = Vec::new();
        let mut frameworks = Vec::new();
        let mut infrastructure = Vec::new();
        let mut languages = Vec::new();
        let mut workspaces = Vec::new();
        let mut generic = Vec::new();
        let mut evidence = Vec::new();

        if let Some(vcs_kind) = vcs {
            evidence.push(DetectionEvidence {
                id: vcs_kind.as_str().to_string(),
                category: DetectorCategory::Vcs,
                marker: vcs_marker_name(vcs_kind).to_string(),
                reason: format!("detected {} repository marker", vcs_kind.display_name()),
            });
        }

        // Evaluate enabled detectors in descending priority order (ties preserve catalog order).
        let mut ordered: Vec<&DetectorDefinition> =
            self.detectors.iter().filter(|d| d.enabled).collect();
        ordered.sort_by_key(|a| std::cmp::Reverse(a.priority));

        for det in ordered {
            if let Some(hit) = evaluate_match_rule(root, entries, &det.match_rule, &mut cache) {
                // Normalize `bun-lock` display ID to `bun` without duplicating if `bun` already matched.
                let canonical_id = if det.id == "bun-lock" {
                    "bun"
                } else {
                    det.id.as_str()
                };

                let bucket = match det.category {
                    DetectorCategory::Ecosystem => &mut ecosystems,
                    DetectorCategory::BuildSystem => &mut build_systems,
                    DetectorCategory::TaskRunner => &mut task_runners,
                    DetectorCategory::Framework => &mut frameworks,
                    DetectorCategory::Infrastructure => &mut infrastructure,
                    DetectorCategory::Language => &mut languages,
                    DetectorCategory::Workspace => &mut workspaces,
                    DetectorCategory::Generic => &mut generic,
                    DetectorCategory::Vcs => continue,
                };

                if !bucket.iter().any(|x| x == canonical_id) {
                    bucket.push(canonical_id.to_string());
                    evidence.push(DetectionEvidence {
                        id: canonical_id.to_string(),
                        category: det.category,
                        marker: hit.marker,
                        reason: hit.reason,
                    });
                }
            }
        }

        DetectionResult {
            root: root.to_path_buf(),
            vcs,
            ecosystems,
            build_systems,
            task_runners,
            frameworks,
            infrastructure,
            languages,
            workspaces,
            generic,
            evidence,
        }
    }

    /// Finds the highest-priority matched detector that defines a command for `action_name`.
    pub fn find_command_for(
        &self,
        root: &Path,
        entries: &RootEntries,
        action_name: &str,
    ) -> Option<(&DetectorDefinition, DetectorCommand<'_>)> {
        let mut cache = ManifestCache::new();
        let mut ordered: Vec<&DetectorDefinition> =
            self.detectors.iter().filter(|d| d.enabled).collect();
        ordered.sort_by_key(|a| std::cmp::Reverse(a.priority));

        for det in ordered {
            let has_direct = det.commands.get(action_name);
            let has_shell = det.shell_commands.get(action_name);
            if has_direct.is_none() && has_shell.is_none() {
                continue;
            }
            if evaluate_match_rule(root, entries, &det.match_rule, &mut cache).is_some() {
                if let Some(argv) = has_direct {
                    return Some((det, DetectorCommand::Direct(argv)));
                }
                if let Some(script) = has_shell {
                    return Some((det, DetectorCommand::Shell(script)));
                }
            }
        }
        None
    }
}

/// Command entry attached to a matched [`DetectorDefinition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectorCommand<'a> {
    Direct(&'a [String]),
    Shell(&'a str),
}

fn vcs_marker_name(vcs: crate::vcs::Vcs) -> &'static str {
    match vcs {
        crate::vcs::Vcs::Git => ".git",
        crate::vcs::Vcs::Mercurial => ".hg",
        crate::vcs::Vcs::Jujutsu => ".jj",
        crate::vcs::Vcs::Subversion => ".svn",
        crate::vcs::Vcs::Fossil => ".fslckout",
        crate::vcs::Vcs::Sapling => ".sl",
    }
}

/// Convenience helper: runs built-in multi-dimensional detection on `root`.
pub fn detect_project(root: &Path) -> io::Result<DetectionResult> {
    DetectorRegistry::builtin().detect(root)
}
