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
fn test_exec_all_tags_dry_run_argv_safety_dedup_and_exit_code() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("config");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&cfg).unwrap();

    let alpha = tmp.path().join("alpha");
    let alpha_sub = alpha.join("nested-pkg");
    let beta = tmp.path().join("beta");
    fs::create_dir_all(&alpha_sub).unwrap();
    fs::create_dir_all(&beta).unwrap();

    fs::write(alpha.join("Cargo.toml"), "[package]\nname = \"alpha\"\n").unwrap();
    fs::write(
        alpha_sub.join("Cargo.toml"),
        "[package]\nname = \"nested-pkg\"\n",
    )
    .unwrap();
    fs::write(beta.join("package.json"), "{}").unwrap();
    fs::write(alpha.join("ok.txt"), "ok").unwrap();

    assert!(
        run_pado(&["add", alpha.to_str().unwrap()], tmp.path(), &data, &cfg)
            .status
            .success()
    );
    assert!(
        run_pado(
            &["add", alpha_sub.to_str().unwrap()],
            tmp.path(),
            &data,
            &cfg
        )
        .status
        .success()
    );
    assert!(
        run_pado(&["add", beta.to_str().unwrap()], tmp.path(), &data, &cfg)
            .status
            .success()
    );

    // Tag alpha, alpha_sub, and beta with `graphics`.
    assert!(
        run_pado(
            &["tag", "add", "alpha", "graphics"],
            tmp.path(),
            &data,
            &cfg
        )
        .status
        .success()
    );
    assert!(
        run_pado(
            &["tag", "add", "nested-pkg", "graphics"],
            tmp.path(),
            &data,
            &cfg
        )
        .status
        .success()
    );
    assert!(
        run_pado(&["tag", "add", "beta", "graphics"], tmp.path(), &data, &cfg)
            .status
            .success()
    );

    // 1. `--dry-run` filters by actual tag `graphics` and deduplicates `nested-pkg` inside `alpha`.
    let dry = run_pado(
        &[
            "exec-all",
            "--tag",
            "graphics",
            "--dry-run",
            "--",
            "echo",
            "hello world",
        ],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(dry.status.success(), "{:?}", dry);
    let dry_stdout = String::from_utf8_lossy(&dry.stdout);
    assert!(dry_stdout.contains("[dry-run] Would execute"));
    assert!(
        dry_stdout.contains("in 2 project(s):"),
        "stdout: {dry_stdout}"
    );
    assert!(dry_stdout.contains("alpha"));
    assert!(dry_stdout.contains("beta"));
    assert!(!dry_stdout.contains("nested-pkg"));

    // 2. Direct argv execution preserves shell metacharacters without invoking `sh -c`.
    let safe = run_pado(
        &[
            "exec-all",
            "--type",
            "rust",
            "--",
            "echo",
            "safe;touch pwned",
        ],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(safe.status.success(), "{:?}", safe);
    assert!(!alpha.join("pwned").exists());

    // 3. Returns non-zero exit code when any target command fails.
    let fail = run_pado(
        &[
            "exec-all", "--tag", "graphics", "--", "test", "-f", "ok.txt",
        ],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(
        !fail.status.success(),
        "expected non-zero exit when beta lacks ok.txt"
    );

    // 4. Multi-project `pado files --tag graphics --format json` deduplicates nested roots.
    let files_out = run_pado(
        &["files", "--tag", "graphics", "--format", "json"],
        tmp.path(),
        &data,
        &cfg,
    );
    assert!(files_out.status.success(), "{:?}", files_out);
    let records: Vec<serde_json::Value> = serde_json::from_slice(&files_out.stdout).unwrap();
    let abs_paths: Vec<&str> = records
        .iter()
        .filter_map(|r| r["abs_path"].as_str())
        .collect();
    // Each file appears exactly once (nested-pkg/Cargo.toml is listed under alpha, not duplicated).
    let nested_count = abs_paths
        .iter()
        .filter(|p| p.ends_with("nested-pkg/Cargo.toml"))
        .count();
    assert_eq!(nested_count, 1, "paths: {:?}", abs_paths);

    // 5. `pado remove --yes <path>` removes cleanly and `pado clear` aborts on "n" / succeeds with `--yes`.
    assert!(
        run_pado(
            &["remove", "--yes", beta.to_str().unwrap()],
            tmp.path(),
            &data,
            &cfg
        )
        .status
        .success()
    );

    let mut clear_child = Command::new(pado_bin())
        .args(["clear"])
        .current_dir(tmp.path())
        .env("PADO_DATA_DIR", &data)
        .env("PADO_CONFIG_DIR", &cfg)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        clear_child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"n\n")
            .unwrap();
    }
    let clear_abort = clear_child.wait_with_output().unwrap();
    assert!(clear_abort.status.success());
    assert!(String::from_utf8_lossy(&clear_abort.stdout).contains("Aborted."));

    let clear_yes = run_pado(&["clear", "--yes"], tmp.path(), &data, &cfg);
    assert!(clear_yes.status.success());
}
