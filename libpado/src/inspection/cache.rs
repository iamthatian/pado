//! Persistent SQLite and in-memory metadata caches keyed by normalized entity identity.
//!
//! Caching by normalized entity (e.g. `cargo:tokio@1.48.0`) rather than project directory
//! allows portfolio inspections to share cached lookups across all tracked repositories.

use chrono::{DateTime, Duration, Utc};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub const CACHE_SCHEMA_VERSION: u32 = 1;

/// Normalized cache lookup key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CacheKey {
    pub provider: String,
    pub capability: String,
    pub normalized_key: String,
    pub auth_scope: String,
}

impl CacheKey {
    pub fn public(
        provider: impl Into<String>,
        capability: impl Into<String>,
        normalized_key: impl Into<String>,
    ) -> Self {
        Self {
            provider: provider.into(),
            capability: capability.into(),
            normalized_key: normalized_key.into(),
            auth_scope: "public".to_string(),
        }
    }

    pub fn authenticated(
        provider: impl Into<String>,
        capability: impl Into<String>,
        normalized_key: impl Into<String>,
        auth_scope: impl Into<String>,
    ) -> Self {
        Self {
            provider: provider.into(),
            capability: capability.into(),
            normalized_key: normalized_key.into(),
            auth_scope: auth_scope.into(),
        }
    }
}

/// Stored cache payload with freshness and conditional HTTP metadata.
#[derive(Debug, Clone)]
pub struct CacheEntry {
    pub payload: String,
    pub etag: Option<String>,
    pub fetched_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl CacheEntry {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

/// Abstract cache backend implemented by [`SqliteCache`] and [`InMemoryCache`].
pub trait IntelligenceCache: Send + Sync {
    fn get(&self, key: &CacheKey) -> Option<CacheEntry>;
    fn put(&self, key: &CacheKey, payload: &str, etag: Option<&str>, ttl_secs: u64);
    fn get_backoff(&self, provider: &str, endpoint_scope: &str) -> Option<DateTime<Utc>>;
    fn set_backoff(&self, provider: &str, endpoint_scope: &str, retry_after: DateTime<Utc>);
}

/// Thread-safe in-memory cache for tests and ephemeral runs.
#[derive(Debug, Default)]
pub struct InMemoryCache {
    entries: Mutex<BTreeMap<CacheKey, CacheEntry>>,
    backoffs: Mutex<BTreeMap<(String, String), DateTime<Utc>>>,
}

impl InMemoryCache {
    pub fn new() -> Self {
        Self::default()
    }
}

impl IntelligenceCache for InMemoryCache {
    fn get(&self, key: &CacheKey) -> Option<CacheEntry> {
        self.entries.lock().ok()?.get(key).cloned()
    }

    fn put(&self, key: &CacheKey, payload: &str, etag: Option<&str>, ttl_secs: u64) {
        if let Ok(mut guard) = self.entries.lock() {
            let now = Utc::now();
            guard.insert(
                key.clone(),
                CacheEntry {
                    payload: payload.to_string(),
                    etag: etag.map(str::to_string),
                    fetched_at: now,
                    expires_at: now + Duration::seconds(ttl_secs as i64),
                },
            );
        }
    }

    fn get_backoff(&self, provider: &str, endpoint_scope: &str) -> Option<DateTime<Utc>> {
        self.backoffs
            .lock()
            .ok()?
            .get(&(provider.to_string(), endpoint_scope.to_string()))
            .copied()
    }

    fn set_backoff(&self, provider: &str, endpoint_scope: &str, retry_after: DateTime<Utc>) {
        if let Ok(mut guard) = self.backoffs.lock() {
            guard.insert(
                (provider.to_string(), endpoint_scope.to_string()),
                retry_after,
            );
        }
    }
}

/// Persistent SQLite intelligence cache (`provider_cache` + `provider_backoff`).
#[cfg(feature = "network")]
pub struct SqliteCache {
    conn: Mutex<rusqlite::Connection>,
}

#[cfg(feature = "network")]
impl SqliteCache {
    /// Opens or creates a SQLite cache database at `path`.
    ///
    /// If the existing file is corrupted, it is safely replaced because cache
    /// contents are disposable and rebuildable.
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create cache dir: {e}"))?;
        }

        let conn = match Self::open_and_init(path) {
            Ok(c) => c,
            Err(_) => {
                // Corrupted cache file: remove and rebuild cleanly
                let _ = std::fs::remove_file(path);
                Self::open_and_init(path)
                    .map_err(|e| format!("failed to initialize SQLite cache: {e}"))?
            }
        };

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Opens the default user cache location (`<cache_dir>/pado/intelligence.sqlite`).
    pub fn open_default() -> Result<Self, String> {
        let base = if let Some(override_dir) = std::env::var_os("PADO_CACHE_DIR") {
            std::path::PathBuf::from(override_dir)
        } else {
            dirs::cache_dir()
                .ok_or_else(|| "could not determine cache directory".to_string())?
                .join("pado")
        };
        Self::open(&base.join("intelligence.sqlite"))
    }

    fn open_and_init(path: &std::path::Path) -> Result<rusqlite::Connection, rusqlite::Error> {
        let conn = rusqlite::Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS provider_cache (
                 provider TEXT NOT NULL,
                 capability TEXT NOT NULL,
                 normalized_key TEXT NOT NULL,
                 authentication_scope TEXT NOT NULL,
                 schema_version INTEGER NOT NULL,
                 payload TEXT NOT NULL,
                 etag TEXT,
                 fetched_at INTEGER NOT NULL,
                 expires_at INTEGER NOT NULL,
                 PRIMARY KEY (provider, capability, normalized_key, authentication_scope)
             );
             CREATE INDEX IF NOT EXISTS idx_provider_cache_expires
                 ON provider_cache(expires_at);
             CREATE TABLE IF NOT EXISTS provider_backoff (
                 provider TEXT NOT NULL,
                 endpoint_scope TEXT NOT NULL,
                 retry_after INTEGER NOT NULL,
                 PRIMARY KEY (provider, endpoint_scope)
             );",
        )?;
        Ok(conn)
    }

