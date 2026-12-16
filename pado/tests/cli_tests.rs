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
fn test_cli_add_quiet_and_non_project() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");
    let non_proj = tmp.path().join("empty");
    fs::create_dir(&non_proj).unwrap();

    let quiet_out = pd_cmd(&data, &cfg)
        .current_dir(&non_proj)
        .args(["add", "--quiet"])
        .output()
        .unwrap();
    assert!(quiet_out.status.success());
    assert!(quiet_out.stdout.is_empty());
    assert!(quiet_out.stderr.is_empty());

    let loud_out = pd_cmd(&data, &cfg)
        .current_dir(&non_proj)
        .arg("add")
        .output()
        .unwrap();
    assert!(!loud_out.status.success());

    let proj = tmp.path().join("rust-app");
    fs::create_dir(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();

    let ok_out = pd_cmd(&data, &cfg)
        .current_dir(&proj)
        .arg("add")
        .output()
        .unwrap();
    assert!(ok_out.status.success());
}

#[test]
fn test_cli_query_keywords_list_score_exclude_type_starred() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let acme = tmp.path().join("acme-rust");
    let beta = tmp.path().join("beta-node");
    fs::create_dir(&acme).unwrap();
    fs::create_dir(&beta).unwrap();
    fs::write(acme.join("Cargo.toml"), "").unwrap();
    fs::write(beta.join("package.json"), "{}").unwrap();

    assert!(
        pd_cmd(&data, &cfg)
            .args(["add", "--score", "5"])
            .arg(&acme)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pd_cmd(&data, &cfg)
            .arg("add")
            .arg(&beta)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pd_cmd(&data, &cfg)
            .arg("star")
            .arg(&acme)
            .status()
            .unwrap()
            .success()
    );

    let q_acme = pd_cmd(&data, &cfg)
        .args(["query", "acme"])
        .output()
        .unwrap();
    assert!(q_acme.status.success());
    assert_eq!(
        String::from_utf8_lossy(&q_acme.stdout).trim(),
        acme.canonicalize().unwrap().to_string_lossy()
    );

    let q_list = pd_cmd(&data, &cfg)
        .args(["query", "--list", "--score"])
        .output()
        .unwrap();
    assert!(q_list.status.success());
    let list_str = String::from_utf8_lossy(&q_list.stdout);
    assert!(list_str.contains("acme-rust"));
    assert!(list_str.contains("beta-node"));

    let q_excl = pd_cmd(&data, &cfg)
        .arg("query")
        .arg("--exclude")
        .arg(&acme)
        .arg("acme")
        .output()
        .unwrap();
    assert!(!q_excl.status.success());

    let q_type = pd_cmd(&data, &cfg)
        .args(["query", "--type", "node"])
        .output()
        .unwrap();
    assert!(q_type.status.success());
    assert_eq!(
        String::from_utf8_lossy(&q_type.stdout).trim(),
        beta.canonicalize().unwrap().to_string_lossy()
    );

    let q_star = pd_cmd(&data, &cfg)
        .args(["query", "--starred"])
        .output()
        .unwrap();
    assert!(q_star.status.success());
    assert_eq!(
        String::from_utf8_lossy(&q_star.stdout).trim(),
        acme.canonicalize().unwrap().to_string_lossy()
    );
}

#[test]
fn test_cli_list_star_remove_cleanup_clear() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let p1 = tmp.path().join("proj-one");
    let p2 = tmp.path().join("proj-two");
    fs::create_dir(&p1).unwrap();
    fs::create_dir(&p2).unwrap();
    fs::write(p1.join("Cargo.toml"), "").unwrap();
    fs::write(p2.join("go.mod"), "module example\n").unwrap();

    assert!(
        pd_cmd(&data, &cfg)
            .arg("add")
            .arg(&p1)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pd_cmd(&data, &cfg)
            .arg("add")
            .arg(&p2)
            .status()
            .unwrap()
            .success()
    );

    // Star and unstar using relative paths from tmp.path()
    assert!(
        pd_cmd(&data, &cfg)
            .current_dir(tmp.path())
            .args(["star", "proj-one"])
            .status()
            .unwrap()
            .success()
    );
    let starred_list = pd_cmd(&data, &cfg)
        .args(["list", "--starred", "--path"])
        .output()
        .unwrap();
    assert!(starred_list.status.success());
    assert!(String::from_utf8_lossy(&starred_list.stdout).contains("proj-one"));

    assert!(
        pd_cmd(&data, &cfg)
            .current_dir(tmp.path())
            .args(["star", "--unstar", "proj-one"])
            .status()
            .unwrap()
            .success()
    );

    // Filter by type and show score
    let list_go = pd_cmd(&data, &cfg)
        .args(["list", "--type", "go", "--score"])
        .output()
        .unwrap();
    assert!(list_go.status.success());
    let go_out = String::from_utf8_lossy(&list_go.stdout);
    assert!(go_out.contains("proj-two"));
    assert!(!go_out.contains("proj-one"));

    // Delete p2 from disk and run cleanup
    fs::remove_dir_all(&p2).unwrap();
    let cleanup = pd_cmd(&data, &cfg).arg("cleanup").output().unwrap();
    assert!(cleanup.status.success());
    assert!(String::from_utf8_lossy(&cleanup.stdout).contains("Removed 1 missing"));

    // Remove p1, re-add, then clear --yes
    assert!(
        pd_cmd(&data, &cfg)
            .arg("remove")
            .arg(&p1)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pd_cmd(&data, &cfg)
            .arg("add")
            .arg(&p1)
            .status()
            .unwrap()
            .success()
    );
    let clear = pd_cmd(&data, &cfg)
        .args(["clear", "--yes"])
        .output()
        .unwrap();
    assert!(clear.status.success());
    assert!(String::from_utf8_lossy(&clear.stdout).contains("Cleared 1"));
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

#[test]
fn test_cli_workspace_root_flag() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let mono = tmp.path().join("mono");
    let alpha = mono.join("crates").join("alpha");
    let src = alpha.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        mono.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    fs::write(alpha.join("Cargo.toml"), "[package]\nname = \"alpha\"\n").unwrap();

    let pkg_out = pd_cmd(&data, &cfg).current_dir(&src).output().unwrap();
    assert!(pkg_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&pkg_out.stdout).trim(),
        alpha.canonicalize().unwrap().to_string_lossy()
    );

    for flag in ["-w", "--workspace"] {
        let ws_out = pd_cmd(&data, &cfg)
            .current_dir(&src)
            .arg(flag)
            .output()
            .unwrap();
        assert!(ws_out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&ws_out.stdout).trim(),
            mono.canonicalize().unwrap().to_string_lossy()
        );
    }
}
