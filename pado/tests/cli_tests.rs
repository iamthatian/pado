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
