use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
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

#[test]
fn test_cli_init_all_shells_and_syntax() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    for shell in ["zsh", "bash", "fish", "nushell", "powershell"] {
        let out = pd_cmd(&data, &cfg).args(["init", shell]).output().unwrap();
        assert!(out.status.success(), "init {shell} failed");
        assert!(!out.stdout.is_empty());
    }

    let custom = pd_cmd(&data, &cfg)
        .args(["init", "zsh", "--cmd", "j", "--hook", "prompt"])
        .output()
        .unwrap();
    assert!(custom.status.success());
    let custom_str = String::from_utf8_lossy(&custom.stdout);
    assert!(custom_str.contains("j()"));
    assert!(custom_str.contains("ji()"));
    assert!(custom_str.contains("precmd_functions"));

    let no_cmd = pd_cmd(&data, &cfg)
        .args(["init", "zsh", "--no-cmd", "--hook", "none"])
        .output()
        .unwrap();
    assert!(no_cmd.status.success());
    let no_cmd_str = String::from_utf8_lossy(&no_cmd.stdout);
    assert!(!no_cmd_str.lines().any(|l| l.starts_with("p()")));
    assert!(!no_cmd_str.lines().any(|l| l.starts_with("pi()")));
    assert!(!no_cmd_str.contains("chpwd_functions"));

    // Syntax check generated bash and zsh scripts if shells exist
    for (shell_arg, bin) in [("bash", "bash"), ("zsh", "zsh")] {
        let generated = pd_cmd(&data, &cfg)
            .args(["init", shell_arg])
            .output()
            .unwrap();
        assert!(generated.status.success());

        if let Ok(mut child) = Command::new(bin)
            .arg("-n")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            if let Some(stdin) = child.stdin.as_mut() {
                stdin.write_all(&generated.stdout).unwrap();
            }
            let status = child.wait_with_output().unwrap();
            assert!(
                status.status.success(),
                "{bin} -n failed: {}",
                String::from_utf8_lossy(&status.stderr)
            );
        }
    }
}
