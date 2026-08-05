use chrono::Utc;
use libpado::registry::store::{registry_from_json_str, registry_to_json_string};
use libpado::{PadoError, ProjectMetadata, ProjectRegistry, ProjectStore, SortOrder};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub use libpado::{JsonProjectStore, ProjectId, TrackedProject};

/// Compatibility wrapper around [`ProjectRegistry`] preserving the `pado` crate's
/// legacy `ProjectList` API and `projects: HashMap<String, TrackedProject>` field.
///
/// New consumers should use [`libpado::ProjectRegistry`] and [`libpado::JsonProjectStore`]
/// directly.
#[derive(Debug, Default, Clone)]
pub struct ProjectList {
    pub projects: HashMap<String, TrackedProject>,
}

impl Serialize for ProjectList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Helper<'a> {
            projects: &'a HashMap<String, TrackedProject>,
        }
        Helper {
            projects: &self.projects,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProjectList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Helper {
            projects: HashMap<String, TrackedProject>,
        }
        let helper = Helper::deserialize(deserializer)?;
        Ok(Self {
            projects: helper.projects,
        })
    }
}

impl From<ProjectRegistry> for ProjectList {
    fn from(registry: ProjectRegistry) -> Self {
        let projects = registry
            .values()
            .map(|p| (p.path.to_string_lossy().to_string(), p.clone()))
            .collect();
        Self { projects }
    }
}

impl From<&ProjectList> for ProjectRegistry {
    fn from(list: &ProjectList) -> Self {
        let mut registry = ProjectRegistry::new();
        for project in list.projects.values() {
            registry.insert(project.clone());
        }
        registry
    }
}

pub fn normalize_key(path: &Path) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

impl ProjectList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn to_registry(&self) -> ProjectRegistry {
        ProjectRegistry::from(self)
    }

    pub fn add_project(&mut self, path: PathBuf) -> Result<(), PadoError> {
        let path = path.canonicalize().map_err(PadoError::Io)?;
        self.add_project_canonical(path);
        Ok(())
    }

    /// Adds an already-canonicalized project path without re-canonicalizing.
    pub fn add_project_canonical(&mut self, canonical_path: PathBuf) {
        let mut reg = self.to_registry();
        reg.upsert(ProjectMetadata::inspect(canonical_path), Utc::now());
        *self = ProjectList::from(reg);
    }

    /// Adds a project or bumps its rank/access count, then ages the database if over `max_age`.
    pub fn add_or_bump(
        &mut self,
        path: PathBuf,
        delta: f64,
        max_age: f64,
    ) -> Result<(), PadoError> {
        let path = path.canonicalize().map_err(PadoError::Io)?;
        self.add_or_bump_canonical(path, delta, max_age);
        Ok(())
    }

    /// Adds or bumps an already-canonicalized project path without re-canonicalizing.
    pub fn add_or_bump_canonical(&mut self, canonical_path: PathBuf, delta: f64, max_age: f64) {
        let mut reg = self.to_registry();
        reg.record_access(
            ProjectMetadata::inspect(canonical_path),
            delta,
            max_age,
            Utc::now(),
        );
        *self = ProjectList::from(reg);
    }

    /// Ages all project ranks when total rank exceeds `max_age` and prunes low-rank unstarred entries.
    pub fn age(&mut self, max_age: f64) {
        let mut reg = self.to_registry();
        reg.age(max_age);
        *self = ProjectList::from(reg);
    }

    pub fn remove_project(&mut self, path: &Path) -> bool {
        let key = normalize_key(path);
        if self.projects.remove(&key).is_some() {
            return true;
        }
        let raw_key = path.to_string_lossy().to_string();
        self.projects.remove(&raw_key).is_some()
    }

    pub fn clear(&mut self) {
        self.projects.clear();
    }

    pub fn cleanup(&mut self) {
        self.projects.retain(|_, project| project.path.exists());
    }

    pub fn update_access_time(&mut self, path: &Path) {
        let key = normalize_key(path);
        if let Some(project) = self.projects.get_mut(&key) {
            project.last_accessed = Utc::now();
            project.access_count += 1;
            project.rank = project.effective_rank() + 1.0;
        }
    }

    pub fn toggle_star(&mut self, path: &Path) -> bool {
        let key = normalize_key(path);
        if let Some(project) = self.projects.get_mut(&key) {
            project.starred = !project.starred;
            project.starred
        } else {
            false
        }
    }

    pub fn set_star(&mut self, path: &Path, starred: bool) -> bool {
        let key = normalize_key(path);
        self.set_star_key(&key, starred)
    }

    /// Updates the starred flag using a pre-normalized project key.
    pub fn set_star_key(&mut self, key: &str, starred: bool) -> bool {
        if let Some(project) = self.projects.get_mut(key) {
            project.starred = starred;
            true
        } else {
            false
        }
    }

    pub fn get_projects(&self) -> Vec<&TrackedProject> {
        self.get_projects_sorted_by("frecency")
    }

    pub fn get_projects_sorted_by(&self, sort_by: &str) -> Vec<&TrackedProject> {
        let order = SortOrder::from_str_lossy(sort_by);
        libpado::registry::ranking::sort_projects(self.projects.values(), order, Utc::now())
    }

    pub fn get_recent_projects(&self, limit: usize) -> Vec<&TrackedProject> {
        let mut projects: Vec<_> = self.projects.values().collect();
        projects.sort_by(|a, b| {
            b.last_accessed
                .cmp(&a.last_accessed)
                .then_with(|| a.path.cmp(&b.path))
        });
        projects.truncate(limit);
        projects
    }

    pub fn get_starred_projects(&self) -> Vec<&TrackedProject> {
        let mut projects: Vec<_> = self.projects.values().filter(|p| p.starred).collect();
        projects.sort_by(|a, b| {
            b.last_accessed
                .cmp(&a.last_accessed)
                .then_with(|| a.path.cmp(&b.path))
        });
        projects
    }
}

