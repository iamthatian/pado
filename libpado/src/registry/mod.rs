//! Pure, in-memory project registry, frecency ranking, querying, and storage abstractions.
//!
//! This module separates four concerns:
//! - **Identity & metadata** ([`ProjectId`], [`ProjectMetadata`], [`TrackedProject`]): lossless
//!   native path identity without implicit filesystem inspection or ambient clocks.
//! - **Ranking & sorting** ([`ranking`]): deterministic zoxide-style frecency scoring and sorting.
//! - **Querying** ([`query`]): multi-keyword ordered substring + fuzzy subsequence matching.
//! - **Persistence** ([`store`]): pluggable [`ProjectStore`] trait with an in-memory store and
//!   (under `persistence-json`) a concurrency-safe [`JsonProjectStore`].

pub mod query;
pub mod ranking;
pub mod store;

use chrono::{DateTime, Utc};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};

pub use query::{QueryMatch, QueryOptions, query_projects};
pub use ranking::SortOrder;
#[cfg(feature = "persistence-json")]
pub use store::JsonProjectStore;
pub use store::{InMemoryProjectStore, ProjectStore};

/// Lossless native path identity for a tracked project.
///
/// Wraps [`PathBuf`] directly so non-UTF-8 paths on Unix never suffer lossy conversion
/// or silent key collisions in memory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectId(PathBuf);

impl ProjectId {
    /// Creates a new [`ProjectId`] from a path.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// Returns the underlying path slice.
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// Consumes the identifier and returns the inner [`PathBuf`].
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

impl From<PathBuf> for ProjectId {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<&Path> for ProjectId {
    fn from(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
}

impl AsRef<Path> for ProjectId {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Deref for ProjectId {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

/// Explicit metadata supplied by callers when registering or updating a project.
///
/// Separating metadata from [`ProjectRegistry`] keeps registry mutations free of
/// filesystem inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMetadata {
    pub path: PathBuf,
    pub name: String,
    pub project_type: String,
}

impl ProjectMetadata {
    /// Creates metadata with explicit path, display name, and project type label.
    pub fn new(
        path: impl Into<PathBuf>,
        name: impl Into<String>,
        project_type: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            name: name.into(),
            project_type: project_type.into(),
        }
    }

    /// Creates metadata deriving `name` from the path's file name (`"unknown"` fallback)
    /// without performing any filesystem I/O.
    pub fn from_path(path: impl Into<PathBuf>, project_type: impl Into<String>) -> Self {
        let path = path.into();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();
        Self {
            path,
            name,
            project_type: project_type.into(),
        }
    }

    /// Inspects `path` on the filesystem to detect its primary project type and construct metadata.
    pub fn inspect(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let project_type = crate::detect_project_type(&path).as_str().to_string();
        Self::from_path(path, project_type)
    }
}

/// A tracked project entry stored in a [`ProjectRegistry`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackedProject {
    pub path: PathBuf,
    pub name: String,
    #[cfg_attr(feature = "serde", serde(rename = "type"))]
    pub project_type: String,
    pub last_accessed: DateTime<Utc>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub access_count: usize,
    #[cfg_attr(feature = "serde", serde(default))]
    pub starred: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub rank: f64,
    #[cfg_attr(feature = "serde", serde(default))]
    pub tags: Vec<String>,
}

/// Pure, in-memory registry of tracked projects.
///
/// All mutating and ranking operations accept explicit timestamps and metadata,
/// avoiding ambient clocks, environment variables, and filesystem I/O.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRegistry {
    projects: BTreeMap<ProjectId, TrackedProject>,
}

impl ProjectRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of tracked projects.
    pub fn len(&self) -> usize {
        self.projects.len()
    }

