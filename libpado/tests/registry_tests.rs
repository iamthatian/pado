#![cfg(feature = "registry")]

use chrono::{Duration, TimeZone, Utc};
use libpado::{
    InMemoryProjectStore, ProjectId, ProjectMetadata, ProjectRegistry, ProjectStore, QueryOptions,
    SortOrder, query_projects,
};
use std::path::PathBuf;

fn ts(secs: i64) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(1_700_000_000 + secs, 0).unwrap()
}

#[test]
fn test_pure_registry_lifecycle_tags_and_stars() {
    let mut reg = ProjectRegistry::new();
    let t0 = ts(0);
    let t1 = ts(60);

    let meta = ProjectMetadata::new("/work/alpha", "alpha", "rust");
    reg.upsert(meta.clone(), t0);

    let p = reg.get(std::path::Path::new("/work/alpha")).unwrap();
    assert_eq!(p.access_count, 1);
    assert_eq!(p.rank, 1.0);
    assert!(!p.starred);
    assert!(p.tags.is_empty());

    // Upsert preserves existing access_count/rank while updating timestamp.
    reg.touch(std::path::Path::new("/work/alpha"), t1);
    assert_eq!(
        reg.get(std::path::Path::new("/work/alpha"))
            .unwrap()
            .access_count,
        2
    );
    reg.upsert(meta, ts(120));
    assert_eq!(
        reg.get(std::path::Path::new("/work/alpha"))
            .unwrap()
            .access_count,
        2
    );

    // Tags and stars
    assert!(reg.add_tag(std::path::Path::new("/work/alpha"), "backend"));
    assert!(reg.add_tag(std::path::Path::new("/work/alpha"), "backend")); // idempotent
    assert_eq!(
        reg.get(std::path::Path::new("/work/alpha")).unwrap().tags,
        vec!["backend"]
    );
    assert!(reg.remove_tag(std::path::Path::new("/work/alpha"), "backend"));
    assert!(!reg.remove_tag(std::path::Path::new("/work/alpha"), "backend"));

    assert_eq!(
        reg.toggle_starred(std::path::Path::new("/work/alpha")),
        Some(true)
    );
    assert_eq!(reg.starred().len(), 1);
    assert!(reg.set_starred(std::path::Path::new("/work/alpha"), false));
    assert!(reg.starred().is_empty());

    assert!(reg.remove(std::path::Path::new("/work/alpha")).is_some());
    assert!(reg.is_empty());
}

#[test]
fn test_deterministic_sorting_tie_breakers() {
    let mut reg = ProjectRegistry::new();
    let now = ts(1000);

    // Identical timestamps, ranks, access_counts, and even names ("api").
    for path in ["/work/c/api", "/work/a/api", "/work/b/api"] {
        reg.upsert(ProjectMetadata::new(path, "api", "rust"), now);
    }

    for order in [
        SortOrder::Frecency,
        SortOrder::Access,
        SortOrder::Name,
        SortOrder::Time,
    ] {
        let paths: Vec<_> = reg
            .sorted(order, now)
            .into_iter()
            .map(|p| p.path.clone())
            .collect();
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/work/a/api"),
                PathBuf::from("/work/b/api"),
                PathBuf::from("/work/c/api"),
            ],
            "order {order:?} must tie-break deterministically by path"
        );
    }
}

#[test]
fn test_frecency_decay_aging_and_querying() {
    let mut reg = ProjectRegistry::new();
    let now = ts(100_000);

    reg.record_access(
        ProjectMetadata::new("/work/high", "high", "rust"),
        80.0,
        1000.0,
        now,
    );
    reg.record_access(
        ProjectMetadata::new("/work/low", "low", "node"),
        1.0,
        1000.0,
        now,
    );
    reg.record_access(
        ProjectMetadata::new("/work/star", "star", "rust"),
        1.0,
        1000.0,
        now,
    );
    assert!(reg.set_starred(std::path::Path::new("/work/star"), true));

    // Aging prunes low unstarred entry but retains starred entry.
    reg.age(20.0);
    assert!(!reg.contains(std::path::Path::new("/work/low")));
    assert!(reg.contains(std::path::Path::new("/work/star")));
    assert!(reg.contains(std::path::Path::new("/work/high")));

    // Query with filters and explicit timestamp.
    let matches = query_projects(
        &reg,
        &QueryOptions {
            keywords: vec![],
            exclude: Some(PathBuf::from("/work/high")),
            project_type: Some("RUST".into()),
            starred_only: true,
            ..Default::default()
        },
        now + Duration::minutes(5),
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].project.path, PathBuf::from("/work/star"));
}

#[test]
fn test_in_memory_store_transactional_update() {
    let store = InMemoryProjectStore::new();
    let now = ts(500);

    store
        .update(|reg| {
            reg.upsert(ProjectMetadata::new("/work/one", "one", "rust"), now);
            Ok(())
        })
        .unwrap();

    // Failed closure must not commit partial mutations.
    let err: Result<(), _> = store.update(|reg| {
        reg.upsert(ProjectMetadata::new("/work/two", "two", "go"), now);
        Err(libpado::PadoError::InvalidPath("abort".into()))
    });
    assert!(err.is_err());

    let loaded = store.load().unwrap();
    assert!(loaded.contains(std::path::Path::new("/work/one")));
    assert!(!loaded.contains(std::path::Path::new("/work/two")));
}

