use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

fn run_pado(args: &[&str], cwd: &Path, data_dir: &Path, config_dir: &Path) -> Output {
    Command::new(pado_bin())
        .args(args)
        .current_dir(cwd)
        .env("PADO_DATA_DIR", data_dir)
        .env("PADO_CONFIG_DIR", config_dir)
        .output()
        .expect("failed to run pado binary")
}

#[test]
fn test_composable_output_tags_aliases_inspect_and_worktrees() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("config");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&cfg).unwrap();

    // 1. Empty list --format json returns valid JSON `[]` and exits 0.
    let empty = run_pado(&["list", "--format", "json"], tmp.path(), &data, &cfg);
    assert!(empty.status.success());
    let parsed_empty: serde_json::Value =
        serde_json::from_slice(&empty.stdout).expect("empty list --format json must be valid JSON");
    assert_eq!(parsed_empty, serde_json::json!([]));

    // 2. Create a Cargo workspace with a Git repo + linked worktree, and a second project.
    let naru = tmp.path().join("naru");
    fs::create_dir_all(naru.join("crates/naru-core/src")).unwrap();
    fs::write(
        naru.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    fs::write(
        naru.join("crates/naru-core/Cargo.toml"),
        "[package]\nname = \"naru-core\"\n",
    )
    .unwrap();
    fs::write(naru.join("crates/naru-core/src/lib.rs"), "pub fn a() {}\n").unwrap();

    let run_git = |cwd: &Path, args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
    };
    run_git(&naru, &["init"]);
    run_git(&naru, &["add", "."]);
    run_git(&naru, &["commit", "-m", "init"]);

    let naru_wt = tmp.path().join("naru-fix");
    run_git(
        &naru,
        &["worktree", "add", "-b", "fix", naru_wt.to_str().unwrap()],
    );

    let doodle = tmp.path().join("doodle");
    fs::create_dir_all(&doodle).unwrap();
    fs::write(doodle.join("Cargo.toml"), "[package]\nname = \"doodle\"\n").unwrap();

    // Track main, worktree, and doodle.
    assert!(
        run_pado(&["add", naru.to_str().unwrap()], tmp.path(), &data, &cfg)
            .status
            .success()
    );
    assert!(
        run_pado(&["add", naru_wt.to_str().unwrap()], tmp.path(), &data, &cfg)
            .status
            .success()
    );
    assert!(
        run_pado(&["add", doodle.to_str().unwrap()], tmp.path(), &data, &cfg)
            .status
            .success()
    );

    // 3. Default `pado list --format json` groups logical projects (2 projects, not 3).
    let list_logical = run_pado(&["list", "--format", "json"], tmp.path(), &data, &cfg);
    assert!(list_logical.status.success());
    let logical_arr: Vec<serde_json::Value> = serde_json::from_slice(&list_logical.stdout).unwrap();
    assert_eq!(logical_arr.len(), 2);

    // `pado list --checkouts --format json` lists all 3 physical checkouts.
    let list_checkouts = run_pado(
        &["list", "--checkouts", "--format", "json"],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(list_checkouts.status.success());
    let checkouts_arr: Vec<serde_json::Value> =
        serde_json::from_slice(&list_checkouts.stdout).unwrap();
    assert_eq!(checkouts_arr.len(), 3);

    // 4. `pado tag add` + `pado list --tag graphics --format path --null`.
    let tag_out = run_pado(
        &["tag", "add", "doodle", "graphics"],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(tag_out.status.success(), "{:?}", tag_out);

    let nul_out = run_pado(
        &["list", "--tag", "graphics", "--format", "path", "--null"],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(nul_out.status.success());
    let parts: Vec<&[u8]> = nul_out
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(parts.len(), 1);
    assert!(String::from_utf8_lossy(parts[0]).ends_with("doodle"));

    // 5. `pado alias engine doodle` + `pado query engine --format json`.
    let alias_out = run_pado(&["alias", "engine", "doodle"], tmp.path(), &data, &cfg);
    assert!(alias_out.status.success(), "{:?}", alias_out);

    let query_alias = run_pado(
        &["query", "engine", "--format", "json"],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(query_alias.status.success());
    let q_arr: Vec<serde_json::Value> = serde_json::from_slice(&query_alias.stdout).unwrap();
    assert_eq!(q_arr.len(), 1);
    assert_eq!(q_arr[0]["name"], "doodle");

    // 6. `pado checkouts naru --format json` lists both main and linked-worktree.
    let co_out = run_pado(
        &["checkouts", "naru", "--format", "json"],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(co_out.status.success(), "{:?}", co_out);
    let co_arr: Vec<serde_json::Value> = serde_json::from_slice(&co_out.stdout).unwrap();
    assert_eq!(co_arr.len(), 2);

    // 7. `pado inspect --format json` from inside `crates/naru-core` separates roots and lists members.
    let insp = run_pado(
        &["inspect", "--format", "json"],
        &naru.join("crates/naru-core/src"),
        &data,
        &cfg,
    );
    assert!(insp.status.success(), "{:?}", insp);
    let insp_val: serde_json::Value = serde_json::from_slice(&insp.stdout).unwrap();
    assert_eq!(insp_val["workspace_kind"], "cargo");
    assert_eq!(insp_val["declared_members"].as_array().unwrap().len(), 1);
    assert_eq!(insp_val["declared_members"][0]["name"], "naru-core");
}
