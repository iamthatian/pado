//! Pure, in-memory project registry, frecency ranking, querying, and storage abstractions.
//!
//! This module separates four concerns:
//! - **Identity & metadata** ([`ProjectId`], [`ProjectMetadata`], [`TrackedProject`],
//!   [`LogicalProjectView`]): lossless native path identity, Git worktree grouping, aliases,
//!   and preferred checkout selection without implicit filesystem inspection or ambient clocks.
//! - **Ranking & sorting** ([`ranking`]): deterministic zoxide-style frecency scoring and sorting.
//! - **Querying** ([`query`]): multi-keyword ordered substring + fuzzy subsequence matching.
//! - **Persistence** ([`store`]): pluggable [`ProjectStore`] trait with an in-memory store and
//!   (under `persistence-json`) a concurrency-safe [`JsonProjectStore`].

pub mod query;
pub mod ranking;
pub mod store;

use crate::vcs::CheckoutRole;
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};

pub use query::{ProjectFilter, QueryMatch, QueryOptions, query_projects};
pub use ranking::SortOrder;
#[cfg(feature = "persistence-json")]
pub use store::JsonProjectStore;
pub use store::{InMemoryProjectStore, ProjectStore};

/// Lossless native path identity for a tracked project checkout.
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

/// Explicit metadata supplied by callers when registering or updating a project checkout.
///
/// Separating metadata from [`ProjectRegistry`] keeps registry mutations free of
/// filesystem inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMetadata {
    pub path: PathBuf,
    pub name: String,
    pub project_type: String,
    pub project_group: Option<String>,
    pub checkout_role: Option<CheckoutRole>,
    pub worktree_name: Option<String>,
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
            project_group: None,
            checkout_role: None,
            worktree_name: None,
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
            project_group: None,
            checkout_role: None,
            worktree_name: None,
        }
    }

    /// Attaches explicit logical group and checkout role metadata.
    pub fn with_worktree_identity(
        mut self,
        project_group: impl Into<String>,
        role: CheckoutRole,
        worktree_name: Option<String>,
    ) -> Self {
        self.project_group = Some(project_group.into());
        self.checkout_role = Some(role);
        self.worktree_name = worktree_name;
        self
    }

    /// Inspects `path` on the filesystem to detect its primary project type and Git worktree
    /// identity (if inside a Git repository).
    pub fn inspect(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let project_type = crate::detect_project_type(&path).as_str().to_string();
        let mut meta = Self::from_path(path.clone(), project_type);
        if let Some(wt) = crate::vcs::inspect_git_worktree(&path) {
            meta.project_group = Some(wt.logical_group_key());
            meta.checkout_role = Some(wt.role);
            meta.worktree_name = wt.worktree_name;
        }
        meta
    }
}

/// A tracked project checkout entry stored in a [`ProjectRegistry`].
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
    /// Logical project group key shared across a main checkout and its linked worktrees/clones.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub project_group: Option<String>,
    /// Physical checkout role (`main`, `linked-worktree`, `independent-clone`).
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub checkout_role: Option<CheckoutRole>,
    /// Worktree name when this checkout is a linked Git worktree.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub worktree_name: Option<String>,
}

impl TrackedProject {
    /// Returns the logical project group key for this checkout (its explicit `project_group`,
    /// or its own path string if ungrouped).
    pub fn logical_group_key(&self) -> String {
        self.project_group
            .clone()
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    /// Returns `true` if this checkout is a secondary linked worktree.
    pub fn is_linked_worktree(&self) -> bool {
        self.checkout_role == Some(CheckoutRole::LinkedWorktree)
    }
}

/// Logical project view aggregating a preferred checkout alongside all associated checkouts.
#[derive(Debug, Clone)]
pub struct LogicalProjectView<'a> {
    pub group_key: String,
    pub name: String,
    pub preferred: &'a TrackedProject,
    pub checkouts: Vec<&'a TrackedProject>,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub starred: bool,
    pub score: f64,
}

/// Pure, in-memory registry of tracked project checkouts, aliases, and preferred checkouts.
///
/// All mutating and ranking operations accept explicit timestamps and metadata,
/// avoiding ambient clocks, environment variables, and filesystem I/O.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRegistry {
    projects: BTreeMap<ProjectId, TrackedProject>,
    aliases: BTreeMap<String, PathBuf>,
    preferred_checkouts: BTreeMap<String, PathBuf>,
}

