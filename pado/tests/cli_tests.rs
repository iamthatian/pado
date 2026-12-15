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
fn test_cli_doctor_and_completions() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    fs::create_dir_all(&cfg).unwrap();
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
