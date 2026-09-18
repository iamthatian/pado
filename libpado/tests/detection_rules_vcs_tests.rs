use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use libpado::{
    CheckState, CustomProjectTypeRule, RootEntries, SearchConfig, SearchPresetConfig,
    VcsStatusOptions, detect_project_type_names, escape_regex_literal, extract_matched_keyword,
    inspect_vcs_status, resolve_search_preset, validate_project_type_rules,
};

#[test]
fn test_custom_project_type_rules_precedence_and_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("jai-app");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("build.jai"), "// build\n").unwrap();
    fs::write(root.join("Dockerfile"), "FROM scratch\n").unwrap();

    let mut rules = BTreeMap::new();
    rules.insert(
        "jai".to_string(),
        CustomProjectTypeRule {
            markers: vec!["build.jai".into(), "*.jai".into()],
            commands: BTreeMap::from([("build".into(), "jai build.jai".into())]),
            enabled: true,
        },
    );
    rules.insert(
        "docker".to_string(),
        CustomProjectTypeRule {
            markers: Vec::new(),
            commands: BTreeMap::new(),
            enabled: false, // disable built-in docker detector
        },
    );
    validate_project_type_rules(&rules).unwrap();

    let entries = RootEntries::scan(&root).unwrap();
    let types = detect_project_type_names(&root, &entries, &rules, None);
    assert_eq!(types, vec!["jai"]);

    // Per-project override language takes highest precedence.
    let with_override = detect_project_type_names(&root, &entries, &rules, Some("custom-lang"));
    assert_eq!(with_override, vec!["custom-lang", "jai"]);

    // Invalid glob fails validation cleanly.
    let mut bad = BTreeMap::new();
    bad.insert(
        "broken".to_string(),
        CustomProjectTypeRule {
            markers: vec!["[unclosed".into()],
            ..Default::default()
        },
    );
    assert!(validate_project_type_rules(&bad).is_err());
}

#[cfg(feature = "config")]
#[test]
fn test_command_resolution_precedence_and_listing() {
    use libpado::{
        CommandAction, CommandOrigin, ProjectConfig, list_commands, resolve_command_full,
    };

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("mixed");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"mixed\"\n").unwrap();
    fs::write(root.join("build.jai"), "").unwrap();
    fs::write(
        root.join(".pado.toml"),
        "[commands]\nverify = \"./scripts/verify.sh\"\n",
    )
    .unwrap();

    let mut custom_types = BTreeMap::new();
    custom_types.insert(
        "jai".to_string(),
        CustomProjectTypeRule {
            markers: vec!["build.jai".into()],
            commands: BTreeMap::from([("build".into(), "jai build.jai".into())]),
            enabled: true,
        },
    );

    let cfg_path = root.join(".pado.toml");
    let project_cfg = ProjectConfig::load(&root).unwrap().unwrap();

    // .pado.toml wins for verify
    let verify = resolve_command_full(
        &root,
        CommandAction::Custom("verify".into()),
        Some((&project_cfg, cfg_path.as_path())),
        &custom_types,
        &[],
    )
    .unwrap();
    assert_eq!(
        verify.origin,
        CommandOrigin::ProjectConfig(cfg_path.clone())
    );
    assert_eq!(verify.invocation.mode_label(), "shell");

    // custom project type wins over builtin Cargo for build
    let build = resolve_command_full(
        &root,
        CommandAction::Build,
        Some((&project_cfg, cfg_path.as_path())),
        &custom_types,
        &[],
    )
    .unwrap();
    assert_eq!(
        build.origin,
        CommandOrigin::CustomProjectType("jai".to_string())
    );

    // builtin Cargo still resolves test directly
    let test = resolve_command_full(
        &root,
        CommandAction::Test,
        Some((&project_cfg, cfg_path.as_path())),
        &custom_types,
        &[],
    )
    .unwrap();
    assert_eq!(test.invocation.mode_label(), "direct");

    let all = list_commands(
        &root,
        Some((&project_cfg, cfg_path.as_path())),
        &custom_types,
    );
    let names: Vec<&str> = all.iter().map(|s| s.action.as_str()).collect();
    assert!(names.contains(&"build"));
    assert!(names.contains(&"test"));
    assert!(names.contains(&"verify"));
}

#[test]
fn test_search_preset_resolution_and_escaping() {
    assert_eq!(escape_regex_literal("C++?"), r"C\+\+\?");

    let mut global = SearchConfig::default();
    global.presets.insert(
        "todo".to_string(),
        SearchPresetConfig {
            exclude: Some(vec!["**/vendor/**".into()]),
            ..Default::default()
        },
    );

    let mut project = SearchConfig::default();
    project.presets.insert(
        "todo".to_string(),
        SearchPresetConfig {
            keywords: Some(vec!["SAFETY".into(), "SECURITY".into()]),
            ..Default::default()
        },
    );

    // Project keywords replace global/built-in keywords while inheriting pattern, case_sensitive, exclude.
    let resolved = resolve_search_preset("todo", Some(&global), Some(&project), None).unwrap();
    assert_eq!(resolved.keywords, vec!["SAFETY", "SECURITY"]);
    assert!(resolved.case_sensitive);
    assert_eq!(resolved.exclude, vec!["**/vendor/**"]);
    assert!(resolved.pattern.contains("SAFETY|SECURITY"));
    assert!(!resolved.pattern.contains("FIXME"));

    assert_eq!(
        extract_matched_keyword("SAFETY(invariant):", &resolved.keywords, true),
        Some("SAFETY".to_string())
    );
}

#[test]
fn test_unified_vcs_status_clean_dirty_and_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("demo");
    fs::create_dir_all(&repo).unwrap();

    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
    };

    run_git(&["init"]);
    fs::write(repo.join("README.md"), "hello\n").unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);

    // Unchecked when opt-in flags are false.
    let minimal = inspect_vcs_status(&repo, VcsStatusOptions::default())
        .unwrap()
        .unwrap();
    assert_eq!(minimal.tracked_dirty, CheckState::Unchecked);
    assert_eq!(minimal.has_conflicts, CheckState::Unchecked);
    assert_eq!(minimal.upstream, CheckState::Unchecked);

    // Clean check.
    let clean = inspect_vcs_status(
        &repo,
        VcsStatusOptions {
            include_dirty: true,
            include_untracked: false,
            include_upstream: true,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(clean.has_conflicts, CheckState::Known(false));
    assert_eq!(clean.upstream, CheckState::Unknown); // no upstream configured

    // Simulate in-progress merge conflict via MERGE_HEAD.
    fs::write(
        repo.join(".git/MERGE_HEAD"),
        "0000000000000000000000000000000000000000\n",
    )
    .unwrap();
    let conflict = inspect_vcs_status(
        &repo,
        VcsStatusOptions {
            include_dirty: true,
            include_untracked: false,
            include_upstream: false,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(conflict.has_conflicts, CheckState::Known(true));
}
