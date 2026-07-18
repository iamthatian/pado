//! Downstream consumer integration tests verifying that an application (such as an editor
//! or agent runtime) can consume `libpado` independently without depending on `pado` or `padofetch`.

use libpado::{
    BuildSystem, CommandAction, CommandOrigin, ExcludeMatcher, Invocation, ProjectType,
    detect_project_types, expand_tilde_with_home, find_project_root, list_project_files,
    resolve_builtin_command,
};
use std::ffi::OsString;
use std::fs;
use tempfile::TempDir;

#[test]
fn test_minimal_consumer_detection_indexing_and_command_plan() {
    let tmp = TempDir::new().unwrap();
    let fake_home = tmp.path().join("home");
    let proj = fake_home.join("work/service");
    let nested = proj.join("src/handlers");
    fs::create_dir_all(&nested).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"service\"\n").unwrap();
    fs::write(proj.join("Makefile"), "all:\n\techo hi\n").unwrap();
    fs::write(nested.join("health.rs"), "pub fn ok() {}\n").unwrap();

    // Explicit-home exclusion without ambient home-directory lookup.
    assert_eq!(
        expand_tilde_with_home("~/ignored", Some(&fake_home)),
        fake_home.join("ignored").to_string_lossy()
    );
    let excludes = ExcludeMatcher::with_home(&["~/ignored".to_string()], Some(&fake_home));
    assert!(excludes.matches_lexical(&fake_home.join("ignored/pkg")));
    assert!(!excludes.matches_lexical(&proj));

    // Granular root, ecosystem, multi-build-system, and file enumeration.
    let root = find_project_root(&nested).unwrap();
    assert_eq!(root, proj);
    assert!(detect_project_types(&root).contains(&ProjectType::Rust));
    assert_eq!(
        BuildSystem::detect_all(&root),
        vec![BuildSystem::Cargo, BuildSystem::Make]
    );

    let files = list_project_files(&root, Some("*.rs")).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file_name().unwrap(), "health.rs");

    // Structured command plan with explicit Builtin provenance.
    let spec = resolve_builtin_command(&root, CommandAction::Test)
        .unwrap()
        .with_extra_args(&[OsString::from("--nocapture")]);
    assert_eq!(spec.origin, CommandOrigin::Builtin(BuildSystem::Cargo));
    assert!(matches!(spec.invocation, Invocation::Direct { .. }));
    assert_eq!(spec.cwd, root);
}

#[cfg(all(feature = "config", feature = "persistence-json"))]
#[test]
fn test_full_embedder_registry_and_command_provenance_workflow() {
    use chrono::{TimeZone, Utc};
    use libpado::{
        JsonProjectStore, ProjectMetadata, ProjectStore, QueryOptions, resolve_command,
    };
    use std::path::Path;

    let tmp = TempDir::new().unwrap();
    let store_path = tmp.path().join("state/projects.json");
    let proj = tmp.path().join("agent-workspace");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"agent\"\n").unwrap();
    fs::write(
        proj.join(".pado.toml"),
        "[commands]\nverify = \"cargo clippy --all-targets\"\n",
    )
    .unwrap();

    // Editor / agent runtime manages its own explicit store path and timestamps.
    let store = JsonProjectStore::new(&store_path);
    let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();

    store
        .update(|registry| {
            let meta = ProjectMetadata::inspect(&proj);
            registry.record_access(meta, 1.0, 10_000.0, now);
            registry.add_tag(&proj, "workspace");
            registry.set_starred(&proj, true);
            Ok(())
        })
        .unwrap();

    let registry = store.load().unwrap();
    let matches = registry.query(
        &QueryOptions {
            keywords: vec!["agent".into()],
            starred_only: true,
            ..Default::default()
        },
        now,
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].project.path, proj);
    assert_eq!(matches[0].project.tags, vec!["workspace"]);

    // Runtime inspects provenance before executing: Builtin Direct vs ProjectConfig Shell.
    let test_plan = resolve_command(&proj, CommandAction::Test, &[])
        .unwrap()
        .unwrap();
    assert_eq!(
        test_plan.origin,
        CommandOrigin::Builtin(BuildSystem::Cargo)
    );
    assert!(matches!(test_plan.invocation, Invocation::Direct { .. }));

    let verify_plan = resolve_command(&proj, CommandAction::Custom("verify".into()), &[])
        .unwrap()
        .unwrap();
    assert_eq!(
        verify_plan.origin,
        CommandOrigin::ProjectConfig(proj.join(".pado.toml"))
    );
    assert!(matches!(verify_plan.invocation, Invocation::Shell { .. }));
    assert!(Path::new(&store_path).exists());
}
