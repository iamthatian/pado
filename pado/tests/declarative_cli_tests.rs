//! Integration tests for composable detection CLI (`pado detect`, `pado types`,
//! `pado commands`, `pado list --ecosystem/--build-system/--workspace`) and user `[[detectors]]`.

use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn pado_cmd(config_dir: &Path, data_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pado"));
    cmd.env("PADO_CONFIG_DIR", config_dir);
    cmd.env("PADO_DATA_DIR", data_dir);
    cmd
}

#[test]
fn detect_json_and_explain_report_multidimensional_evidence() {
    let cfg = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();

    fs::create_dir(proj.path().join(".git")).unwrap();
    fs::write(
        proj.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\n",
    )
    .unwrap();
    fs::write(proj.path().join("Makefile"), "lint:\n\tcargo clippy\n").unwrap();
    fs::write(proj.path().join("Dockerfile"), "FROM rust:latest\n").unwrap();
    fs::write(proj.path().join("justfile"), "check:\n\tcargo test\n").unwrap();

    let out = pado_cmd(cfg.path(), data.path())
        .args(["detect", "--json"])
        .arg(proj.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["vcs"], "git");
    assert!(
        json["ecosystems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "cargo")
    );
    assert!(
        json["build_systems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "make")
    );
    assert!(
        json["task_runners"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "just")
    );
    assert!(
        json["infrastructure"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "docker")
    );
    assert!(!json["evidence"].as_array().unwrap().is_empty());

    let explain = pado_cmd(cfg.path(), data.path())
        .args(["detect", "--explain"])
        .arg(proj.path())
        .output()
        .unwrap();
    assert!(explain.status.success());
    let text = String::from_utf8_lossy(&explain.stdout);
    assert!(text.contains("Evidence:"));
    assert!(text.contains("Cargo.toml"));
    assert!(text.contains("Makefile"));
}

#[test]
fn types_json_lists_builtin_and_user_detectors() {
    let cfg = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    fs::write(
        cfg.path().join("config.toml"),
        r#"
[[detectors]]
id = "jai"
category = "ecosystem"
root_marker = true
[detectors.match]
all_files = ["build.jai", "main.jai"]
[detectors.commands]
build = ["jai", "build.jai"]
"#,
    )
    .unwrap();

    let out = pado_cmd(cfg.path(), data.path())
        .args(["types", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let arr: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        arr.iter()
            .any(|d| d["id"] == "cargo" && d["source"] == "builtin")
    );
    assert!(
        arr.iter()
            .any(|d| d["id"] == "jai" && d["source"] == "user-config")
    );
}

#[test]
fn commands_alias_discovers_level2_tasks_with_provenance() {
    let cfg = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();

    fs::write(
        proj.path().join("package.json"),
        r#"{"name": "app", "scripts": {"dev": "vite", "lint": "eslint ."}}"#,
    )
    .unwrap();
    fs::write(
        proj.path().join("pnpm-lock.yaml"),
        "lockfileVersion: '9.0'\n",
    )
    .unwrap();
    fs::write(proj.path().join("justfile"), "deploy:\n\techo deploy\n").unwrap();

    let out = pado_cmd(cfg.path(), data.path())
        .current_dir(proj.path())
        .args(["commands", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let records: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        records
            .iter()
            .any(|r| r["name"] == "dev" && r["source"] == "pnpm:package.json")
    );
    assert!(
        records
            .iter()
            .any(|r| r["name"] == "deploy" && r["source"] == "just:justfile")
    );
}

#[test]
fn list_filters_by_ecosystem_and_build_system() {
    let cfg = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let rust_proj = TempDir::new().unwrap();
    let cmake_proj = TempDir::new().unwrap();

    fs::write(
        rust_proj.path().join("Cargo.toml"),
        "[package]\nname = \"r\"\n",
    )
    .unwrap();
    fs::write(cmake_proj.path().join("CMakeLists.txt"), "project(c)\n").unwrap();

    for p in [rust_proj.path(), cmake_proj.path()] {
        let status = pado_cmd(cfg.path(), data.path())
            .args(["add", "--quiet"])
            .arg(p)
            .status()
            .unwrap();
        assert!(status.success());
    }

    let eco = pado_cmd(cfg.path(), data.path())
        .args(["list", "--ecosystem", "cargo", "--json"])
        .output()
        .unwrap();
    assert!(eco.status.success());
    let eco_list: Vec<serde_json::Value> = serde_json::from_slice(&eco.stdout).unwrap();
    assert_eq!(eco_list.len(), 1);

    let bs = pado_cmd(cfg.path(), data.path())
        .args(["list", "--build-system", "cmake", "--json"])
        .output()
        .unwrap();
    assert!(bs.status.success());
    let bs_list: Vec<serde_json::Value> = serde_json::from_slice(&bs.stdout).unwrap();
    assert_eq!(bs_list.len(), 1);
}
