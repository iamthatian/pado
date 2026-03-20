use globset::{Glob, GlobSetBuilder};
use libpado::PROJECT_FILES;
use libpado::PadoError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlobalConfig {
    #[serde(default)]
    pub markers: MarkersConfig,

    #[serde(default)]
    pub defaults: DefaultsConfig,

    #[serde(default)]
    pub indexing: IndexingConfig,

    #[serde(default)]
    pub prompt: PromptConfig,

    #[serde(default)]
    pub behavior: BehaviorConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MarkersConfig {
    #[serde(default)]
    pub additional: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultsConfig {
    #[serde(default = "default_sort_order")]
    pub sort_order: String,

    #[serde(default = "default_recent_limit")]
    pub recent_limit: usize,

    #[serde(default = "default_max_age")]
    pub max_age: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexingConfig {
    #[serde(default = "default_indexing_method")]
    pub method: String,

    #[serde(default)]
    pub ignore_patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptConfig {
    #[serde(default = "default_prompt_format")]
    pub format: String,

    #[serde(default)]
    pub show_full_path: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BehaviorConfig {
    #[serde(default)]
    pub auto_star_on_add: bool,

    #[serde(default = "default_auto_add")]
    pub auto_add_on_cd: bool,

    #[serde(default = "default_require_confirmation")]
    pub require_confirmation_on_clear: bool,

    #[serde(default)]
    pub exclude_dirs: Vec<String>,
}

fn default_sort_order() -> String {
    "frecency".to_string()
}
fn default_recent_limit() -> usize {
    10
}
fn default_max_age() -> f64 {
    10000.0
}
fn default_indexing_method() -> String {
    "native".to_string()
}
fn default_prompt_format() -> String {
    "{name}:{type}".to_string()
}
fn default_auto_add() -> bool {
    true
}
fn default_require_confirmation() -> bool {
    true
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            sort_order: default_sort_order(),
            recent_limit: default_recent_limit(),
            max_age: default_max_age(),
        }
    }
}

impl Default for IndexingConfig {
    fn default() -> Self {
        Self {
            method: default_indexing_method(),
            ignore_patterns: Vec::new(),
        }
    }
}

impl Default for PromptConfig {
    fn default() -> Self {
        Self {
            format: default_prompt_format(),
            show_full_path: false,
        }
    }
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            auto_star_on_add: false,
            auto_add_on_cd: default_auto_add(),
            require_confirmation_on_clear: default_require_confirmation(),
            exclude_dirs: Vec::new(),
        }
    }
}

impl GlobalConfig {
    pub fn load() -> Result<GlobalConfig, PadoError> {
        let config_path = get_global_config_path()?;

        if !config_path.exists() {
            return Ok(GlobalConfig::default());
        }

        let contents = fs::read_to_string(&config_path)?;
        let config: GlobalConfig = toml::from_str(&contents)
            .map_err(|e| PadoError::ConfigParse(format!("global config: {}", e)))?;

        Ok(config)
    }

    pub fn save(&self) -> Result<(), PadoError> {
        let config_path = get_global_config_path()?;

        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let contents = toml::to_string_pretty(self)
            .map_err(|e| PadoError::SerializationError(format!("global config: {}", e)))?;

        fs::write(&config_path, contents)?;
        Ok(())
    }

    pub fn get_all_markers(&self) -> Vec<&str> {
        let mut markers: Vec<&str> = PROJECT_FILES.iter().copied().collect();
        markers.extend(self.markers.additional.iter().map(|s| s.as_str()));
        markers
    }

    pub fn format_prompt(&self, name: &str, project_type: &str, path: &str) -> String {
        self.prompt
            .format
            .replace("{name}", name)
            .replace("{type}", project_type)
            .replace("{path}", path)
    }

    /// Returns `PADO_MAXAGE` if valid and positive, otherwise `self.defaults.max_age`.
    pub fn effective_max_age(&self) -> f64 {
        env::var("PADO_MAXAGE")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.defaults.max_age)
    }

    /// Merges configured `exclude_dirs` with `PADO_EXCLUDE_DIRS`.
    pub fn effective_exclude_dirs(&self) -> Vec<String> {
        let mut patterns = self.behavior.exclude_dirs.clone();
        if let Ok(raw) = env::var("PADO_EXCLUDE_DIRS") {
            let sep = if cfg!(windows) { ';' } else { ':' };
            for part in raw.split(sep) {
                let trimmed = part.trim();
                if !trimmed.is_empty() {
                    patterns.push(trimmed.to_string());
                }
            }
        }
        patterns
    }
}

fn expand_tilde(pattern: &str) -> String {
    if pattern == "~" {
        if let Some(home) = dirs::home_dir() {
            return home.to_string_lossy().to_string();
        }
    } else if let Some(rest) = pattern.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest).to_string_lossy().to_string();
    }
    pattern.to_string()
}

/// Checks whether `path` matches any exclusion directory or glob pattern.
pub fn is_excluded(path: &Path, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }

    let mut builder = GlobSetBuilder::new();
    let mut prefix_paths: Vec<PathBuf> = Vec::new();

    for raw in patterns {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let expanded = expand_tilde(trimmed);
        if let Ok(glob) = Glob::new(&expanded) {
            builder.add(glob);
        }
        if !expanded.contains(['*', '?', '[', '{']) {
            let p = PathBuf::from(&expanded);
            if let Ok(canon) = p.canonicalize() {
                prefix_paths.push(canon);
            }
            prefix_paths.push(p);
        }
    }

    let glob_set = builder.build().ok();
    let canonical = path.canonicalize().ok();
    let candidates: Vec<&Path> = match canonical.as_deref() {
        Some(c) if c != path => vec![path, c],
        _ => vec![path],
    };

    for candidate in candidates {
        if prefix_paths.iter().any(|p| candidate.starts_with(p)) {
            return true;
        }
        if let Some(ref set) = glob_set
            && set.is_match(candidate)
        {
            return true;
        }
    }

    false
}

pub fn get_global_config_path() -> Result<PathBuf, PadoError> {
    if let Some(override_dir) = env::var_os("PADO_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(override_dir).join("config.toml"));
    }

    let config_dir = dirs::config_dir().ok_or_else(|| {
        PadoError::InvalidPath("could not determine config directory".to_string())
    })?;

    let pado_config_dir = config_dir.join("pado");
    Ok(pado_config_dir.join("config.toml"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub language: Option<String>,

    #[serde(default)]
    pub workspace: Option<bool>,

    #[serde(default)]
    pub commands: HashMap<String, String>,
}

impl ProjectConfig {
    pub fn load(root: &Path) -> Result<Option<ProjectConfig>, PadoError> {
        let config_path = root.join(".pado.toml");
        if !config_path.exists() {
            return Ok(None);
        }

        let contents = fs::read_to_string(&config_path)?;
        let config: ProjectConfig = toml::from_str(&contents)
            .map_err(|e| PadoError::ConfigParse(format!(".pado.toml: {}", e)))?;

        Ok(Some(config))
    }

    pub fn get_command(&self, name: &str) -> Option<&str> {
        self.commands.get(name).map(|s| s.as_str())
    }
}
