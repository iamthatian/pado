use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

fn pado_cmd(data_dir: &Path, config_dir: &Path) -> Command {
    let mut cmd = Command::new(pado_bin());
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

    let quiet_out = pado_cmd(&data, &cfg)
        .current_dir(&non_proj)
        .args(["add", "--quiet"])
        .output()
        .unwrap();
    assert!(quiet_out.status.success());
    assert!(quiet_out.stdout.is_empty());
    assert!(quiet_out.stderr.is_empty());

    let loud_out = pado_cmd(&data, &cfg)
        .current_dir(&non_proj)
        .arg("add")
        .output()
        .unwrap();
    assert!(!loud_out.status.success());

    let proj = tmp.path().join("rust-app");
    fs::create_dir(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();

    let ok_out = pado_cmd(&data, &cfg)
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
        pado_cmd(&data, &cfg)
            .args(["add", "--score", "5"])
            .arg(&acme)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pado_cmd(&data, &cfg)
            .arg("add")
            .arg(&beta)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pado_cmd(&data, &cfg)
            .arg("star")
            .arg(&acme)
            .status()
            .unwrap()
            .success()
    );

    let q_acme = pado_cmd(&data, &cfg)
        .args(["query", "acme"])
        .output()
        .unwrap();
    assert!(q_acme.status.success());
    assert_eq!(
        String::from_utf8_lossy(&q_acme.stdout).trim(),
        acme.canonicalize().unwrap().to_string_lossy()
    );

    let q_list = pado_cmd(&data, &cfg)
        .args(["query", "--list", "--score"])
        .output()
        .unwrap();
    assert!(q_list.status.success());
    let list_str = String::from_utf8_lossy(&q_list.stdout);
    assert!(list_str.contains("acme-rust"));
    assert!(list_str.contains("beta-node"));

    let q_excl = pado_cmd(&data, &cfg)
        .arg("query")
        .arg("--exclude")
        .arg(&acme)
        .arg("acme")
        .output()
        .unwrap();
    assert!(!q_excl.status.success());

    let q_type = pado_cmd(&data, &cfg)
        .args(["query", "--type", "node"])
        .output()
        .unwrap();
    assert!(q_type.status.success());
    assert_eq!(
        String::from_utf8_lossy(&q_type.stdout).trim(),
        beta.canonicalize().unwrap().to_string_lossy()
    );

    let q_star = pado_cmd(&data, &cfg)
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
        pado_cmd(&data, &cfg)
            .arg("add")
            .arg(&p1)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pado_cmd(&data, &cfg)
            .arg("add")
            .arg(&p2)
            .status()
            .unwrap()
            .success()
    );

    // Star and unstar using relative paths from tmp.path()
    assert!(
        pado_cmd(&data, &cfg)
            .current_dir(tmp.path())
            .args(["star", "proj-one"])
            .status()
            .unwrap()
            .success()
    );
    let starred_list = pado_cmd(&data, &cfg)
        .args(["list", "--starred", "--path"])
        .output()
        .unwrap();
    assert!(starred_list.status.success());
    assert!(String::from_utf8_lossy(&starred_list.stdout).contains("proj-one"));

    assert!(
        pado_cmd(&data, &cfg)
            .current_dir(tmp.path())
            .args(["star", "--unstar", "proj-one"])
            .status()
            .unwrap()
            .success()
    );

    // Filter by type and show score
    let list_go = pado_cmd(&data, &cfg)
        .args(["list", "--type", "go", "--score"])
        .output()
        .unwrap();
    assert!(list_go.status.success());
    let go_out = String::from_utf8_lossy(&list_go.stdout);
    assert!(go_out.contains("proj-two"));
    assert!(!go_out.contains("proj-one"));

    // Delete p2 from disk and run cleanup
    fs::remove_dir_all(&p2).unwrap();
    let cleanup = pado_cmd(&data, &cfg).arg("cleanup").output().unwrap();
    assert!(cleanup.status.success());
    assert!(String::from_utf8_lossy(&cleanup.stdout).contains("Removed 1 missing"));

    // Remove p1, re-add, then clear --yes
    assert!(
        pado_cmd(&data, &cfg)
            .arg("remove")
            .arg(&p1)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pado_cmd(&data, &cfg)
            .arg("add")
            .arg(&p1)
            .status()
            .unwrap()
            .success()
    );
    let clear = pado_cmd(&data, &cfg)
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
        let out = pado_cmd(&data, &cfg)
            .current_dir(&subdir)
            .arg(subcmd)
            .output()
            .unwrap();
        assert!(out.status.success(), "{subcmd} failed");
        assert!(String::from_utf8_lossy(&out.stdout).contains(expected));
    }

    let exec_out = pado_cmd(&data, &cfg)
        .current_dir(&subdir)
        .args(["exec", "custom"])
        .output()
        .unwrap();
    assert!(exec_out.status.success());
    assert!(String::from_utf8_lossy(&exec_out.stdout).contains("custom-ok"));

    let type_out = pado_cmd(&data, &cfg)
        .current_dir(&subdir)
        .arg("type")
        .output()
        .unwrap();
    assert!(type_out.status.success());
    assert!(String::from_utf8_lossy(&type_out.stdout).contains("rust"));

    let files_out = pado_cmd(&data, &cfg)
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

    let imp_z = pado_cmd(&data, &cfg)
        .args(["import", "--from", "zoxide"])
        .arg(&zoxide_dump)
        .output()
        .unwrap();
    assert!(imp_z.status.success());
    assert!(String::from_utf8_lossy(&imp_z.stdout).contains("Imported 1 project(s)"));

    let q = pado_cmd(&data, &cfg)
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

    let imp_p = pado_cmd(&data2, &cfg)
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

    let doc = pado_cmd(&data, &cfg).arg("doctor").output().unwrap();
    assert!(doc.status.success());
    assert!(String::from_utf8_lossy(&doc.stdout).contains("Pado Diagnostics"));

    let comp = pado_cmd(&data, &cfg)
        .args(["completions", "zsh"])
        .output()
        .unwrap();
    assert!(comp.status.success());
    assert!(String::from_utf8_lossy(&comp.stdout).contains("#compdef pado"));
}

