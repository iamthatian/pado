use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn padofetch_bin() -> &'static str {
    env!("CARGO_BIN_EXE_padofetch")
}

fn run_padofetch(args: &[&str], cwd: &Path, data_dir: &Path) -> Output {
    Command::new(padofetch_bin())
        .args(args)
        .current_dir(cwd)
        .env("PADO_DATA_DIR", data_dir)
        .output()
        .expect("failed to run padofetch binary")
}

#[test]
fn test_padofetch_status_single_and_multi_project_json() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    fs::create_dir_all(&data).unwrap();

    let repo = tmp.path().join("demo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();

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
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);

    // 1. Single-project `padofetch --json status` reports Clean Git repo.
    let single = run_padofetch(&["--json", "status"], &repo, &data);
    assert!(single.status.success(), "{:?}", single);
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&single.stdout).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["project"], "demo");
    assert_eq!(rows[0]["vcs"], "Git");
    assert_eq!(rows[0]["status"], "Clean");

    // Modify tracked file -> status becomes Modified.
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.2.0\"\n",
    )
    .unwrap();
    let dirty = run_padofetch(&["--json", "status"], &repo, &data);
    assert!(dirty.status.success(), "{:?}", dirty);
    let dirty_rows: Vec<serde_json::Value> = serde_json::from_slice(&dirty.stdout).unwrap();
    assert_eq!(dirty_rows[0]["status"], "Modified");

    // 2. Multi-project `padofetch --json status --all` reads projects.json.
    let canon = repo.canonicalize().unwrap();
    let registry_json = serde_json::json!({
        "schema_version": 2,
        "projects": {
            canon.to_string_lossy().to_string(): {
                "path": canon.to_string_lossy().to_string(),
                "name": "demo",
                "type": "rust",
                "last_accessed": "2026-12-22T00:00:00Z",
                "access_count": 1,
                "starred": false,
                "rank": 1.0,
                "tags": ["core"]
            }
        }
    });
    fs::write(
        data.join("projects.json"),
        serde_json::to_string_pretty(&registry_json).unwrap(),
    )
    .unwrap();

    let multi = run_padofetch(&["--json", "status", "--all"], tmp.path(), &data);
    assert!(multi.status.success(), "{:?}", multi);
    let multi_rows: Vec<serde_json::Value> = serde_json::from_slice(&multi.stdout).unwrap();
    assert_eq!(multi_rows.len(), 1);
    assert_eq!(multi_rows[0]["project"], "demo");
    assert_eq!(multi_rows[0]["status"], "Modified");
}
