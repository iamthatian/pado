//! Storage abstractions for [`ProjectRegistry`].
//!
//! - [`ProjectStore`] defines load, save, and transactional read-modify-write [`ProjectStore::update`].
//! - [`InMemoryProjectStore`] provides a thread-safe in-memory store with no disk I/O.
//! - [`JsonProjectStore`] (under feature `persistence-json`) persists to an explicit JSON file
//!   using a stable sidecar lock and durable atomic replacement.

use super::ProjectRegistry;
use crate::error::PadoError;
use std::sync::Mutex;

/// Persistence backend for a [`ProjectRegistry`].
pub trait ProjectStore {
    /// Loads the current registry snapshot.
    fn load(&self) -> Result<ProjectRegistry, PadoError>;

    /// Replaces the stored registry with `registry`.
    fn save(&self, registry: &ProjectRegistry) -> Result<(), PadoError>;

    /// Executes an atomic read-modify-write transaction against the store.
    ///
    /// Implementations that support concurrent writers (such as [`JsonProjectStore`]) hold
    /// an exclusive lock across the entire load, mutation, and save sequence so concurrent
    /// processes cannot lose updates.
    fn update<T, F>(&self, f: F) -> Result<T, PadoError>
    where
        F: FnOnce(&mut ProjectRegistry) -> Result<T, PadoError>;
}

/// Thread-safe in-memory [`ProjectStore`] with no filesystem persistence.
#[derive(Debug, Default)]
pub struct InMemoryProjectStore {
    inner: Mutex<ProjectRegistry>,
}

impl InMemoryProjectStore {
    /// Creates an empty in-memory store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an in-memory store pre-populated with `registry`.
    pub fn with_registry(registry: ProjectRegistry) -> Self {
        Self {
            inner: Mutex::new(registry),
        }
    }
}

impl ProjectStore for InMemoryProjectStore {
    fn load(&self) -> Result<ProjectRegistry, PadoError> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| PadoError::Io(std::io::Error::other("in-memory store lock poisoned")))?;
        Ok(guard.clone())
    }

    fn save(&self, registry: &ProjectRegistry) -> Result<(), PadoError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| PadoError::Io(std::io::Error::other("in-memory store lock poisoned")))?;
        *guard = registry.clone();
        Ok(())
    }

    fn update<T, F>(&self, f: F) -> Result<T, PadoError>
    where
        F: FnOnce(&mut ProjectRegistry) -> Result<T, PadoError>,
    {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| PadoError::Io(std::io::Error::other("in-memory store lock poisoned")))?;
        let mut staged = guard.clone();
        let out = f(&mut staged)?;
        *guard = staged;
        Ok(out)
    }
}

#[cfg(feature = "persistence-json")]
mod json_store {
    use super::ProjectStore;
    use crate::error::PadoError;
    use crate::registry::{ProjectRegistry, TrackedProject};
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::fs::{self, File, OpenOptions};
    use std::io::Write;
    use std::path::{Path, PathBuf};

    const REGISTRY_SCHEMA_VERSION: u32 = 2;

    fn default_schema_version() -> u32 {
        1
    }

    /// On-disk JSON representation compatible with legacy v1 and v2 `projects.json` files.
    #[derive(Debug, Default, Serialize, Deserialize)]
    struct JsonRegistryFile {
        #[serde(default = "default_schema_version")]
        schema_version: u32,
        projects: BTreeMap<String, TrackedProject>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        aliases: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        preferred_checkouts: BTreeMap<String, String>,
    }

    /// Explicit-path JSON-backed [`ProjectStore`] with interprocess locking and atomic replacement.
    ///
    /// # Concurrency & Crash-Durability Guarantees
    ///
    /// - **Interprocess locking**: Every [`ProjectStore::update`] and [`ProjectStore::save`] acquires
    ///   an exclusive OS file lock (`flock` / `LockFileEx`) on a stable sidecar lock file
    ///   (`<path>.lock`) that is never unlinked. [`ProjectStore::load`] acquires a shared lock when
    ///   the parent directory exists.
    /// - **Atomic replacement**: Writes go to a temporary file in the same directory as `path`, are
    ///   flushed and `sync_all()`ed to disk, and then atomically renamed over `path`. On Unix, the
    ///   parent directory is also synced on a best-effort basis after rename.
    /// - **Encoding safety**: Because JSON object keys and strings must be valid UTF-8, attempting
    ///   to save a registry containing a non-UTF-8 path returns [`PadoError::InvalidPath`] rather
    ///   than silently corrupting the path via lossy conversion.
    #[derive(Debug, Clone)]
    pub struct JsonProjectStore {
        path: PathBuf,
        lock_path: PathBuf,
    }

    impl JsonProjectStore {
        /// Creates a store targeting an explicit JSON file `path`.
        pub fn new(path: impl Into<PathBuf>) -> Self {
            let path = path.into();
            let lock_path = sidecar_lock_path(&path);
            Self { path, lock_path }
        }

        /// Returns the path to the JSON registry file.
        pub fn path(&self) -> &Path {
            &self.path
        }

        /// Returns the path to the stable sidecar lock file.
        pub fn lock_path(&self) -> &Path {
            &self.lock_path
        }

        /// Loads the registry without creating parent directories or the lock file if absent.
        ///
        /// Intended for read-only callers (such as shell completions) that must have zero
        /// filesystem side effects.
        pub fn load_readonly(&self) -> Result<ProjectRegistry, PadoError> {
            if !self.path.exists() {
                return Ok(ProjectRegistry::new());
            }
            if self.lock_path.exists()
                && let Ok(lock_file) = OpenOptions::new().read(true).open(&self.lock_path)
            {
                let _ = lock_file.lock_shared();
                let res = read_registry_from_path(&self.path);
                let _ = lock_file.unlock();
                return res;
            }
            read_registry_from_path(&self.path)
        }