#[test]
fn test_cli_init_all_shells_and_syntax() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    for shell in ["zsh", "bash", "fish", "nushell", "powershell"] {
        let out = pado_cmd(&data, &cfg)
            .args(["init", shell])
            .output()
            .unwrap();
        assert!(out.status.success(), "init {shell} failed");
        assert!(!out.stdout.is_empty());
    }

    let custom = pado_cmd(&data, &cfg)
        .args(["init", "zsh", "--cmd", "j", "--hook", "prompt"])
        .output()
        .unwrap();
    assert!(custom.status.success());
    let custom_str = String::from_utf8_lossy(&custom.stdout);
    assert!(custom_str.contains("j()"));
    assert!(custom_str.contains("ji()"));
    assert!(custom_str.contains("precmd_functions"));

    let no_cmd = pado_cmd(&data, &cfg)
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
        let generated = pado_cmd(&data, &cfg)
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

    let pkg_out = pado_cmd(&data, &cfg).current_dir(&src).output().unwrap();
    assert!(pkg_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&pkg_out.stdout).trim(),
        alpha.canonicalize().unwrap().to_string_lossy()
    );

    for flag in ["-w", "--workspace"] {
        let ws_out = pado_cmd(&data, &cfg)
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

#[test]
fn test_exit_code_propagation_and_silent_exit() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");
    let proj = tmp.path().join("exit-proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"exit-proj\"\n").unwrap();
    fs::write(
        proj.join(".pado.toml"),
        "[commands]\nfail42 = \"exit 42\"\n",
    )
    .unwrap();

    // Child exit code is preserved without an extra "pado:" banner
    let out42 = pado_cmd(&data, &cfg)
        .current_dir(&proj)
        .args(["exec", "fail42"])
        .output()
        .unwrap();
    assert_eq!(out42.status.code(), Some(42));
    assert!(!String::from_utf8_lossy(&out42.stderr).contains("pado:"));

    // Missing custom command prints its message and exits 1 without extra "pado:" wrapper
    let missing = pado_cmd(&data, &cfg)
        .current_dir(&proj)
        .args(["exec", "nope"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(stderr.contains("Command 'nope' not found"));
    assert!(!stderr.contains("pado:"));
}

#[test]
fn test_cli_dynamic_completions_bash_zsh_fish_and_read_only() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let p_alpha = tmp.path().join("proj-alpha");
    let p_beta = tmp.path().join("proj-beta");
    fs::create_dir_all(&p_alpha).unwrap();
    fs::create_dir_all(&p_beta).unwrap();
    fs::write(p_alpha.join("Cargo.toml"), "[package]\nname = \"alpha\"\n").unwrap();
    fs::write(p_beta.join("go.mod"), "module beta\n").unwrap();
    fs::write(
        p_alpha.join(".pado.toml"),
        "[commands]\ndeploy = \"echo deploy\"\nlint = \"cargo clippy\"\n",
    )
    .unwrap();

    // Register projects and star proj-alpha so it ranks first by frecency
    assert!(
        pado_cmd(&data, &cfg)
            .arg("add")
            .arg("--quiet")
            .arg(&p_alpha)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pado_cmd(&data, &cfg)
            .arg("add")
            .arg("--quiet")
            .arg(&p_beta)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        pado_cmd(&data, &cfg)
            .arg("star")
            .arg(&p_alpha)
            .status()
            .unwrap()
            .success()
    );

    let db_path = data.join("projects.json");
    let db_before = fs::read_to_string(&db_path).unwrap();

    // Dynamic registration scripts work for bash, zsh, and fish
    for shell in ["bash", "zsh", "fish"] {
        let reg = pado_cmd(&data, &cfg)
            .env("COMPLETE", shell)
            .output()
            .unwrap();
        assert!(
            reg.status.success(),
            "COMPLETE={shell} registration failed: {}",
            String::from_utf8_lossy(&reg.stderr)
        );
        assert!(!reg.stdout.is_empty());
    }

    // Zsh: `pado query` ranks starred proj-alpha before proj-beta
    let zsh_query = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "query", ""])
        .output()
        .unwrap();
    assert!(zsh_query.status.success());
    let zsh_out = String::from_utf8_lossy(&zsh_query.stdout);
    let alpha_pos = zsh_out.find("proj-alpha").expect("proj-alpha missing");
    let beta_pos = zsh_out.find("proj-beta").expect("proj-beta missing");
    assert!(
        alpha_pos < beta_pos,
        "expected frecency order proj-alpha before proj-beta, got:\n{zsh_out}"
    );

    // Bash: `pado star` suggests only unstarred projects (proj-beta)
    let bash_star = pado_cmd(&data, &cfg)
        .env("COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "star", ""])
        .output()
        .unwrap();
    assert!(bash_star.status.success());
    let bash_out = String::from_utf8_lossy(&bash_star.stdout);
    assert!(bash_out.contains("proj-beta"));
    assert!(!bash_out.contains("proj-alpha"));

    // Fish: `pado star --unstar` suggests only starred projects (proj-alpha)
    let fish_unstar = pado_cmd(&data, &cfg)
        .env("COMPLETE", "fish")
        .env("_CLAP_COMPLETE_INDEX", "3")
        .args(["--", "pado", "star", "--unstar", ""])
        .output()
        .unwrap();
    assert!(fish_unstar.status.success());
    let fish_out = String::from_utf8_lossy(&fish_unstar.stdout);
    assert!(fish_out.contains("proj-alpha"));
    assert!(!fish_out.contains("proj-beta"));

    // Zsh: `pado exec` suggests custom commands from .pado.toml
    let zsh_exec = pado_cmd(&data, &cfg)
        .current_dir(&p_alpha)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "exec", ""])
        .output()
        .unwrap();
    assert!(zsh_exec.status.success());
    let exec_out = String::from_utf8_lossy(&zsh_exec.stdout);
    assert!(exec_out.contains("deploy"));
    assert!(exec_out.contains("lint"));

    // Completion must never mutate projects.json
    let db_after = fs::read_to_string(&db_path).unwrap();
    assert_eq!(db_before, db_after);
}

