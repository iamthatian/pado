use std::fs;
use std::process::Command;

use libpado::{
    CheckoutRole, WorkspaceKind, discover_git_worktrees, discover_projects, inspect_git_worktree,
    inspect_workspace, resolve_nearest_package, resolve_roots,
};

#[test]
fn test_cargo_workspace_manifest_members_and_excludes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("naru");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(root.join("crates/naru-core/src")).unwrap();
    fs::create_dir_all(root.join("crates/naru-cli/src")).unwrap();
    fs::create_dir_all(root.join("crates/ignored-crate/src")).unwrap();
    fs::create_dir_all(root.join("examples/standalone-node")).unwrap();

    fs::write(
        root.join("Cargo.toml"),
        r#"
[workspace]
members = ["crates/*"]
exclude = ["crates/ignored-crate"]
"#,
    )
    .unwrap();
    fs::write(
        root.join("crates/naru-core/Cargo.toml"),
        "[package]\nname = \"naru-core\"\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/naru-cli/Cargo.toml"),
        "[package]\nname = \"naru-cli\"\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/ignored-crate/Cargo.toml"),
        "[package]\nname = \"ignored-crate\"\n",
    )
    .unwrap();
    fs::write(root.join("examples/standalone-node/package.json"), "{}").unwrap();

    let file_in_core = root.join("crates/naru-core/src/lib.rs");
    fs::write(&file_in_core, "pub fn hi() {}\n").unwrap();

    // 1. Separate package, workspace, and repo roots from a file inside a member crate.
    let roots = resolve_roots(&file_in_core).unwrap();
    assert_eq!(roots.package_root, Some(root.join("crates/naru-core")));
    assert_eq!(roots.workspace_root, Some(root.clone()));
    assert_eq!(roots.repo_root, Some(root.clone()));
    assert_eq!(roots.workspace_kind, Some(WorkspaceKind::Cargo));

    // 2. resolve_nearest_package resolves to the crate containing the file.
    assert_eq!(
        resolve_nearest_package(&file_in_core).unwrap(),
        root.join("crates/naru-core")
    );

    // 3. inspect_workspace distinguishes declared members from heuristic nested projects.
    let layout = inspect_workspace(&root).unwrap();
    assert_eq!(layout.kind, WorkspaceKind::Cargo);
    let member_names: Vec<&str> = layout
        .declared_members
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(member_names, vec!["naru-cli", "naru-core"]);
    assert!(
        layout
            .nested_projects
            .contains(&root.join("examples/standalone-node"))
    );
    assert!(
        layout
            .nested_projects
            .contains(&root.join("crates/ignored-crate"))
    );

    // 4. discover_projects avoids duplicate registration of declared workspace members,
    //    while still finding independent nested Git repositories.
    let independent = root.join("vendor-repo");
    fs::create_dir_all(independent.join(".git")).unwrap();
    fs::write(independent.join("go.mod"), "module example.com/v\n").unwrap();

    let discovered = discover_projects(tmp.path(), 4).unwrap();
    assert!(discovered.contains(&root));
    assert!(discovered.contains(&independent));
    assert!(!discovered.contains(&root.join("crates/naru-core")));
    assert!(!discovered.contains(&root.join("crates/naru-cli")));
}

#[test]
fn test_js_pnpm_and_package_json_workspaces() {
    let tmp = tempfile::tempdir().unwrap();

    // pnpm workspace
    let pnpm_ws = tmp.path().join("pnpm-mono");
    fs::create_dir_all(pnpm_ws.join("packages/ui")).unwrap();
    fs::create_dir_all(pnpm_ws.join("packages/internal")).unwrap();
    fs::write(
        pnpm_ws.join("pnpm-workspace.yaml"),
        "packages:\n  - 'packages/*'\n  - '!packages/internal'\n",
    )
    .unwrap();
    fs::write(pnpm_ws.join("packages/ui/package.json"), "{}").unwrap();
    fs::write(pnpm_ws.join("packages/internal/package.json"), "{}").unwrap();

    let pnpm_layout = inspect_workspace(&pnpm_ws).unwrap();
    assert_eq!(pnpm_layout.kind, WorkspaceKind::Pnpm);
    assert_eq!(pnpm_layout.declared_members.len(), 1);
    assert_eq!(pnpm_layout.declared_members[0].name, "ui");

    // npm/yarn package.json workspaces
    let npm_ws = tmp.path().join("npm-mono");
    fs::create_dir_all(npm_ws.join("apps/web")).unwrap();
    fs::create_dir_all(npm_ws.join("apps/legacy")).unwrap();
    fs::write(
        npm_ws.join("package.json"),
        r#"{ "private": true, "workspaces": { "packages": ["apps/*", "!apps/legacy"] } }"#,
    )
    .unwrap();
    fs::write(npm_ws.join("apps/web/package.json"), "{}").unwrap();
    fs::write(npm_ws.join("apps/legacy/package.json"), "{}").unwrap();

    let npm_layout = inspect_workspace(&npm_ws).unwrap();
    assert_eq!(npm_layout.kind, WorkspaceKind::NpmYarn);
    assert_eq!(npm_layout.declared_members.len(), 1);
    assert_eq!(npm_layout.declared_members[0].name, "web");
}

