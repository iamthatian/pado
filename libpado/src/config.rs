use crate::error::PadoError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Per-project configuration stored in `.pado.toml` at a project root.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub language: Option<String>,

    #[serde(default)]
    pub workspace: Option<bool>,

    #[serde(default)]
    pub workspace_members: Vec<String>,

    #[serde(default)]
    pub workspace_exclude: Vec<String>,

    #[serde(default)]
    pub commands: HashMap<String, String>,

    #[serde(default)]
    pub search: crate::search::SearchConfig,

    #[cfg(feature = "inspection")]
    #[serde(default)]
    pub health: Option<crate::inspection::policy::ProjectHealthConfig>,
}

impl ProjectConfig {
    /// Loads and strictly parses `.pado.toml` from `root`.
    ///
    /// Returns `Ok(None)` if `.pado.toml` does not exist, or `Err(PadoError::ConfigParse)`
    /// if the file exists but cannot be parsed.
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