#[cfg(unix)]
#[test]
fn test_non_utf8_path_identity_preserved_in_memory() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let path_a = PathBuf::from(OsStr::from_bytes(b"/tmp/proj-\xfe"));
    let path_b = PathBuf::from(OsStr::from_bytes(b"/tmp/proj-\xff"));
    assert_ne!(
        ProjectId::new(path_a.clone()),
        ProjectId::new(path_b.clone())
    );

    let mut reg = ProjectRegistry::new();
    let now = ts(10);
    reg.upsert(ProjectMetadata::new(path_a.clone(), "a", "rust"), now);
    reg.upsert(ProjectMetadata::new(path_b.clone(), "b", "go"), now);

    // Distinct non-UTF-8 paths must not collide under lossy UTF-8 conversion.
    assert_eq!(reg.len(), 2);
    assert_eq!(reg.get(&path_a).unwrap().name, "a");
    assert_eq!(reg.get(&path_b).unwrap().name, "b");
}

#[cfg(feature = "persistence-json")]
mod json_store_tests {
    use super::*;
    use libpado::{JsonProjectStore, PadoError};
    use std::sync::{Arc, Barrier};
    use std::thread;
    use tempfile::TempDir;

    #[test]
    fn test_json_store_legacy_migration_and_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("projects.json");
        let legacy = r#"{
            "projects": {
                "/tmp/legacy": {
                    "path": "/tmp/legacy",
                    "name": "legacy",
                    "type": "rust",
                    "last_accessed": "2025-01-01T00:00:00Z",
                    "access_count": 4,
                    "starred": true
                }
            }
        }"#;
        std::fs::write(&path, legacy).unwrap();

        let store = JsonProjectStore::new(&path);
        let reg = store.load().unwrap();
        let p = reg.get(std::path::Path::new("/tmp/legacy")).unwrap();
        assert_eq!(p.access_count, 4);
        assert_eq!(p.effective_rank(), 4.0);
        assert!(p.starred);
        assert!(p.tags.is_empty());

        store.save(&reg).unwrap();
        let reloaded = store.load().unwrap();
        assert_eq!(reloaded, reg);
    }

    #[test]
    fn test_json_store_readonly_has_zero_side_effects() {
        let tmp = TempDir::new().unwrap();
        let missing_dir = tmp.path().join("does-not-exist");
        let store = JsonProjectStore::new(missing_dir.join("projects.json"));

        let reg = store.load_readonly().unwrap();
        assert!(reg.is_empty());
        assert!(!missing_dir.exists());
    }

    #[test]
    fn test_json_store_malformed_json_returns_serialization_error() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("projects.json");
        std::fs::write(&path, "{ not valid json").unwrap();

        let store = JsonProjectStore::new(&path);
        assert!(matches!(
            store.load(),
            Err(PadoError::SerializationError(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn test_json_store_rejects_non_utf8_paths_explicitly() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let tmp = TempDir::new().unwrap();
        let store = JsonProjectStore::new(tmp.path().join("projects.json"));
        let bad_path = PathBuf::from(OsStr::from_bytes(b"/tmp/bad-\xff-proj"));

        let mut reg = ProjectRegistry::new();
        reg.upsert(ProjectMetadata::new(bad_path, "bad", "rust"), ts(1));

        let err = store.save(&reg).unwrap_err();
        assert!(
            matches!(err, PadoError::InvalidPath(_)),
            "expected InvalidPath for non-UTF-8 JSON key, got {err:?}"
        );
    }

    #[test]
    fn test_json_store_concurrent_updates_preserve_all_writes() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("projects.json");
        let store = Arc::new(JsonProjectStore::new(&path));
        let threads = 8usize;
        let per_thread = 10usize;
        let barrier = Arc::new(Barrier::new(threads));

        let mut handles = Vec::new();
        for t in 0..threads {
            let store = Arc::clone(&store);
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                for i in 0..per_thread {
                    let proj_path = PathBuf::from(format!("/work/t{t}/p{i}"));
                    let now = ts((t * 100 + i) as i64);
                    store
                        .update(|reg| {
                            reg.record_access(
                                ProjectMetadata::new(proj_path, format!("p{i}"), "rust"),
                                1.0,
                                10_000.0,
                                now,
                            );
                            // Also bump a shared project to verify no lost counter increments.
                            reg.record_access(
                                ProjectMetadata::new("/work/shared", "shared", "rust"),
                                1.0,
                                10_000.0,
                                now,
                            );
                            Ok(())
                        })
                        .unwrap();
                }
            }));
        }

        for h in handles {
            h.join().unwrap();
        }

        let final_reg = store.load().unwrap();
        assert_eq!(final_reg.len(), threads * per_thread + 1);
        let shared = final_reg.get(std::path::Path::new("/work/shared")).unwrap();
        assert_eq!(shared.access_count, threads * per_thread);
    }
}