        fn ensure_parent_dir(&self) -> Result<&Path, PadoError> {
            let parent = self.path.parent().ok_or_else(|| {
                PadoError::InvalidPath("project list path has no parent directory".to_string())
            })?;
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
            Ok(parent)
        }

        fn open_lock_file(&self) -> Result<File, PadoError> {
            self.ensure_parent_dir()?;
            OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&self.lock_path)
                .map_err(PadoError::Io)
        }
    }

    impl ProjectStore for JsonProjectStore {
        fn load(&self) -> Result<ProjectRegistry, PadoError> {
            if !self.path.exists() {
                return Ok(ProjectRegistry::new());
            }
            let lock_file = self.open_lock_file()?;
            lock_file.lock_shared()?;
            let res = read_registry_from_path(&self.path);
            let _ = lock_file.unlock();
            res
        }

        fn save(&self, registry: &ProjectRegistry) -> Result<(), PadoError> {
            let parent = self.ensure_parent_dir()?;
            let lock_file = self.open_lock_file()?;
            lock_file.lock()?;
            let res = write_registry_atomic(&self.path, parent, registry);
            let _ = lock_file.unlock();
            res
        }

        fn update<T, F>(&self, f: F) -> Result<T, PadoError>
        where
            F: FnOnce(&mut ProjectRegistry) -> Result<T, PadoError>,
        {
            let parent = self.ensure_parent_dir()?;
            let lock_file = self.open_lock_file()?;
            lock_file.lock()?;

            let result = (|| {
                let mut registry = read_registry_from_path(&self.path)?;
                let output = f(&mut registry)?;
                write_registry_atomic(&self.path, parent, &registry)?;
                Ok(output)
            })();

            let _ = lock_file.unlock();
            result
        }
    }

    fn sidecar_lock_path(path: &Path) -> PathBuf {
        let mut os: OsString = path.as_os_str().to_os_string();
        os.push(".lock");
        PathBuf::from(os)
    }

    fn read_registry_from_path(path: &Path) -> Result<ProjectRegistry, PadoError> {
        if !path.exists() {
            return Ok(ProjectRegistry::new());
        }
        let contents = fs::read_to_string(path)?;
        registry_from_json_str(&contents)
    }

    /// Parses a v1 or v2 `projects.json` document into a [`ProjectRegistry`].
    pub fn registry_from_json_str(contents: &str) -> Result<ProjectRegistry, PadoError> {
        let parsed: JsonRegistryFile = serde_json::from_str(contents)
            .map_err(|e| PadoError::SerializationError(format!("projects.json: {e}")))?;

        let mut registry = ProjectRegistry::new();
        for (key, mut project) in parsed.projects {
            if project.path.as_os_str().is_empty() {
                project.path = PathBuf::from(key);
            }
            registry.insert(project);
        }
        for (alias, target) in parsed.aliases {
            registry.set_alias(alias, PathBuf::from(target));
        }
        for (group, target) in parsed.preferred_checkouts {
            registry.set_preferred_checkout(group, PathBuf::from(target));
        }
        Ok(registry)
    }

    /// Serializes a [`ProjectRegistry`] to pretty-printed JSON compatible with `projects.json`.
    ///
    /// Returns [`PadoError::InvalidPath`] if any project path is not valid UTF-8.
    pub fn registry_to_json_string(registry: &ProjectRegistry) -> Result<String, PadoError> {
        let mut projects = BTreeMap::new();
        for (id, project) in registry.iter() {
            let key = id.as_path().to_str().ok_or_else(|| {
                PadoError::InvalidPath(format!(
                    "cannot persist non-UTF-8 project path to JSON: {}",
                    id.as_path().display()
                ))
            })?;
            if project.path.to_str().is_none() {
                return Err(PadoError::InvalidPath(format!(
                    "cannot persist non-UTF-8 project path to JSON: {}",
                    project.path.display()
                )));
            }
            projects.insert(key.to_string(), project.clone());
        }

        let mut aliases = BTreeMap::new();
        for (alias, target) in registry.aliases() {
            let target_str = target.to_str().ok_or_else(|| {
                PadoError::InvalidPath(format!(
                    "cannot persist non-UTF-8 alias target to JSON: {}",
                    target.display()
                ))
            })?;
            aliases.insert(alias.clone(), target_str.to_string());
        }

        let mut preferred_checkouts = BTreeMap::new();
        for (group, target) in registry.preferred_checkouts() {
            let target_str = target.to_str().ok_or_else(|| {
                PadoError::InvalidPath(format!(
                    "cannot persist non-UTF-8 checkout path to JSON: {}",
                    target.display()
                ))
            })?;
            preferred_checkouts.insert(group.clone(), target_str.to_string());
        }

        let file = JsonRegistryFile {
            schema_version: REGISTRY_SCHEMA_VERSION,
            projects,
            aliases,
            preferred_checkouts,
        };
        serde_json::to_string_pretty(&file)
            .map_err(|e| PadoError::SerializationError(format!("projects.json: {e}")))
    }

    fn write_registry_atomic(
        path: &Path,
        parent: &Path,
        registry: &ProjectRegistry,
    ) -> Result<(), PadoError> {
        let contents = registry_to_json_string(registry)?;
        let dir = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(contents.as_bytes())?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| PadoError::Io(e.error))?;

        #[cfg(unix)]
        if let Ok(dir_file) = File::open(dir) {
            let _ = dir_file.sync_all();
        }

        Ok(())
    }
}

#[cfg(feature = "persistence-json")]
pub use json_store::{JsonProjectStore, registry_from_json_str, registry_to_json_string};