fn resolve_project_list_path() -> Result<(PathBuf, PathBuf), PadoError> {
    let pado_dir =
        if let Some(override_dir) = env::var_os("PADO_DATA_DIR").filter(|s| !s.is_empty()) {
            PathBuf::from(override_dir)
        } else {
            let data_dir = dirs::data_dir().ok_or_else(|| {
                PadoError::InvalidPath("could not determine data directory".to_string())
            })?;
            data_dir.join("pado")
        };

    let path = pado_dir.join("projects.json");
    Ok((pado_dir, path))
}

/// Resolves the CLI's default [`JsonProjectStore`] from `PADO_DATA_DIR` or platform data dir
/// without creating directories on disk.
pub fn default_project_store() -> Result<JsonProjectStore, PadoError> {
    let (_, path) = resolve_project_list_path()?;
    Ok(JsonProjectStore::new(path))
}

pub fn get_project_list_path() -> Result<PathBuf, PadoError> {
    let (pado_dir, path) = resolve_project_list_path()?;
    fs::create_dir_all(&pado_dir)?;
    Ok(path)
}

/// Serializes a [`ProjectRegistry`] using the canonical `projects.json` schema.
pub fn format_registry_json(registry: &ProjectRegistry) -> Result<String, PadoError> {
    registry_to_json_string(registry)
}

/// Parses a `projects.json` string into a [`ProjectRegistry`].
pub fn parse_registry_json(contents: &str) -> Result<ProjectRegistry, PadoError> {
    registry_from_json_str(contents)
}

pub fn load_project_list() -> Result<ProjectList, PadoError> {
    let path = get_project_list_path()?;
    let registry = JsonProjectStore::new(path).load()?;
    Ok(ProjectList::from(registry))
}

/// Loads the project list without creating the data directory if it does not exist.
/// Intended for read-only callers such as shell completion.
pub fn load_project_list_readonly() -> Result<ProjectList, PadoError> {
    let store = default_project_store()?;
    let registry = store.load_readonly()?;
    Ok(ProjectList::from(registry))
}

pub fn save_project_list(list: &ProjectList) -> Result<(), PadoError> {
    let path = get_project_list_path()?;
    let registry = list.to_registry();
    JsonProjectStore::new(path).save(&registry)
}