    /// Deletes entries older than `max_age_secs` past expiry to keep the cache bounded.
    pub fn prune_expired(&self, grace_secs: i64) -> usize {
        let cutoff = Utc::now().timestamp() - grace_secs;
        self.conn
            .lock()
            .ok()
            .and_then(|c| {
                c.execute(
                    "DELETE FROM provider_cache WHERE expires_at < ?1",
                    rusqlite::params![cutoff],
                )
                .ok()
            })
            .unwrap_or(0)
    }
}

#[cfg(feature = "network")]
impl IntelligenceCache for SqliteCache {
    fn get(&self, key: &CacheKey) -> Option<CacheEntry> {
        let conn = self.conn.lock().ok()?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT payload, etag, fetched_at, expires_at
                 FROM provider_cache
                 WHERE provider = ?1
                   AND capability = ?2
                   AND normalized_key = ?3
                   AND authentication_scope = ?4
                   AND schema_version = ?5",
            )
            .ok()?;

        stmt.query_row(
            rusqlite::params![
                key.provider,
                key.capability,
                key.normalized_key,
                key.auth_scope,
                CACHE_SCHEMA_VERSION
            ],
            |row| {
                let payload: String = row.get(0)?;
                let etag: Option<String> = row.get(1)?;
                let fetched_ts: i64 = row.get(2)?;
                let expires_ts: i64 = row.get(3)?;
                Ok(CacheEntry {
                    payload,
                    etag,
                    fetched_at: DateTime::from_timestamp(fetched_ts, 0).unwrap_or_else(Utc::now),
                    expires_at: DateTime::from_timestamp(expires_ts, 0).unwrap_or_else(Utc::now),
                })
            },
        )
        .ok()
    }

    fn put(&self, key: &CacheKey, payload: &str, etag: Option<&str>, ttl_secs: u64) {
        let Ok(conn) = self.conn.lock() else {
            return;
        };
        let now = Utc::now();
        let expires = now + Duration::seconds(ttl_secs as i64);
        let _ = conn.execute(
            "INSERT INTO provider_cache (
                 provider, capability, normalized_key, authentication_scope,
                 schema_version, payload, etag, fetched_at, expires_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(provider, capability, normalized_key, authentication_scope)
             DO UPDATE SET
                 schema_version = excluded.schema_version,
                 payload = excluded.payload,
                 etag = excluded.etag,
                 fetched_at = excluded.fetched_at,
                 expires_at = excluded.expires_at",
            rusqlite::params![
                key.provider,
                key.capability,
                key.normalized_key,
                key.auth_scope,
                CACHE_SCHEMA_VERSION,
                payload,
                etag,
                now.timestamp(),
                expires.timestamp()
            ],
        );
    }

    fn get_backoff(&self, provider: &str, endpoint_scope: &str) -> Option<DateTime<Utc>> {
        let conn = self.conn.lock().ok()?;
        let ts: i64 = conn
            .query_row(
                "SELECT retry_after FROM provider_backoff WHERE provider = ?1 AND endpoint_scope = ?2",
                rusqlite::params![provider, endpoint_scope],
                |row| row.get(0),
            )
            .ok()?;
        DateTime::from_timestamp(ts, 0)
    }

    fn set_backoff(&self, provider: &str, endpoint_scope: &str, retry_after: DateTime<Utc>) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO provider_backoff (provider, endpoint_scope, retry_after)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(provider, endpoint_scope)
                 DO UPDATE SET retry_after = excluded.retry_after",
                rusqlite::params![provider, endpoint_scope, retry_after.timestamp()],
            );
        }
    }
}