/// Dampening factor applied to rank deltas on secondary linked worktrees so temporary
/// worktrees do not crowd out primary projects in rankings.
const WORKTREE_RANK_DAMPENING: f64 = 0.5;

impl ProjectRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of tracked checkouts.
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

    /// Iterates over all tracked checkouts in deterministic path order.
    pub fn values(&self) -> impl Iterator<Item = &TrackedProject> {
        self.projects.values()
    }

    /// Returns all configured project aliases (`alias -> target path`).
    pub fn aliases(&self) -> &BTreeMap<String, PathBuf> {
        &self.aliases
    }

    /// Sets or updates a project alias pointing to `target_path`.
    pub fn set_alias(&mut self, alias: impl Into<String>, target_path: impl Into<PathBuf>) {
        self.aliases.insert(alias.into(), target_path.into());
    }

    /// Removes a project alias, returning its previous target path if present.
    pub fn remove_alias(&mut self, alias: &str) -> Option<PathBuf> {
        self.aliases.remove(alias)
    }

    /// Resolves an alias (case-insensitive) to its target path.
    pub fn resolve_alias(&self, alias: &str) -> Option<&Path> {
        self.aliases
            .get(alias)
            .or_else(|| {
                self.aliases
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(alias))
                    .map(|(_, v)| v)
            })
            .map(PathBuf::as_path)
    }

    /// Returns all configured preferred checkouts (`group_key -> checkout path`).
    pub fn preferred_checkouts(&self) -> &BTreeMap<String, PathBuf> {
        &self.preferred_checkouts
    }

    /// Sets the preferred checkout path for a logical project group.
    pub fn set_preferred_checkout(
        &mut self,
        group_key: impl Into<String>,
        checkout_path: impl Into<PathBuf>,
    ) {
        self.preferred_checkouts
            .insert(group_key.into(), checkout_path.into());
    }

    /// Explicitly associates `checkout_path` (e.g. an independent clone) with `target_path`'s
    /// logical project group. Returns `false` if either checkout is not tracked.
    pub fn associate_checkout(&mut self, checkout_path: &Path, target_path: &Path) -> bool {
        let Some(group_key) = self.get(target_path).map(TrackedProject::logical_group_key) else {
            return false;
        };
        if let Some(target) = self.get_mut(target_path)
            && target.project_group.is_none()
        {
            target.project_group = Some(group_key.clone());
            if target.checkout_role.is_none() {
                target.checkout_role = Some(CheckoutRole::Main);
            }
        }
        let Some(checkout) = self.get_mut(checkout_path) else {
            return false;
        };
        checkout.project_group = Some(group_key);
        if checkout.checkout_role.is_none() {
            checkout.checkout_role = Some(CheckoutRole::IndependentClone);
        }
        true
    }

    /// Inspects Git worktree metadata on all tracked entries that exist on disk and populates
    /// `project_group`, `checkout_role`, and `worktree_name` without losing frecency, stars, or tags.
    ///
    /// Returns the number of entries updated.
    pub fn migrate_worktree_groups(&mut self) -> usize {
        let mut updated = 0;
        for project in self.projects.values_mut() {
            if project.project_group.is_some() && project.checkout_role.is_some() {
                continue;
            }
            if !project.path.exists() {
                continue;
            }
            if let Some(wt) = crate::vcs::inspect_git_worktree(&project.path) {
                let group = wt.logical_group_key();
                if project.project_group.as_deref() != Some(group.as_str())
                    || project.checkout_role != Some(wt.role)
                    || project.worktree_name != wt.worktree_name
                {
                    project.project_group = Some(group);
                    project.checkout_role = Some(wt.role);
                    project.worktree_name = wt.worktree_name;
                    updated += 1;
                }
            }
        }
        updated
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
                if metadata.project_group.is_some() {
                    existing.project_group = metadata.project_group;
                }
                if metadata.checkout_role.is_some() {
                    existing.checkout_role = metadata.checkout_role;
                }
                if metadata.worktree_name.is_some() {
                    existing.worktree_name = metadata.worktree_name;
                }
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
                project_group: metadata.project_group,
                checkout_role: metadata.checkout_role,
                worktree_name: metadata.worktree_name,
            }),
        }
    }

    /// Records a project access: inserts a new project with rank `delta.max(1.0)` or
    /// increments `access_count` and adds `delta` to `rank`, then applies aging against `max_age`.
    ///
    /// Linked worktrees receive dampened rank increments so temporary worktrees do not dominate
    /// logical project rankings while preserving checkout-specific access counts and timestamps.
    pub fn record_access(
        &mut self,
        metadata: ProjectMetadata,
        delta: f64,
        max_age: f64,
        now: DateTime<Utc>,
    ) {
        let effective_delta = if metadata.checkout_role == Some(CheckoutRole::LinkedWorktree) {
            delta * WORKTREE_RANK_DAMPENING
        } else {
            delta
        };

        let id = ProjectId::new(metadata.path.clone());
        if let Some(existing) = self.projects.get_mut(&id) {
            existing.path = metadata.path;
            existing.name = metadata.name;
            existing.project_type = metadata.project_type;
            existing.last_accessed = now;
            existing.access_count += 1;
            existing.rank = (existing.effective_rank() + effective_delta).max(0.0);
            if metadata.project_group.is_some() {
                existing.project_group = metadata.project_group;
            }
            if metadata.checkout_role.is_some() {
                existing.checkout_role = metadata.checkout_role;
            }
            if metadata.worktree_name.is_some() {
                existing.worktree_name = metadata.worktree_name;
            }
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
                    rank: effective_delta.max(1.0),
                    tags: Vec::new(),
                    project_group: metadata.project_group,
                    checkout_role: metadata.checkout_role,
                    worktree_name: metadata.worktree_name,
                },
            );
        }
        self.age(max_age);
    }

    /// Updates `last_accessed`, increments `access_count`, and adds `1.0` to `rank` for an
    /// already-tracked project. Returns `false` if `path` is not tracked.
    pub fn touch(&mut self, path: &Path, now: DateTime<Utc>) -> bool {
        if let Some(project) = self.projects.get_mut(&ProjectId::from(path)) {
            let delta = if project.is_linked_worktree() {
                WORKTREE_RANK_DAMPENING
            } else {
                1.0
            };
            project.last_accessed = now;
            project.access_count += 1;
            project.rank = project.effective_rank() + delta;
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

    /// Removes a project checkout by exact native path.
    pub fn remove(&mut self, path: &Path) -> Option<TrackedProject> {
        let removed = self.projects.remove(&ProjectId::from(path));
        if removed.is_some() {
            self.aliases.retain(|_, target| target.as_path() != path);
            self.preferred_checkouts
                .retain(|_, target| target.as_path() != path);
        }
        removed
    }

    /// Removes all tracked projects, aliases, and preferred checkouts.
    pub fn clear(&mut self) {
        self.projects.clear();
        self.aliases.clear();
        self.preferred_checkouts.clear();
    }

    /// Retains only projects satisfying `predicate`.
    pub fn retain<F>(&mut self, mut predicate: F)
    where
        F: FnMut(&ProjectId, &mut TrackedProject) -> bool,
    {
        self.projects.retain(|id, project| predicate(id, project));
        let remaining: BTreeSet<PathBuf> = self
            .projects
            .keys()
            .map(|id| id.as_path().to_path_buf())
            .collect();
        self.aliases.retain(|_, target| remaining.contains(target));
        self.preferred_checkouts
            .retain(|_, target| remaining.contains(target));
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

    /// Returns all tracked checkouts belonging to the same logical project as `path`.
    pub fn checkouts_for_path(&self, path: &Path) -> Vec<&TrackedProject> {
        let target_group = self
            .get(path)
            .map(TrackedProject::logical_group_key)
            .unwrap_or_else(|| path.to_string_lossy().into_owned());

        let mut checkouts: Vec<&TrackedProject> = self
            .projects
            .values()
            .filter(|p| p.logical_group_key() == target_group)
            .collect();

        checkouts.sort_by(|a, b| {
            let role_rank = |p: &TrackedProject| match p.checkout_role {
                Some(CheckoutRole::Main) | None => 0u8,
                Some(CheckoutRole::IndependentClone) => 1u8,
                Some(CheckoutRole::LinkedWorktree) => 2u8,
            };
            role_rank(a)
                .cmp(&role_rank(b))
                .then_with(|| a.path.cmp(&b.path))
        });
        checkouts
    }

    /// Groups tracked checkouts into logical projects, selecting a preferred checkout per group
    /// and sorting deterministically by `order`.
    pub fn logical_projects(
        &self,
        filter: &ProjectFilter,
        order: SortOrder,
        now: DateTime<Utc>,
    ) -> Vec<LogicalProjectView<'_>> {
        let mut groups: BTreeMap<String, Vec<&TrackedProject>> = BTreeMap::new();
        for project in self.projects.values() {
            groups
                .entry(project.logical_group_key())
                .or_default()
                .push(project);
        }

        let mut views = Vec::new();
        for (group_key, mut checkouts) in groups {
            checkouts.sort_by(|a, b| {
                let role_rank = |p: &TrackedProject| match p.checkout_role {
                    Some(CheckoutRole::Main) | None => 0u8,
                    Some(CheckoutRole::IndependentClone) => 1u8,
                    Some(CheckoutRole::LinkedWorktree) => 2u8,
                };
                role_rank(a)
                    .cmp(&role_rank(b))
                    .then_with(|| a.path.cmp(&b.path))
            });

            let preferred = self
                .preferred_checkouts
                .get(&group_key)
                .and_then(|pref_path| checkouts.iter().copied().find(|c| c.path == *pref_path))
                .or_else(|| {
                    checkouts
                        .iter()
                        .copied()
                        .find(|c| c.checkout_role == Some(CheckoutRole::Main))
                })
                .unwrap_or(checkouts[0]);

            let starred = checkouts.iter().any(|c| c.starred);
            let mut tag_set = BTreeSet::new();
            for c in &checkouts {
                for t in &c.tags {
                    tag_set.insert(t.clone());
                }
            }
            let tags: Vec<String> = tag_set.into_iter().collect();

            // Apply filter against the logical project's aggregated attributes and preferred checkout.
            if filter.starred_only && !starred {
                continue;
            }
            if let Some(ref ptype) = filter.project_type
                && !checkouts
                    .iter()
                    .any(|c| c.project_type.eq_ignore_ascii_case(ptype))
            {
                continue;
            }
            if !filter.tags.is_empty()
                && !filter
                    .tags
                    .iter()
                    .all(|req| tags.iter().any(|t| t.eq_ignore_ascii_case(req)))
            {
                continue;
            }
            if let Some(ref excl) = filter.exclude
                && preferred.path.as_path() == excl.as_path()
            {
                continue;
            }

            let aliases: Vec<String> = self
                .aliases
                .iter()
                .filter(|(_, target)| {
                    checkouts
                        .iter()
                        .any(|c| c.path.as_path() == target.as_path())
                })
                .map(|(alias, _)| alias.clone())
                .collect();

            // Primary checkout score dominates; linked worktrees contribute at most a small bounded bonus.
            let primary_score = preferred.frecency_score(now);
            let secondary_bonus: f64 = checkouts
                .iter()
                .filter(|c| c.path != preferred.path)
                .map(|c| c.frecency_score(now) * 0.25)
                .sum();
            let score = primary_score + secondary_bonus.min(primary_score * 0.5 + 1.0);

            views.push(LogicalProjectView {
                group_key,
                name: preferred.name.clone(),
                preferred,
                checkouts,
                aliases,
                tags,
                starred,
                score,
            });
        }

        views.sort_by(|a, b| match order {
            SortOrder::Frecency => b
                .score
                .total_cmp(&a.score)
                .then_with(|| b.preferred.last_accessed.cmp(&a.preferred.last_accessed))
                .then_with(|| a.preferred.path.cmp(&b.preferred.path)),
            SortOrder::Name => a
                .name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.preferred.path.cmp(&b.preferred.path)),
            SortOrder::Time => b
                .preferred
                .last_accessed
                .cmp(&a.preferred.last_accessed)
                .then_with(|| a.preferred.path.cmp(&b.preferred.path)),
            SortOrder::Access => b
                .preferred
                .access_count
                .cmp(&a.preferred.access_count)
                .then_with(|| b.preferred.last_accessed.cmp(&a.preferred.last_accessed))
                .then_with(|| a.preferred.path.cmp(&b.preferred.path)),
        });

        views
    }

    /// Returns all tracked projects sorted deterministically according to `order`.
    pub fn sorted(&self, order: SortOrder, now: DateTime<Utc>) -> Vec<&TrackedProject> {
        ranking::sort_projects(self.projects.values(), order, now)
    }

    /// Returns tracked projects matching `filter`, sorted deterministically by `order`.
    pub fn filter(
        &self,
        filter: &ProjectFilter,
        order: SortOrder,
        now: DateTime<Utc>,
    ) -> Vec<&TrackedProject> {
        ranking::sort_projects(
            self.projects.values().filter(|p| filter.matches(p)),
            order,
            now,
        )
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

    /// Queries the registry using multi-keyword matching, alias resolution, and frecency ranking.
    pub fn query<'a>(&'a self, opts: &QueryOptions, now: DateTime<Utc>) -> Vec<QueryMatch<'a>> {
        query::query_projects(self, opts, now)
    }
}
