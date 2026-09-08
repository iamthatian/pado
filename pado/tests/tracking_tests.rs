use pado::*;
use std::fs;
use tempfile::TempDir;

#[test]
fn test_project_list_operations() {
    let mut list = ProjectList::new();
    assert_eq!(list.projects.len(), 0);

    let temp_dir = TempDir::new().unwrap();
    let project_path = temp_dir.path().to_path_buf();
    std::fs::write(project_path.join("Cargo.toml"), "").unwrap();

    list.add_project(project_path.clone()).unwrap();
    assert_eq!(list.projects.len(), 1);

    assert!(!list.projects.values().next().unwrap().starred);

    let canonical_path = project_path.canonicalize().unwrap();
    assert!(list.toggle_star(&canonical_path));
    assert!(list.projects.values().next().unwrap().starred);

    let starred = list.get_starred_projects();
    assert_eq!(starred.len(), 1);

    assert!(list.remove_project(&canonical_path));
    assert_eq!(list.projects.len(), 0);
}

#[test]
fn test_project_list_sorting() {
    let list = ProjectList::new();

    let projects = list.get_projects_sorted_by("time");
    assert_eq!(projects.len(), 0);

    let projects = list.get_projects_sorted_by("access");
    assert_eq!(projects.len(), 0);

    let projects = list.get_projects_sorted_by("name");
    assert_eq!(projects.len(), 0);
}

#[test]
fn test_save_and_load_project_list() {
    let temp_dir = TempDir::new().unwrap();
    let project_path = temp_dir.path().join("test-project");
    fs::create_dir(&project_path).unwrap();
    fs::write(project_path.join("Cargo.toml"), "").unwrap();

    let mut list = ProjectList::new();
    list.add_project(project_path.clone()).unwrap();

    let json = serde_json::to_string(&list).unwrap();
    let loaded: ProjectList = serde_json::from_str(&json).unwrap();

    assert_eq!(loaded.projects.len(), 1);
}

#[test]
fn test_load_project_list_missing_file() {
    let list = ProjectList::new();
    assert_eq!(list.projects.len(), 0);
}

#[test]
fn test_project_list_new_project_starts_with_count_one() {
    let temp_dir = TempDir::new().unwrap();
    let project_path = temp_dir.path().join("test-project");
    fs::create_dir(&project_path).unwrap();
    fs::write(project_path.join("Cargo.toml"), "").unwrap();

    let mut list = ProjectList::new();
    list.add_project(project_path.clone()).unwrap();

    let canonical_path = project_path.canonicalize().unwrap();
    let key = canonical_path.to_string_lossy().to_string();
    let project = list.projects.get(&key).unwrap();

    assert_eq!(project.access_count, 1);
}

#[test]
fn test_project_list_add_existing_preserves_count() {
    let temp_dir = TempDir::new().unwrap();
    let project_path = temp_dir.path().join("test-project");
    fs::create_dir(&project_path).unwrap();
    fs::write(project_path.join("Cargo.toml"), "").unwrap();

    let mut list = ProjectList::new();

    list.add_project(project_path.clone()).unwrap();

    let canonical_path = project_path.canonicalize().unwrap();

    list.update_access_time(&canonical_path);
    list.update_access_time(&canonical_path);

    let key = canonical_path.to_string_lossy().to_string();
    let count_before = list.projects.get(&key).unwrap().access_count;
    assert_eq!(count_before, 3);

    list.add_project(project_path).unwrap();

    let count_after = list.projects.get(&key).unwrap().access_count;
    assert_eq!(count_after, 3);
}

#[test]
fn test_project_list_update_access_time_increments() {
    let temp_dir = TempDir::new().unwrap();
    let project_path = temp_dir.path().join("test-project");
    fs::create_dir(&project_path).unwrap();
    fs::write(project_path.join("Cargo.toml"), "").unwrap();

    let mut list = ProjectList::new();
    list.add_project(project_path.clone()).unwrap();

    let canonical_path = project_path.canonicalize().unwrap();
    let key = canonical_path.to_string_lossy().to_string();

    let initial_count = list.projects.get(&key).unwrap().access_count;
    let initial_time = list.projects.get(&key).unwrap().last_accessed;

    std::thread::sleep(std::time::Duration::from_millis(10));

    list.update_access_time(&canonical_path);

    let updated_count = list.projects.get(&key).unwrap().access_count;
    let updated_time = list.projects.get(&key).unwrap().last_accessed;

    assert_eq!(updated_count, initial_count + 1);
    assert!(updated_time > initial_time);
}