#[cfg(unix)]
fn write_fake_exe(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
}

#[cfg(unix)]
#[test]
fn test_cli_exit_semantics_cancellation_missing_exe_signals_and_stderr() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");
    let bin_dir = tmp.path().join("bin");
    let empty_bin = tmp.path().join("empty-bin");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&empty_bin).unwrap();

    let proj = tmp.path().join("exit-parity-proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"ep\"\n").unwrap();
    fs::write(
        proj.join(".pado.toml"),
        "[commands]\n\
         sigterm = \"kill -TERM $$\"\n\
         fail19 = \"echo boom >&2; exit 19\"\n",
    )
    .unwrap();

    assert!(
        pado_cmd(&data, &cfg)
            .args(["add", "--quiet"])
            .arg(&proj)
            .status()
            .unwrap()
            .success()
    );

    // 1. Cancellation via fzf exiting 130 (SIGINT/ESC)
    write_fake_exe(&bin_dir, "fzf", "exit 130");

    let q_cancel = pado_cmd(&data, &cfg)
        .env("PATH", &bin_dir)
        .args(["query", "--interactive", "ep"])
        .output()
        .unwrap();
    assert_eq!(q_cancel.status.code(), Some(130));
    assert!(!String::from_utf8_lossy(&q_cancel.stderr).contains("pado:"));

    let sw_cancel = pado_cmd(&data, &cfg)
        .env("PATH", &bin_dir)
        .arg("switch")
        .output()
        .unwrap();
    assert_eq!(sw_cancel.status.code(), Some(130));
    assert!(!String::from_utf8_lossy(&sw_cancel.stderr).contains("pado:"));

    let rm_cancel = pado_cmd(&data, &cfg)
        .env("PATH", &bin_dir)
        .arg("remove")
        .output()
        .unwrap();
    assert_eq!(rm_cancel.status.code(), Some(0));
    let listed = pado_cmd(&data, &cfg)
        .args(["list", "--path"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&listed.stdout).contains("exit-parity-proj"));

    // 2. Missing executables surface contextual error with "pado:" banner
    let missing_fzf = pado_cmd(&data, &cfg)
        .env("PATH", &empty_bin)
        .args(["query", "--interactive", "ep"])
        .output()
        .unwrap();
    assert_eq!(missing_fzf.status.code(), Some(1));
    let fzf_err = String::from_utf8_lossy(&missing_fzf.stderr);
    assert!(fzf_err.contains("pado:"), "stderr: {fzf_err}");
    assert!(fzf_err.contains("fzf"), "stderr: {fzf_err}");

    let missing_tree = pado_cmd(&data, &cfg)
        .current_dir(&proj)
        .env("PATH", &empty_bin)
        .arg("tree")
        .output()
        .unwrap();
    assert_eq!(missing_tree.status.code(), Some(1));
    let tree_err = String::from_utf8_lossy(&missing_tree.stderr);
    assert!(tree_err.contains("pado:"), "stderr: {tree_err}");
    assert!(tree_err.contains("tree"), "stderr: {tree_err}");

    // 3. Child-process failure preserves exact exit code and child stderr without "pado:" banner
    let child_fail = pado_cmd(&data, &cfg)
        .current_dir(&proj)
        .args(["exec", "fail19"])
        .output()
        .unwrap();
    assert_eq!(child_fail.status.code(), Some(19));
    let fail_err = String::from_utf8_lossy(&child_fail.stderr);
    assert!(fail_err.contains("boom"), "stderr: {fail_err}");
    assert!(!fail_err.contains("pado:"), "stderr: {fail_err}");

    write_fake_exe(&bin_dir, "rg", "echo rg-fail >&2; exit 2");
    let rg_fail = pado_cmd(&data, &cfg)
        .current_dir(&proj)
        .env("PATH", &bin_dir)
        .args(["search", "needle"])
        .output()
        .unwrap();
    assert_eq!(rg_fail.status.code(), Some(2));
    let rg_err = String::from_utf8_lossy(&rg_fail.stderr);
    assert!(rg_err.contains("rg-fail"), "stderr: {rg_err}");
    assert!(!rg_err.contains("pado:"), "stderr: {rg_err}");

    write_fake_exe(&bin_dir, "fake-editor", "exit 7");
    let editor_fail = pado_cmd(&data, &cfg)
        .env("EDITOR", bin_dir.join("fake-editor"))
        .args(["config", "--edit"])
        .output()
        .unwrap();
    assert_eq!(editor_fail.status.code(), Some(7));
    assert!(!String::from_utf8_lossy(&editor_fail.stderr).contains("pado:"));

    // 4. Signal termination maps to exit code 1 without "pado:" banner
    let sigterm = pado_cmd(&data, &cfg)
        .current_dir(&proj)
        .args(["exec", "sigterm"])
        .output()
        .unwrap();
    assert!(!sigterm.status.success());
    assert_ne!(sigterm.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&sigterm.stderr).contains("pado:"));

    // 5. Stderr parity for SilentExit vs anyhow errors
    let rm_missing = pado_cmd(&data, &cfg)
        .args(["remove", "/definitely/missing/pado/project"])
        .output()
        .unwrap();
    assert_eq!(rm_missing.status.code(), Some(1));
    let rm_err = String::from_utf8_lossy(&rm_missing.stderr);
    assert!(rm_err.contains("Project not found"), "stderr: {rm_err}");
    assert!(!rm_err.contains("pado:"), "stderr: {rm_err}");

    let unstar_missing = pado_cmd(&data, &cfg)
        .args(["star", "--unstar", "/definitely/missing/pado/project"])
        .output()
        .unwrap();
    assert_eq!(unstar_missing.status.code(), Some(1));
    let unstar_err = String::from_utf8_lossy(&unstar_missing.stderr);
    assert!(
        unstar_err.contains("Project not found in list"),
        "stderr: {unstar_err}"
    );
    assert!(!unstar_err.contains("pado:"), "stderr: {unstar_err}");

    let query_missing = pado_cmd(&data, &cfg)
        .args(["query", "does-not-exist-xyz"])
        .output()
        .unwrap();
    assert_eq!(query_missing.status.code(), Some(1));
    let q_err = String::from_utf8_lossy(&query_missing.stderr);
    assert!(q_err.contains("pado:"), "stderr: {q_err}");
    assert!(
        q_err.contains("no matching project found"),
        "stderr: {q_err}"
    );
}

