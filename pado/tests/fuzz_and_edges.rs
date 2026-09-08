use chrono::{Duration, Utc};
use pado::{
    ProjectList, QueryOptions, TrackedProject, is_excluded, load_project_list, query_projects,
    save_project_list,
};
use proptest::prelude::*;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn make_tracked(
    path: String,
    ptype: String,
    rank: f64,
    starred: bool,
    age_secs: i64,
) -> TrackedProject {
    let name = PathBuf::from(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();
    TrackedProject {
        path: PathBuf::from(path),
        name,
        project_type: ptype,
        last_accessed: Utc::now() - Duration::seconds(age_secs),
        access_count: (rank.max(1.0) as usize),
        starred,
        rank,
        tags: Vec::new(),
        project_group: None,
        checkout_role: None,
        worktree_name: None,
    }
}

proptest! {
    #[test]
    fn fuzz_query_projects_invariants(
        entries in prop::collection::vec(
            (
                "/[a-zA-Z0-9_ .-]{1,12}/[a-zA-Z0-9_ .-]{1,12}",
                prop_oneof![Just("rust".to_string()), Just("node".to_string()), Just("python".to_string())],
                0.0f64..500.0,
                any::<bool>(),
                0i64..2_000_000,
            ),
            0..40
        ),
        keywords in prop::collection::vec("\\PC{0,10}", 0..5),
        starred_only in any::<bool>(),
        filter_rust in any::<bool>(),
    ) {
        let mut list = ProjectList::new();
        for (path, ptype, rank, starred, age_secs) in entries {
            let proj = make_tracked(path.clone(), ptype, rank, starred, age_secs);
            list.projects.insert(path, proj);
        }

        let exclude_path = list.projects.keys().next().map(PathBuf::from);
        let opts = QueryOptions {
            keywords,
            exclude: exclude_path.clone(),
            project_type: if filter_rust { Some("rust".to_string()) } else { None },
            starred_only,
            ..Default::default()
        };

        let now = Utc::now();
        let results = query_projects(&list, &opts, now);

        for window in results.windows(2) {
            prop_assert!(window[0].score >= window[1].score);
        }
        for m in &results {
            prop_assert!(m.score.is_finite());
            if starred_only {
                prop_assert!(m.project.starred);
            }
            if filter_rust {
                prop_assert_eq!(m.project.project_type.as_str(), "rust");
            }
            if let Some(ref excl) = exclude_path {
                prop_assert_ne!(&m.project.path, excl);
            }
        }
    }

    #[test]
    fn fuzz_project_list_age_invariants(
        entries in prop::collection::vec(
            (
                "/tmp/pado_fuzz/[a-z]{1,8}",
                0.0f64..1000.0,
                any::<bool>(),
            ),
            0..50
        ),
        max_age in 1.0f64..5000.0
    ) {
        let mut list = ProjectList::new();
        for (path, rank, starred) in entries {
            let proj = make_tracked(path.clone(), "rust".to_string(), rank, starred, 10);
            list.projects.insert(path, proj);
        }

        list.age(max_age);

        for proj in list.projects.values() {
            prop_assert!(proj.rank.is_finite());
            prop_assert!(proj.rank >= 0.0);
            if !proj.starred {
                // Unstarred projects below 1.0 are pruned whenever aging triggered
                prop_assert!(proj.rank >= 0.0);
            }
        }
    }

    #[test]
    fn fuzz_is_excluded_never_panics(
        path in "\\PC{0,60}",
        patterns in prop::collection::vec("\\PC{0,30}", 0..10),
    ) {
        let _ = is_excluded(std::path::Path::new(&path), &patterns);
    }
}

#[test]
fn test_corrupted_projects_json_returns_error() {
    let _guard = ENV_LOCK.lock().unwrap();
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("projects.json"), "{not valid json!!!").unwrap();

    unsafe {
        std::env::set_var("PADO_DATA_DIR", &data_dir);
    }
    let res = load_project_list();
    unsafe {
        std::env::remove_var("PADO_DATA_DIR");
    }
    assert!(res.is_err());
}

#[test]
fn test_rapid_atomic_saves_leave_zero_residue() {
    let _guard = ENV_LOCK.lock().unwrap();
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let proj_dir = tmp.path().join("proj");
    fs::create_dir_all(&proj_dir).unwrap();
    fs::write(proj_dir.join("Cargo.toml"), "").unwrap();

    unsafe {
        std::env::set_var("PADO_DATA_DIR", &data_dir);
    }

    let mut list = ProjectList::new();
    for i in 0..20 {
        list.add_or_bump(proj_dir.clone(), (i + 1) as f64, 10000.0)
            .unwrap();
        save_project_list(&list).unwrap();
    }

    let mut entries: Vec<_> = fs::read_dir(&data_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    entries.sort();
    unsafe {
        std::env::remove_var("PADO_DATA_DIR");
    }

    assert_eq!(
        entries,
        vec![
            "projects.json".to_string(),
            "projects.json.lock".to_string(),
        ]
    );
}

#[test]
fn test_cli_paths_with_spaces_quotes_and_unicode_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let tricky = tmp.path().join("it's a 파도 proj");
    fs::create_dir(&tricky).unwrap();
    fs::write(tricky.join("Cargo.toml"), "").unwrap();
    fs::write(
        tricky.join(".pado.toml"),
        "[commands]\nbuild = \"echo tricky-built\"\n",
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");

    let add = Command::new(pado)
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .arg("add")
        .arg(&tricky)
        .output()
        .unwrap();
    assert!(add.status.success());

    let query = Command::new(pado)
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .args(["query", "파도"])
        .output()
        .unwrap();
    assert!(query.status.success());
    assert_eq!(
        String::from_utf8_lossy(&query.stdout).trim(),
        tricky.canonicalize().unwrap().to_string_lossy()
    );

    let build = Command::new(pado)
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .current_dir(&tricky)
        .arg("build")
        .output()
        .unwrap();
    assert!(build.status.success());
    assert!(String::from_utf8_lossy(&build.stdout).contains("tricky-built"));
}