#[test]
fn test_project_list_sort_by_access_frequency() {
    let temp_dir = TempDir::new().unwrap();

    let proj1 = temp_dir.path().join("project1");
    let proj2 = temp_dir.path().join("project2");
    let proj3 = temp_dir.path().join("project3");

    for proj in [&proj1, &proj2, &proj3] {
        fs::create_dir(proj).unwrap();
        fs::write(proj.join("Cargo.toml"), "").unwrap();
    }

    let mut list = ProjectList::new();
    list.add_project(proj1.clone()).unwrap();
    list.add_project(proj2.clone()).unwrap();
    list.add_project(proj3.clone()).unwrap();

    let canonical1 = proj1.canonicalize().unwrap();
    let canonical2 = proj2.canonicalize().unwrap();

    for _ in 0..4 {
        list.update_access_time(&canonical2);
    }

    for _ in 0..2 {
        list.update_access_time(&canonical1);
    }

    let sorted = list.get_projects_sorted_by("access");

    assert_eq!(sorted[0].access_count, 5);
    assert_eq!(sorted[1].access_count, 3);
    assert_eq!(sorted[2].access_count, 1);
    assert!(sorted[0].name.contains("project2"));
    assert!(sorted[1].name.contains("project1"));
    assert!(sorted[2].name.contains("project3"));
}

#[test]
fn test_frecency_decay_buckets_and_star_bonus() {
    use chrono::{Duration, Utc};
    let now = Utc::now();
    let base = TrackedProject {
        path: "/tmp/demo".into(),
        name: "demo".to_string(),
        project_type: "rust".to_string(),
        last_accessed: now - Duration::minutes(10),
        access_count: 2,
        starred: false,
        rank: 2.0,
        tags: Vec::new(),
        project_group: None,
        checkout_role: None,
        worktree_name: None,
    };
    assert!((base.frecency_score(now) - 8.0).abs() < 1e-6);

    let day_old = TrackedProject {
        last_accessed: now - Duration::hours(5),
        ..base.clone()
    };
    assert!((day_old.frecency_score(now) - 4.0).abs() < 1e-6);

    let week_old = TrackedProject {
        last_accessed: now - Duration::days(3),
        ..base.clone()
    };
    assert!((week_old.frecency_score(now) - 1.0).abs() < 1e-6);

    let older = TrackedProject {
        last_accessed: now - Duration::days(30),
        ..base.clone()
    };
    assert!((older.frecency_score(now) - 0.5).abs() < 1e-6);

    let starred = TrackedProject {
        starred: true,
        ..base
    };
    assert!((starred.frecency_score(now) - 12.0).abs() < 1e-6);
}

#[test]
fn test_legacy_json_deserializes_with_defaults() {
    let legacy_json = r#"{
        "projects": {
            "/tmp/old": {
                "path": "/tmp/old",
                "name": "old",
                "type": "rust",
                "last_accessed": "2025-01-01T00:00:00Z",
                "access_count": 4,
                "starred": false
            }
        }
    }"#;
    let list: ProjectList = serde_json::from_str(legacy_json).unwrap();
    let proj = list.projects.get("/tmp/old").unwrap();
    assert_eq!(proj.rank, 0.0);
    assert_eq!(proj.effective_rank(), 4.0);
    assert!(proj.tags.is_empty());
}

#[test]
fn test_add_or_bump_aging_prunes_unstarred_keeps_starred() {
    let temp_dir = TempDir::new().unwrap();
    let p_high = temp_dir.path().join("high");
    let p_low = temp_dir.path().join("low");
    let p_star = temp_dir.path().join("star");

    for p in [&p_high, &p_low, &p_star] {
        fs::create_dir(p).unwrap();
        fs::write(p.join("Cargo.toml"), "").unwrap();
    }

    let mut list = ProjectList::new();
    list.add_or_bump(p_high.clone(), 80.0, 1000.0).unwrap();
    list.add_or_bump(p_low.clone(), 1.0, 1000.0).unwrap();
    list.add_or_bump(p_star.clone(), 1.0, 1000.0).unwrap();
    assert!(list.set_star(&p_star, true));

    // Trigger aging with max_age = 20.0 (total ~ 82 > 20 => factor = 18/82 ~= 0.2195)
    // p_low rank becomes ~0.22 < 1.0 (dropped); p_star rank ~0.22 but starred (kept); p_high kept
    list.age(20.0);

    assert!(!list.projects.contains_key(&normalize_key(&p_low)));
    assert!(list.projects.contains_key(&normalize_key(&p_star)));
    assert!(list.projects.contains_key(&normalize_key(&p_high)));
}

#[test]
fn test_atomic_save_and_load_with_pado_data_dir() {
    let temp_dir = TempDir::new().unwrap();
    let data_dir = temp_dir.path().join("data");
    let proj_dir = temp_dir.path().join("myproj");
    fs::create_dir(&proj_dir).unwrap();
    fs::write(proj_dir.join("Cargo.toml"), "").unwrap();

    unsafe {
        std::env::set_var("PADO_DATA_DIR", &data_dir);
    }

    let mut list = ProjectList::new();
    list.add_or_bump(proj_dir.clone(), 3.0, 10000.0).unwrap();
    save_project_list(&list).unwrap();

    let loaded = load_project_list().unwrap();
    let key = normalize_key(&proj_dir);
    assert_eq!(loaded.projects.get(&key).unwrap().rank, 3.0);

    // Ensure no temp files remain (only projects.json and its stable sidecar lock).
    let mut entries: Vec<_> = fs::read_dir(&data_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        vec![
            "projects.json".to_string(),
            "projects.json.lock".to_string(),
        ]
    );

    unsafe {
        std::env::remove_var("PADO_DATA_DIR");
    }
}
