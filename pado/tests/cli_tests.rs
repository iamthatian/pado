use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn pd_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pd")
}

fn pd_cmd(data_dir: &Path, config_dir: &Path) -> Command {
    let mut cmd = Command::new(pd_bin());
    cmd.env("PADO_DATA_DIR", data_dir)
        .env("PADO_CONFIG_DIR", config_dir);
    cmd
}

#[test]
fn test_cli_build_test_run_exec_files_and_type_from_subdir() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");
    let proj = tmp.path().join("my-rust-proj");
    let subdir = proj.join("src").join("nested");
    fs::create_dir_all(&subdir).unwrap();
    fs::create_dir(proj.join(".git")).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(proj.join(".gitignore"), "ignored.log\n").unwrap();
    fs::write(proj.join("ignored.log"), "secret").unwrap();
    fs::write(subdir.join("main.rs"), "fn main() {}\n").unwrap();
    fs::write(
        proj.join(".pado.toml"),
        "[commands]\nbuild = \"echo built-ok\"\ntest = \"echo tested-ok\"\nrun = \"echo ran-ok\"\ncustom = \"echo custom-ok\"\n",
    )
    .unwrap();

    for (subcmd, expected) in [
        ("build", "built-ok"),
        ("test", "tested-ok"),
        ("run", "ran-ok"),
    ] {
        let out = pd_cmd(&data, &cfg)
            .current_dir(&subdir)
            .arg(subcmd)
            .output()
            .unwrap();
        assert!(out.status.success(), "{subcmd} failed");
        assert!(String::from_utf8_lossy(&out.stdout).contains(expected));
    }

    let exec_out = pd_cmd(&data, &cfg)
        .current_dir(&subdir)
        .args(["exec", "custom"])
        .output()
        .unwrap();
    assert!(exec_out.status.success());
    assert!(String::from_utf8_lossy(&exec_out.stdout).contains("custom-ok"));

    let type_out = pd_cmd(&data, &cfg)
        .current_dir(&subdir)
        .arg("type")
        .output()
        .unwrap();
    assert!(type_out.status.success());
    assert!(String::from_utf8_lossy(&type_out.stdout).contains("rust"));

    let files_out = pd_cmd(&data, &cfg)
        .current_dir(&subdir)
        .arg("files")
        .output()
        .unwrap();
    assert!(files_out.status.success());
    let files_str = String::from_utf8_lossy(&files_out.stdout);
    assert!(files_str.contains("main.rs"));
    assert!(!files_str.contains("ignored.log"));
}

#[test]
fn test_cli_import_zoxide_and_projectile() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let real_proj = tmp.path().join("real-proj");
    let non_proj = tmp.path().join("plain-dir");
    fs::create_dir(&real_proj).unwrap();
    fs::create_dir(&non_proj).unwrap();
    fs::write(real_proj.join("Cargo.toml"), "").unwrap();

    let zoxide_dump = tmp.path().join("zoxide.txt");
    fs::write(
        &zoxide_dump,
        format!(
            "  42.5 {}\n  10.0 {}\n   5.0 {}\n",
            real_proj.display(),
            non_proj.display(),
            tmp.path().join("does-not-exist").display()
        ),
    )
    .unwrap();

    let imp_z = pd_cmd(&data, &cfg)
        .args(["import", "--from", "zoxide"])
        .arg(&zoxide_dump)
        .output()
        .unwrap();
    assert!(imp_z.status.success());
    assert!(String::from_utf8_lossy(&imp_z.stdout).contains("Imported 1 project(s)"));

    let q = pd_cmd(&data, &cfg)
        .args(["query", "--score", "real"])
        .output()
        .unwrap();
    assert!(q.status.success());
    assert!(String::from_utf8_lossy(&q.stdout).contains("real-proj"));

    // Projectile import
    let data2 = tmp.path().join("data2");
    let eld = tmp.path().join("projectile-bookmarks.eld");
    fs::write(
        &eld,
        format!(
            ";; -*- coding: utf-8 -*-\n(\"{}/\" \"{}\")\n",
            real_proj.display(),
            tmp.path().join("missing").display()
        ),
    )
    .unwrap();

    let imp_p = pd_cmd(&data2, &cfg)
        .args(["import", "--from", "projectile"])
        .arg(&eld)
        .output()
        .unwrap();
    assert!(imp_p.status.success());
    assert!(String::from_utf8_lossy(&imp_p.stdout).contains("Imported 1 project(s)"));
}

#[test]
fn test_cli_doctor_and_completions() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let doc = pd_cmd(&data, &cfg).arg("doctor").output().unwrap();
    assert!(doc.status.success());
    assert!(String::from_utf8_lossy(&doc.stdout).contains("Pado Diagnostics"));

    let comp = pd_cmd(&data, &cfg)
        .args(["completions", "zsh"])
        .output()
        .unwrap();
    assert!(comp.status.success());
    assert!(String::from_utf8_lossy(&comp.stdout).contains("#compdef pd"));
}
