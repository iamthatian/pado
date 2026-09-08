use chrono::Utc;
use pado::{ProjectList, QueryOptions, TrackedProject, query_projects};
use std::path::PathBuf;

fn make_project(path: &str, name: &str, ptype: &str, rank: f64, starred: bool) -> TrackedProject {
    TrackedProject {
        path: PathBuf::from(path),
        name: name.to_string(),
        project_type: ptype.to_string(),
        last_accessed: Utc::now(),
        access_count: rank as usize,
        starred,
        rank,
        tags: Vec::new(),
        project_group: None,
        checkout_role: None,
        worktree_name: None,
    }
}

#[test]
fn test_multi_keyword_ordered_matching() {
    let mut list = ProjectList::new();
    list.projects.insert(
        "/work/acme/api".into(),
        make_project("/work/acme/api", "api", "rust", 5.0, false),
    );
    list.projects.insert(
        "/work/beta/api".into(),
        make_project("/work/beta/api", "api", "node", 10.0, false),
    );

    let matches = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["acme".into(), "api".into()],
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].project.path, PathBuf::from("/work/acme/api"));

    // Out-of-order keywords should not match
    let wrong_order = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["api".into(), "acme".into()],
            ..Default::default()
        },
        Utc::now(),
    );
    assert!(wrong_order.is_empty());
}

#[test]
fn test_smart_case_matching() {
    let mut list = ProjectList::new();
    list.projects.insert(
        "/work/MyApp".into(),
        make_project("/work/MyApp", "MyApp", "rust", 5.0, false),
    );
    list.projects.insert(
        "/work/myapp".into(),
        make_project("/work/myapp", "myapp", "rust", 5.0, false),
    );

    let lower = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["myapp".into()],
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(lower.len(), 2);

    let upper = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["MyApp".into()],
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(upper.len(), 1);
    assert_eq!(upper[0].project.name, "MyApp");
}

#[test]
fn test_basename_exact_and_partial_boost() {
    let mut list = ProjectList::new();
    // Higher base rank, but query only matches parent path or partial name
    list.projects.insert(
        "/work/pado/pado-docs".into(),
        make_project("/work/pado/pado-docs", "pado-docs", "git", 3.0, false),
    );
    list.projects.insert(
        "/work/pado".into(),
        make_project("/work/pado", "pado", "rust", 2.0, false),
    );

    let matches = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["pado".into()],
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(matches.len(), 2);
    // Exact basename "pado" gets 4x boost (2*4*4=32) vs partial "pado-docs" 2x boost (3*4*2=24)
    assert_eq!(matches[0].project.name, "pado");
}

#[test]
fn test_exclude_type_and_starred_filters() {
    let mut list = ProjectList::new();
    list.projects.insert(
        "/work/alpha".into(),
        make_project("/work/alpha", "alpha", "rust", 10.0, true),
    );
    list.projects.insert(
        "/work/alpha-js".into(),
        make_project("/work/alpha-js", "alpha-js", "node", 10.0, false),
    );

    let matches = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["alpha".into()],
            exclude: Some(PathBuf::from("/work/alpha")),
            project_type: None,
            starred_only: false,
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].project.name, "alpha-js");

    let rust_starred = query_projects(
        &list,
        &QueryOptions {
            keywords: vec![],
            exclude: None,
            project_type: Some("RUST".into()),
            starred_only: true,
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(rust_starred.len(), 1);
    assert_eq!(rust_starred[0].project.name, "alpha");
}

#[test]
fn test_fuzzy_subsequence_fallback() {
    let mut list = ProjectList::new();
    list.projects.insert(
        "/work/padofetch".into(),
        make_project("/work/padofetch", "padofetch", "rust", 4.0, false),
    );

    let matches = query_projects(
        &list,
        &QueryOptions {
            keywords: vec!["pdfh".into()],
            ..Default::default()
        },
        Utc::now(),
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].project.name, "padofetch");
}