    /// Returns `true` if no projects are tracked.
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty()
    }

    /// Returns `true` if a project with the exact native path `path` is present.
    pub fn contains(&self, path: &Path) -> bool {
        self.projects.contains_key(&ProjectId::from(path))
    }

    /// Returns a reference to the project identified by `path`.
    pub fn get(&self, path: &Path) -> Option<&TrackedProject> {
        self.projects.get(&ProjectId::from(path))
    }

    /// Returns a mutable reference to the project identified by `path`.
    pub fn get_mut(&mut self, path: &Path) -> Option<&mut TrackedProject> {
        self.projects.get_mut(&ProjectId::from(path))
    }

    /// Inserts a pre-constructed [`TrackedProject`] directly, keyed by its native path.
    pub fn insert(&mut self, project: TrackedProject) -> Option<TrackedProject> {
        let id = ProjectId::new(project.path.clone());
        self.projects.insert(id, project)
    }

    /// Iterates over all `(ProjectId, &TrackedProject)` pairs in deterministic path order.
    pub fn iter(&self) -> impl Iterator<Item = (&ProjectId, &TrackedProject)> {
        self.projects.iter()
    }

    /// Iterates over all tracked projects in deterministic path order.
    pub fn values(&self) -> impl Iterator<Item = &TrackedProject> {
        self.projects.values()
    }

    /// Registers a project or refreshes its metadata and `last_accessed` timestamp without
    /// incrementing `access_count` or bumping `rank`.
    pub fn upsert(&mut self, metadata: ProjectMetadata, now: DateTime<Utc>) -> &TrackedProject {
        let id = ProjectId::new(metadata.path.clone());
        match self.projects.entry(id) {
            std::collections::btree_map::Entry::Occupied(mut occ) => {
                let existing = occ.get_mut();
                existing.path = metadata.path;
                existing.name = metadata.name;
                existing.project_type = metadata.project_type;
                existing.last_accessed = now;
                existing.rank = existing.effective_rank();
                occ.into_mut()
            }
            std::collections::btree_map::Entry::Vacant(vac) => vac.insert(TrackedProject {
                path: metadata.path,
                name: metadata.name,
                project_type: metadata.project_type,
                last_accessed: now,
                access_count: 1,
                starred: false,
                rank: 1.0,
                tags: Vec::new(),
            }),
        }
    }

    /// Records a project access: inserts a new project with rank `delta.max(1.0)` or
    /// increments `access_count` and adds `delta` to `rank`, then applies aging against `max_age`.
    pub fn record_access(
        &mut self,
        metadata: ProjectMetadata,
        delta: f64,
        max_age: f64,
        now: DateTime<Utc>,
    ) {
        let id = ProjectId::new(metadata.path.clone());
        if let Some(existing) = self.projects.get_mut(&id) {
            existing.path = metadata.path;
            existing.name = metadata.name;
            existing.project_type = metadata.project_type;
            existing.last_accessed = now;
            existing.access_count += 1;
            existing.rank = (existing.effective_rank() + delta).max(0.0);
        } else {
            self.projects.insert(
                id,
                TrackedProject {
                    path: metadata.path,
                    name: metadata.name,
                    project_type: metadata.project_type,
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

    /// Updates `last_accessed`, increments `access_count`, and adds `1.0` to `rank` for an
    /// already-tracked project. Returns `false` if `path` is not tracked.
    pub fn touch(&mut self, path: &Path, now: DateTime<Utc>) -> bool {
        if let Some(project) = self.projects.get_mut(&ProjectId::from(path)) {
            project.last_accessed = now;
            project.access_count += 1;
            project.rank = project.effective_rank() + 1.0;
            true
        } else {
            false
        }
    }

    /// Ages all project ranks when total rank exceeds `max_age` and prunes unstarred
    /// entries whose rank falls below `1.0`.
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

    /// Removes a project by exact native path.
    pub fn remove(&mut self, path: &Path) -> Option<TrackedProject> {
        self.projects.remove(&ProjectId::from(path))
    }

    /// Removes all tracked projects.
    pub fn clear(&mut self) {
        self.projects.clear();
    }

    /// Retains only projects satisfying `predicate`.
    pub fn retain<F>(&mut self, mut predicate: F)
    where
        F: FnMut(&ProjectId, &mut TrackedProject) -> bool,
    {
        self.projects.retain(|id, project| predicate(id, project));
    }

    /// Sets the starred status for `path`. Returns `false` if `path` is not tracked.
    pub fn set_starred(&mut self, path: &Path, starred: bool) -> bool {
        if let Some(project) = self.projects.get_mut(&ProjectId::from(path)) {
            project.starred = starred;
            true
        } else {
            false
        }
    }

    /// Toggles the starred status for `path`, returning the new status or `None` if absent.
    pub fn toggle_starred(&mut self, path: &Path) -> Option<bool> {
        let project = self.projects.get_mut(&ProjectId::from(path))?;
        project.starred = !project.starred;
        Some(project.starred)
    }

    /// Adds a tag to `path` if not already present. Returns `false` if `path` is not tracked.
    pub fn add_tag(&mut self, path: &Path, tag: impl Into<String>) -> bool {
        let Some(project) = self.projects.get_mut(&ProjectId::from(path)) else {
            return false;
        };
        let tag = tag.into();
        if !project.tags.iter().any(|existing| existing == &tag) {
            project.tags.push(tag);
        }
        true
    }

    /// Removes a tag from `path`. Returns `true` if the tag was present and removed.
    pub fn remove_tag(&mut self, path: &Path, tag: &str) -> bool {
        let Some(project) = self.projects.get_mut(&ProjectId::from(path)) else {
            return false;
        };
        let before = project.tags.len();
        project.tags.retain(|t| t != tag);
        project.tags.len() != before
    }

    /// Returns all tracked projects sorted deterministically according to `order`.
    pub fn sorted(&self, order: SortOrder, now: DateTime<Utc>) -> Vec<&TrackedProject> {
        ranking::sort_projects(self.projects.values(), order, now)
    }

    /// Returns up to `limit` most recently accessed projects in deterministic order.
    pub fn recent(&self, limit: usize) -> Vec<&TrackedProject> {
        let mut projects: Vec<_> = self.projects.values().collect();
        projects.sort_by(|a, b| {
            b.last_accessed
                .cmp(&a.last_accessed)
                .then_with(|| a.path.cmp(&b.path))
        });
        projects.truncate(limit);
        projects
    }

    /// Returns all starred projects sorted by most recently accessed (with path tie-breaker).
    pub fn starred(&self) -> Vec<&TrackedProject> {
        let mut projects: Vec<_> = self.projects.values().filter(|p| p.starred).collect();
        projects.sort_by(|a, b| {
            b.last_accessed
                .cmp(&a.last_accessed)
                .then_with(|| a.path.cmp(&b.path))
        });
        projects
    }

    /// Queries the registry using multi-keyword matching and frecency ranking.
    pub fn query<'a>(&'a self, opts: &QueryOptions, now: DateTime<Utc>) -> Vec<QueryMatch<'a>> {
        query::query_projects(self, opts, now)
    }
}