#[test]
fn test_cli_dynamic_completion_edge_cases_and_no_side_effects() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("cfg");

    // 1. Missing data directory must NOT be created during completion
    let missing_data = tmp.path().join("does-not-exist-data");
    let missing_out = pado_cmd(&missing_data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "query", ""])
        .output()
        .unwrap();
    assert!(missing_out.status.success());
    assert!(
        !missing_data.exists(),
        "completion must not create missing data directory"
    );

    // 2. Empty projects.json returns cleanly without mutating file
    let empty_data = tmp.path().join("empty-data");
    fs::create_dir_all(&empty_data).unwrap();
    let empty_db = empty_data.join("projects.json");
    fs::write(&empty_db, "").unwrap();
    let empty_out = pado_cmd(&empty_data, &cfg)
        .env("COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "query", ""])
        .output()
        .unwrap();
    assert!(empty_out.status.success());
    assert_eq!(fs::read_to_string(&empty_db).unwrap(), "");

    // 3. Corrupted projects.json returns cleanly without mutating file
    let corrupt_data = tmp.path().join("corrupt-data");
    fs::create_dir_all(&corrupt_data).unwrap();
    let corrupt_db = corrupt_data.join("projects.json");
    let corrupt_content = "{not valid json!!!";
    fs::write(&corrupt_db, corrupt_content).unwrap();
    let corrupt_out = pado_cmd(&corrupt_data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "query", ""])
        .output()
        .unwrap();
    assert!(corrupt_out.status.success());
    assert_eq!(fs::read_to_string(&corrupt_db).unwrap(), corrupt_content);

    // 4. Spaces, Unicode, duplicate project names, and --unstar positions
    let data = tmp.path().join("edge-data");
    let spaced = tmp.path().join("my 파도 proj");
    let dup_a = tmp.path().join("org-a").join("api");
    let dup_b = tmp.path().join("org-b").join("api");
    fs::create_dir_all(&spaced).unwrap();
    fs::create_dir_all(&dup_a).unwrap();
    fs::create_dir_all(&dup_b).unwrap();
    fs::write(spaced.join("Cargo.toml"), "").unwrap();
    fs::write(dup_a.join("Cargo.toml"), "").unwrap();
    fs::write(dup_b.join("go.mod"), "module api\n").unwrap();

    for p in [&spaced, &dup_a, &dup_b] {
        assert!(
            pado_cmd(&data, &cfg)
                .args(["add", "--quiet"])
                .arg(p)
                .status()
                .unwrap()
                .success()
        );
    }
    assert!(
        pado_cmd(&data, &cfg)
            .arg("star")
            .arg(&spaced)
            .status()
            .unwrap()
            .success()
    );

    let db_path = data.join("projects.json");
    let db_before = fs::read_to_string(&db_path).unwrap();

    // Spaces and Unicode
    let uni_out = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "query", "파도"])
        .output()
        .unwrap();
    assert!(uni_out.status.success());
    assert!(String::from_utf8_lossy(&uni_out.stdout).contains("my 파도 proj"));

    // Duplicate project names must disambiguate with full paths
    let dup_out = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "query", "api"])
        .output()
        .unwrap();
    assert!(dup_out.status.success());
    let dup_str = String::from_utf8_lossy(&dup_out.stdout);
    assert!(dup_str.contains(&dup_a.canonicalize().unwrap().to_string_lossy().to_string()));
    assert!(dup_str.contains(&dup_b.canonicalize().unwrap().to_string_lossy().to_string()));

    // --unstar before positional
    let unstar_before = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "3")
        .args(["--", "pado", "star", "--unstar", ""])
        .output()
        .unwrap();
    assert!(unstar_before.status.success());
    let ub_str = String::from_utf8_lossy(&unstar_before.stdout);
    assert!(ub_str.contains("my 파도 proj"));
    assert!(!ub_str.contains("org-a"));

    // --unstar after positional
    let unstar_after = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .args(["--", "pado", "star", "", "--unstar"])
        .output()
        .unwrap();
    assert!(unstar_after.status.success());
    let ua_str = String::from_utf8_lossy(&unstar_after.stdout);
    assert!(ua_str.contains("my 파도 proj"));
    assert!(!ua_str.contains("org-a"));

    // --unstar after end-of-options `--` must NOT enable unstar mode
    let unstar_after_sep = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "3")
        .args(["--", "pado", "star", "--", "--unstar", ""])
        .output()
        .unwrap();
    assert!(unstar_after_sep.status.success());
    let sep_str = String::from_utf8_lossy(&unstar_after_sep.stdout);
    assert!(!sep_str.contains("my 파도 proj"));

    // Non-UTF-8 current token must not panic on Unix
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let non_utf8 = OsStr::from_bytes(b"\xff\xfe");
        let n_out = pado_cmd(&data, &cfg)
            .env("COMPLETE", "zsh")
            .env("_CLAP_COMPLETE_INDEX", "2")
            .args(["--", "pado", "query"])
            .arg(non_utf8)
            .output()
            .unwrap();
        assert!(n_out.status.success());
    }

    // Static completion commands remain compatible alongside dynamic completions
    for (shell, expected) in [
        ("bash", "_pado()"),
        ("zsh", "#compdef pado"),
        ("fish", "__fish_pado"),
    ] {
        let st = pado_cmd(&data, &cfg)
            .args(["completions", shell])
            .output()
            .unwrap();
        assert!(st.status.success(), "static completions {shell} failed");
        assert!(
            String::from_utf8_lossy(&st.stdout).contains(expected),
            "static {shell} completion missing {expected}"
        );
    }

    // DB unchanged after all completion calls
    assert_eq!(fs::read_to_string(&db_path).unwrap(), db_before);
}

