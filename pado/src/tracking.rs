use chrono::{DateTime, Utc};
use libpado::PadoError;
use libpado::detect_project_type;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedProject {
    pub path: PathBuf,
    pub name: String,
    #[serde(rename = "type")]
    pub project_type: String,
    pub last_accessed: DateTime<Utc>,
    #[serde(default)]
    pub access_count: usize,
    #[serde(default)]
    pub starred: bool,
    #[serde(default)]
    pub rank: f64,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl TrackedProject {
    /// Returns the stored rank, falling back to `access_count` for legacy entries.
    pub fn effective_rank(&self) -> f64 {
        if self.rank > 0.0 {
            self.rank
        } else {
            self.access_count.max(1) as f64
        }
    }

    /// Computes zoxide-style frecency score combining rank, recency decay, and star bonus.
    pub fn frecency_score(&self, now: DateTime<Utc>) -> f64 {
        let base_rank = self.effective_rank();
        let age_secs = (now - self.last_accessed).num_seconds().max(0);
        let recency_weight = if age_secs < 3600 {
            4.0
        } else if age_secs < 86400 {
            2.0
        } else if age_secs < 604_800 {
            0.5
        } else {
            0.25
        };
        let star_bonus = if self.starred { 1.5 } else { 1.0 };
        base_rank * recency_weight * star_bonus
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ProjectList {
    pub projects: HashMap<String, TrackedProject>,
}

pub fn normalize_key(path: &Path) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

enum UpsertMode {
    PreserveExisting,
    Bump { delta: f64, max_age: f64 },
}

impl ProjectList {
    pub fn new() -> Self {
        Self::default()
    }

    fn upsert_project(&mut self, path: PathBuf, mode: UpsertMode) -> Result<(), PadoError> {
        let path = path.canonicalize().map_err(PadoError::Io)?;
        self.upsert_project_canonical(path, mode);
        Ok(())
    }

    fn upsert_project_canonical(&mut self, path: PathBuf, mode: UpsertMode) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();
        let project_type = detect_project_type(&path).as_str().to_string();
        let key = path.to_string_lossy().to_string();
        let now = Utc::now();

        match mode {
            UpsertMode::PreserveExisting => {
                if let Some(existing) = self.projects.get_mut(&key) {
                    existing.path = path;
                    existing.name = name;
                    existing.project_type = project_type;
                    existing.last_accessed = now;
                    existing.rank = existing.effective_rank();
                } else {
                    self.projects.insert(
                        key,
                        TrackedProject {
                            path,
                            name,
                            project_type,
                            last_accessed: now,
                            access_count: 1,
                            starred: false,
                            rank: 1.0,
                            tags: Vec::new(),
                        },
                    );
                }
            }
            UpsertMode::Bump { delta, max_age } => {
                if let Some(existing) = self.projects.get_mut(&key) {
                    existing.name = name;
                    existing.project_type = project_type;
                    existing.last_accessed = now;
                    existing.access_count += 1;
                    existing.rank = (existing.effective_rank() + delta).max(0.0);
                } else {
                    self.projects.insert(
                        key,
                        TrackedProject {
                            path,
                            name,
                            project_type,
                            last_accessed: now,
                            access_count: 1,
                            starred: false,
                            rank: delta.max(1.0),
                            tags: Vec::new(),
                        },
                    );
                }
                self.age(max_age);
            }
        }
    }

    pub fn add_project(&mut self, path: PathBuf) -> Result<(), PadoError> {
        self.upsert_project(path, UpsertMode::PreserveExisting)
    }

    /// Adds an already-canonicalized project path without re-canonicalizing.
    pub fn add_project_canonical(&mut self, canonical_path: PathBuf) {
        self.upsert_project_canonical(canonical_path, UpsertMode::PreserveExisting);
    }

    /// Adds a project or bumps its rank/access count, then ages the database if over `max_age`.
    pub fn add_or_bump(
        &mut self,
        path: PathBuf,
        delta: f64,
        max_age: f64,
    ) -> Result<(), PadoError> {
        self.upsert_project(path, UpsertMode::Bump { delta, max_age })
    }

    /// Adds or bumps an already-canonicalized project path without re-canonicalizing.
    pub fn add_or_bump_canonical(&mut self, canonical_path: PathBuf, delta: f64, max_age: f64) {
        self.upsert_project_canonical(canonical_path, UpsertMode::Bump { delta, max_age });
    }

    /// Ages all project ranks when total rank exceeds `max_age` and prunes low-rank unstarred entries.
    pub fn age(&mut self, max_age: f64) {
        if !max_age.is_finite() || max_age <= 0.0 {
            return;
        }
        let total: f64 = self.projects.values().map(|p| p.effective_rank()).sum();
        if total > max_age {
            let factor = (0.9 * max_age) / total;
            for project in self.projects.values_mut() {
                project.rank = project.effective_rank() * factor;
            }
            self.projects.retain(|_, p| p.starred || p.rank >= 1.0);
        }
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
        let mut projects: Vec<_> = self.projects.values().collect();
        match sort_by {
            "access" | "frequency" => {
                projects.sort_by(|a, b| {
                    b.access_count
                        .cmp(&a.access_count)
                        .then_with(|| b.last_accessed.cmp(&a.last_accessed))
                });
            }
            "name" => {
                projects.sort_by(|a, b| a.name.cmp(&b.name));
            }
            "time" => {
                projects.sort_by_key(|a| std::cmp::Reverse(a.last_accessed));
            }
            _ => {
                let now = Utc::now();
                projects.sort_by(|a, b| {
                    b.frecency_score(now)
                        .total_cmp(&a.frecency_score(now))
                        .then_with(|| b.last_accessed.cmp(&a.last_accessed))
                });
            }
        }
        projects
    }

    pub fn get_recent_projects(&self, limit: usize) -> Vec<&TrackedProject> {
        let mut projects: Vec<_> = self.projects.values().collect();
        projects.sort_by_key(|a| std::cmp::Reverse(a.last_accessed));
        projects.into_iter().take(limit).collect()
    }

    pub fn get_starred_projects(&self) -> Vec<&TrackedProject> {
        let mut projects: Vec<_> = self.projects.values().filter(|p| p.starred).collect();
        projects.sort_by_key(|a| std::cmp::Reverse(a.last_accessed));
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

pub fn get_project_list_path() -> Result<PathBuf, PadoError> {
    let (pado_dir, path) = resolve_project_list_path()?;
    fs::create_dir_all(&pado_dir)?;
    Ok(path)
}

fn load_project_list_from_path(path: &Path) -> Result<ProjectList, PadoError> {
    if !path.exists() {
        return Ok(ProjectList::new());
    }

    let contents = fs::read_to_string(path)?;
    serde_json::from_str(&contents)
        .map_err(|e| PadoError::SerializationError(format!("projects.json: {}", e)))
}

pub fn load_project_list() -> Result<ProjectList, PadoError> {
    let path = get_project_list_path()?;
    load_project_list_from_path(&path)
}

/// Loads the project list without creating the data directory if it does not exist.
/// Intended for read-only callers such as shell completion.
pub fn load_project_list_readonly() -> Result<ProjectList, PadoError> {
    let (_, path) = resolve_project_list_path()?;
    load_project_list_from_path(&path)
}

pub fn save_project_list(list: &ProjectList) -> Result<(), PadoError> {
    use std::io::Write;
    let path = get_project_list_path()?;
    let parent = path.parent().ok_or_else(|| {
        PadoError::InvalidPath("project list path has no parent directory".to_string())
    })?;
    let contents = serde_json::to_string_pretty(list)
        .map_err(|e| PadoError::SerializationError(format!("projects.json: {}", e)))?;

    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(contents.as_bytes())?;
    tmp.flush()?;
    tmp.persist(&path).map_err(|e| PadoError::Io(e.error))?;
    Ok(())
}