#[test]
fn test_git_worktree_discovery_and_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let main_repo = tmp.path().join("naru");
    fs::create_dir_all(&main_repo).unwrap();

    let run_git = |cwd: &std::path::Path, args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .expect("git must be installed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run_git(&main_repo, &["init"]);
    fs::write(main_repo.join("Cargo.toml"), "[package]\nname = \"naru\"\n").unwrap();
    run_git(&main_repo, &["add", "."]);
    run_git(&main_repo, &["commit", "-m", "initial"]);

    let linked_wt = tmp.path().join("naru-review");
    run_git(
        &main_repo,
        &[
            "worktree",
            "add",
            "-b",
            "review",
            linked_wt.to_str().unwrap(),
        ],
    );

    let main_info = inspect_git_worktree(&main_repo).unwrap();
    let wt_info = inspect_git_worktree(&linked_wt).unwrap();

    assert_eq!(main_info.role, CheckoutRole::Main);
    assert_eq!(wt_info.role, CheckoutRole::LinkedWorktree);
    assert_eq!(main_info.common_dir, wt_info.common_dir);
    assert_eq!(main_info.logical_group_key(), wt_info.logical_group_key());
    assert!(wt_info.worktree_name.is_some());

    let discovered = discover_git_worktrees(&linked_wt);
    assert_eq!(discovered.len(), 2);
    assert!(discovered.iter().any(|w| w.role == CheckoutRole::Main));
    assert!(
        discovered
            .iter()
            .any(|w| w.role == CheckoutRole::LinkedWorktree)
    );
}

#[cfg(feature = "persistence-json")]
#[test]
fn test_registry_logical_projects_aliases_tags_and_v1_migration() {
    use chrono::{TimeZone, Utc};
    use libpado::registry::store::{registry_from_json_str, registry_to_json_string};
    use libpado::{ProjectFilter, ProjectMetadata, ProjectRegistry, QueryOptions, SortOrder};
    use std::path::PathBuf;

    let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();

    // 1. v1 projects.json loads cleanly preserving rank, access_count, starred, and tags.
    let v1_json = r#"{
  "projects": {
    "/work/naru": {
      "path": "/work/naru",
      "name": "naru",
      "type": "rust",
      "last_accessed": "2023-11-14T22:13:20Z",
      "access_count": 42,
      "starred": true,
      "rank": 25.0,
      "tags": ["agents", "core"]
    }
  }
}"#;
    let mut reg = registry_from_json_str(v1_json).unwrap();
    let naru = reg.get(std::path::Path::new("/work/naru")).unwrap();
    assert_eq!(naru.access_count, 42);
    assert!(naru.starred);
    assert_eq!(naru.tags, vec!["agents", "core"]);

    // 2. Add a linked worktree in the same logical group; verify dampening and grouping.
    let wt_meta = ProjectMetadata::new("/work/naru-fix", "naru-fix", "rust")
        .with_worktree_identity(
            "/work/naru",
            CheckoutRole::LinkedWorktree,
            Some("naru-fix".into()),
        );
    reg.record_access(wt_meta, 10.0, 10_000.0, now);
    // Dampened by 0.5x -> rank should be 5.0, not 10.0.
    assert_eq!(
        reg.get(std::path::Path::new("/work/naru-fix"))
            .unwrap()
            .rank,
        5.0
    );

    // Associate main checkout into the same group.
    reg.get_mut(std::path::Path::new("/work/naru"))
        .unwrap()
        .project_group = Some("/work/naru".to_string());
    reg.get_mut(std::path::Path::new("/work/naru"))
        .unwrap()
        .checkout_role = Some(CheckoutRole::Main);

    // 3. Aliases resolve in query_projects.
    reg.set_alias("engine", PathBuf::from("/work/naru"));
    let alias_matches = reg.query(
        &QueryOptions {
            keywords: vec!["engine".into()],
            ..Default::default()
        },
        now,
    );
    assert_eq!(alias_matches.len(), 1);
    assert_eq!(alias_matches[0].project.path, PathBuf::from("/work/naru"));

    // 4. Logical view groups both checkouts into 1 logical project with Main as preferred.
    let views = reg.logical_projects(
        &ProjectFilter {
            tags: vec!["AGENTS".into()],
            ..Default::default()
        },
        SortOrder::Frecency,
        now,
    );
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].preferred.path, PathBuf::from("/work/naru"));
    assert_eq!(views[0].checkouts.len(), 2);
    assert_eq!(views[0].aliases, vec!["engine"]);

    // 5. Round-trip v2 JSON preserves aliases and preferred checkouts.
    reg.set_preferred_checkout("/work/naru", PathBuf::from("/work/naru-fix"));
    let v2_json = registry_to_json_string(&reg).unwrap();
    assert!(v2_json.contains("\"schema_version\": 2"));
    let reloaded: ProjectRegistry = registry_from_json_str(&v2_json).unwrap();
    assert_eq!(
        reloaded.resolve_alias("engine"),
        Some(std::path::Path::new("/work/naru"))
    );
    let views_reloaded =
        reloaded.logical_projects(&ProjectFilter::default(), SortOrder::Frecency, now);
    assert_eq!(
        views_reloaded[0].preferred.path,
        PathBuf::from("/work/naru-fix")
    );
}