#[test]
fn test_cli_dynamic_completion_live_shell_integration() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let proj = tmp.path().join("shell-proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("Cargo.toml"), "").unwrap();
    assert!(
        pado_cmd(&data, &cfg)
            .args(["add", "--quiet"])
            .arg(&proj)
            .status()
            .unwrap()
            .success()
    );

    let bin = pado_bin();

    // Live Bash integration: source registration script and invoke _clap_complete_pado
    let bash_script = format!(
        r#"
set -e
eval "$(COMPLETE=bash "{bin}")"
type _clap_complete_pado >/dev/null
COMP_WORDS=(pado query "")
COMP_CWORD=2
COMP_LINE="pado query "
COMP_POINT=${{#COMP_LINE}}
COMP_TYPE=9
_clap_complete_pado pado "" query
printf '%s\n' "${{COMPREPLY[@]}}"
"#
    );
    let bash_out = Command::new("bash")
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .args(["-c", &bash_script])
        .output()
        .unwrap();
    assert!(
        bash_out.status.success(),
        "live bash integration failed: {}",
        String::from_utf8_lossy(&bash_out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&bash_out.stdout).contains("shell-proj"),
        "expected shell-proj in live bash COMPREPLY, got: {}",
        String::from_utf8_lossy(&bash_out.stdout)
    );

    // Zsh registration script contract (and live execution if zsh is installed)
    let zsh_reg = pado_cmd(&data, &cfg)
        .env("COMPLETE", "zsh")
        .output()
        .unwrap();
    assert!(zsh_reg.status.success());
    let zsh_reg_str = String::from_utf8_lossy(&zsh_reg.stdout);
    assert!(zsh_reg_str.contains("_clap_dynamic_completer_pado"));

    let zsh_script = format!(
        r#"
set -e
autoload -Uz compinit
compinit -u -d "{tmp}/zcompdump"
eval "$(COMPLETE=zsh "{bin}")"
[[ "${{_comps[pado]}}" == "_clap_dynamic_completer_pado" ]]
"#,
        tmp = tmp.path().display(),
        bin = bin
    );
    match Command::new("zsh")
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .args(["-c", &zsh_script])
        .output()
    {
        Ok(zsh_out) => {
            assert!(
                zsh_out.status.success(),
                "live zsh integration failed: {}",
                String::from_utf8_lossy(&zsh_out.stderr)
            );

            let mut zsh_check = Command::new("zsh")
                .arg("-n")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            zsh_check
                .stdin
                .as_mut()
                .unwrap()
                .write_all(&zsh_reg.stdout)
                .unwrap();
            let zsh_check_out = zsh_check.wait_with_output().unwrap();
            assert!(
                zsh_check_out.status.success(),
                "zsh -n failed on COMPLETE=zsh script: {}",
                String::from_utf8_lossy(&zsh_check_out.stderr)
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => panic!("failed to execute zsh: {err}"),
    }

    // Fish registration script contract (and live execution if fish is installed)
    let fish_reg = pado_cmd(&data, &cfg)
        .env("COMPLETE", "fish")
        .output()
        .unwrap();
    assert!(fish_reg.status.success());
    let fish_reg_str = String::from_utf8_lossy(&fish_reg.stdout);
    assert!(fish_reg_str.contains("complete "));
    assert!(fish_reg_str.contains("COMPLETE=fish"));
    if let Ok(fish_out) = Command::new("fish")
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .args([
            "-c",
            &format!("COMPLETE=fish \"{bin}\" | source; complete -C 'pado query '"),
        ])
        .output()
    {
        assert!(
            fish_out.status.success(),
            "live fish integration failed: {}",
            String::from_utf8_lossy(&fish_out.stderr)
        );
        assert!(String::from_utf8_lossy(&fish_out.stdout).contains("shell-proj"));
    }
}

#[test]
fn test_cli_list_verbose_and_recent_redirected_preserve_long_paths() {
    let tmp = TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("cfg");

    let long_proj = tmp
        .path()
        .join("very-long-directory-segment-one")
        .join("very-long-directory-segment-two")
        .join("very-long-directory-segment-three")
        .join("target-service");
    fs::create_dir_all(&long_proj).unwrap();
    fs::write(long_proj.join("Cargo.toml"), "").unwrap();

    assert!(
        pado_cmd(&data, &cfg)
            .args(["add", "--quiet"])
            .arg(&long_proj)
            .status()
            .unwrap()
            .success()
    );
    let canon = long_proj
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert!(canon.len() > 100);

    for args in [vec!["list", "--verbose"], vec!["recent"]] {
        let out = pado_cmd(&data, &cfg).args(&args).output().unwrap();
        assert!(out.status.success(), "{args:?} failed");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains(&canon),
            "redirected {args:?} wrapped or truncated long path:\n{stdout}"
        );
    }
}
