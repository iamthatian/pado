use std::fs;
use std::process::Command;
use tempfile::TempDir;

fn padofetch_bin() -> &'static str {
    env!("CARGO_BIN_EXE_padofetch")
}

#[test]
fn test_padofetch_info_from_root_and_subdir() {
    let tmp = TempDir::new().unwrap();
    let proj = tmp.path().join("wave-rs");
    let subdir = proj.join("src").join("nested");
    fs::create_dir_all(&subdir).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"wave-rs\"\n").unwrap();
    fs::write(proj.join("README.md"), "# wave-rs\n").unwrap();
    fs::write(proj.join("LICENSE"), "MIT\n").unwrap();
    fs::write(proj.join(".gitignore"), "target/\n").unwrap();
    fs::write(subdir.join("main.rs"), "fn main() { println!(\"hi\"); }\n").unwrap();

    let out_root = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(out_root.status.success());
    let text = String::from_utf8_lossy(&out_root.stdout);
    assert!(text.contains("wave-rs"));
    assert!(text.contains("RRRRRRRR"));
    assert!(!text.contains("{0}"));
    assert!(!text.contains("{1}"));
    assert!(text.contains("Build: cargo"));
    assert!(text.contains("Rust"));

    let out_sub = Command::new(padofetch_bin())
        .current_dir(&subdir)
        .args(["--no-color", "--no-ascii"])
        .output()
        .unwrap();
    assert!(out_sub.status.success());
    let sub_text = String::from_utf8_lossy(&out_sub.stdout);
    assert!(sub_text.contains("wave-rs"));
    assert!(!sub_text.contains("RRRRRRRR"));
}

#[test]
fn test_padofetch_autodetects_dominant_language_logo() {
    // .git-only repo with Python code -> autodetects Python ASCII logo
    let tmp_py = TempDir::new().unwrap();
    let py_proj = tmp_py.path().join("py-git");
    fs::create_dir_all(py_proj.join(".git")).unwrap();
    fs::write(
        py_proj.join("app.py"),
        "def greet(name):\n    print(f'hello {name}')\n\ngreet('world')\n",
    )
    .unwrap();
    let py_out = Command::new(padofetch_bin())
        .current_dir(&py_proj)
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(py_out.status.success());
    let py_text = String::from_utf8_lossy(&py_out.stdout);
    assert!(py_text.contains("========================== ======="));
    assert!(!py_text.contains("{0}"));

    // package.json repo with TypeScript code -> autodetects TypeScript ASCII logo
    let tmp_ts = TempDir::new().unwrap();
    let ts_proj = tmp_ts.path().join("ts-node");
    fs::create_dir_all(ts_proj.join("src")).unwrap();
    fs::write(ts_proj.join("package.json"), "{\"name\":\"ts-node\"}").unwrap();
    fs::write(
        ts_proj.join("src/index.ts"),
        "export const add = (a: number, b: number): number => a + b;\n",
    )
    .unwrap();
    let ts_out = Command::new(padofetch_bin())
        .current_dir(&ts_proj)
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(ts_out.status.success());
    let ts_text = String::from_utf8_lossy(&ts_out.stdout);
    assert!(ts_text.contains("TSTSTSTSTSTSTSTSTSTSTSTSTSTSTSTSTSTSTS"));
    assert!(!ts_text.contains("{0}"));

    // Makefile repo with C++ code -> autodetects C++ ASCII logo
    let tmp_cpp = TempDir::new().unwrap();
    let cpp_proj = tmp_cpp.path().join("cpp-make");
    fs::create_dir_all(&cpp_proj).unwrap();
    fs::write(cpp_proj.join("Makefile"), "all:\n\tg++ main.cpp\n").unwrap();
    fs::write(
        cpp_proj.join("main.cpp"),
        "#include <iostream>\nint main() { std::cout << \"hi\"; }\n",
    )
    .unwrap();
    let cpp_out = Command::new(padofetch_bin())
        .current_dir(&cpp_proj)
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(cpp_out.status.success());
    let cpp_text = String::from_utf8_lossy(&cpp_out.stdout);
    assert!(cpp_text.contains("+++++++++++++************+++++++++++++"));
    assert!(!cpp_text.contains("{0}"));
}

#[test]
fn test_padofetch_ascii_override_and_json() {
    let tmp = TempDir::new().unwrap();
    let proj = tmp.path().join("node-app");
    fs::create_dir_all(proj.join("src")).unwrap();
    fs::write(proj.join("package.json"), "{\"name\": \"node-app\"}").unwrap();
    fs::write(proj.join("src/index.js"), "console.log('hello');\n").unwrap();

    let override_out = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--no-color", "--ascii", "pado"])
        .output()
        .unwrap();
    assert!(override_out.status.success());
    assert!(String::from_utf8_lossy(&override_out.stdout).contains("P A D O"));

    let json_out = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--json"])
        .output()
        .unwrap();
    assert!(json_out.status.success());

    let parsed: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(parsed["name"], "node-app");
    assert_eq!(parsed["build_system"], "npm");
    assert!(
        parsed["types"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "node")
    );
    assert!(parsed["file_count"].as_u64().unwrap() >= 2);
}

#[test]
fn test_padofetch_health_and_deps() {
    let tmp = TempDir::new().unwrap();
    let proj = tmp.path().join("py-app");
    fs::create_dir_all(&proj).unwrap();
    fs::write(
        proj.join("requirements.txt"),
        "requests==2.32.0\nrich==13.0.0\n",
    )
    .unwrap();
    fs::write(proj.join("README.md"), "# py-app\n").unwrap();

    let health = Command::new(padofetch_bin())
        .current_dir(&proj)
        .arg("health")
        .output()
        .unwrap();
    assert!(health.status.success());
    let health_out = String::from_utf8_lossy(&health.stdout);
    assert!(health_out.contains("Project Health Check"));
    assert!(health_out.contains("README present"));

    let deps = Command::new(padofetch_bin())
        .current_dir(&proj)
        .arg("deps")
        .output()
        .unwrap();
    assert!(deps.status.success());
    let deps_out = String::from_utf8_lossy(&deps.stdout);
    assert!(deps_out.contains("requests==2.32.0"));
}

#[test]
fn test_padofetch_workspace_polyglot_vendor_filter_and_override() {
    // 1. Cargo workspace reporting + -w from nested member
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path().join("my-ws");
    let pkg_a = ws.join("pkg-a");
    let pkg_b = ws.join("pkg-b");
    fs::create_dir_all(pkg_a.join("src")).unwrap();
    fs::create_dir_all(pkg_b.join("src")).unwrap();
    fs::write(
        ws.join("Cargo.toml"),
        "[workspace]\nmembers = [\"pkg-a\", \"pkg-b\"]\n",
    )
    .unwrap();
    fs::write(pkg_a.join("Cargo.toml"), "[package]\nname = \"pkg-a\"\n").unwrap();
    fs::write(pkg_b.join("Cargo.toml"), "[package]\nname = \"pkg-b\"\n").unwrap();
    fs::write(pkg_a.join("src/lib.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
    fs::write(pkg_b.join("src/lib.rs"), "pub fn b() -> i32 { 2 }\n").unwrap();

    let ws_out = Command::new(padofetch_bin())
        .current_dir(pkg_a.join("src"))
        .args(["info", "-w", "--no-color"])
        .output()
        .unwrap();
    assert!(ws_out.status.success());
    let ws_text = String::from_utf8_lossy(&ws_out.stdout);
    assert!(ws_text.contains("Workspace: cargo (2 subprojects:"));

    let member_out = Command::new(padofetch_bin())
        .current_dir(pkg_a.join("src"))
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(member_out.status.success());
    assert!(
        String::from_utf8_lossy(&member_out.stdout).contains("Workspace: member of my-ws (cargo)")
    );

    // 2. Polyglot detection + vendor exclusion (vendor/huge.js ignored)
    let poly = tmp.path().join("poly");
    fs::create_dir_all(poly.join("vendor")).unwrap();
    fs::write(poly.join("Cargo.toml"), "[package]\nname = \"poly\"\n").unwrap();
    fs::write(
        poly.join("main.rs"),
        "fn main() {\n    println!(\"1\");\n    println!(\"2\");\n    println!(\"3\");\n}\n",
    )
    .unwrap();
    fs::write(
        poly.join("helper.py"),
        "def f():\n    x = 1\n    y = 2\n    return x + y\n",
    )
    .unwrap();
    let big_js = "console.log('vendored');\n".repeat(100);
    fs::write(poly.join("vendor/huge.js"), big_js).unwrap();

    let poly_json = Command::new(padofetch_bin())
        .current_dir(&poly)
        .args(["info", "--json"])
        .output()
        .unwrap();
    assert!(poly_json.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&poly_json.stdout).unwrap();
    let polyglot = parsed["polyglot"].as_array().unwrap();
    assert!(polyglot.len() >= 2);
    assert!(
        parsed["languages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["name"] != "JavaScript")
    );

    // 3. .pado.toml explicit language override
    fs::write(poly.join(".pado.toml"), "language = \"python\"\n").unwrap();
    let override_out = Command::new(padofetch_bin())
        .current_dir(&poly)
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(override_out.status.success());
    let override_text = String::from_utf8_lossy(&override_out.stdout);
    assert!(override_text.contains("========================== ======="));
}

#[test]
fn test_padofetch_vcs_cheap_default_and_opt_in_flags() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("vcs-demo");
    fs::create_dir_all(&repo).unwrap();

    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "tester@example.com")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "tester@example.com")
            .output()
            .unwrap();
        assert!(out.status.success());
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Tester"]);
    run_git(&["config", "user.email", "tester@example.com"]);
    run_git(&[
        "remote",
        "add",
        "origin",
        "https://example.com/demo/vcs-demo.git",
    ]);
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"vcs-demo\"\n").unwrap();
    fs::write(repo.join("main.rs"), "fn main() {}\n").unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);

    // Default info: cheap metadata only (no status, no history)
    let default_json = Command::new(padofetch_bin())
        .current_dir(&repo)
        .args(["info", "--json"])
        .output()
        .unwrap();
    assert!(default_json.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&default_json.stdout).unwrap();
    assert_eq!(parsed["vcs"]["vcs"], "git");
    assert_eq!(parsed["vcs"]["revision"]["branch"], "main");
    assert_eq!(
        parsed["vcs"]["remote_url"],
        "https://example.com/demo/vcs-demo.git"
    );
    assert!(parsed["vcs"]["head_timestamp"].is_i64());
    assert!(parsed["vcs"].get("status").is_none());
    assert!(parsed["vcs"].get("history").is_none());

    // Opt-in --dirty + --untracked + --history (--full)
    fs::write(repo.join("untracked.txt"), "hello\n").unwrap();
    let full_json = Command::new(padofetch_bin())
        .current_dir(&repo)
        .args(["info", "--json", "--full"])
        .output()
        .unwrap();
    assert!(full_json.status.success());
    let full: serde_json::Value = serde_json::from_slice(&full_json.stdout).unwrap();
    assert_eq!(full["vcs"]["status"]["tracked_dirty"], false);
    assert_eq!(full["vcs"]["status"]["has_untracked"], true);
    assert_eq!(full["vcs"]["history"]["total_commits"], 1);
    assert_eq!(full["vcs"]["history"]["contributors"][0]["name"], "Tester");

    // Health check recognizes Jujutsu repos
    let jj_proj = tmp.path().join("jj-app");
    fs::create_dir_all(jj_proj.join(".jj")).unwrap();
    fs::write(jj_proj.join("Cargo.toml"), "[package]\nname = \"jj-app\"\n").unwrap();
    let health = Command::new(padofetch_bin())
        .current_dir(&jj_proj)
        .arg("health")
        .output()
        .unwrap();
    assert!(health.status.success());
    let health_out = String::from_utf8_lossy(&health.stdout);
    assert!(health_out.contains("Jujutsu repository"));
}

#[cfg(unix)]
#[test]
fn test_padofetch_outdated_exit_semantics() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let proj = tmp.path().join("rust-proj");
    let bin_dir = tmp.path().join("bin");
    let empty_bin = tmp.path().join("empty-bin");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&empty_bin).unwrap();
    fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();

    // Missing cargo executable prints contextual Error banner
    let missing = Command::new(padofetch_bin())
        .current_dir(&proj)
        .env("PATH", &empty_bin)
        .arg("outdated")
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    let missing_err = String::from_utf8_lossy(&missing.stderr);
    assert!(missing_err.contains("Error:"), "stderr: {missing_err}");
    assert!(missing_err.contains("cargo"), "stderr: {missing_err}");

    // Child-process failure preserves exit code and suppresses extra Error banner
    let fake_cargo = bin_dir.join("cargo");
    fs::write(&fake_cargo, "#!/bin/sh\necho outdated-boom >&2\nexit 17\n").unwrap();
    let mut perms = fs::metadata(&fake_cargo).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_cargo, perms.clone()).unwrap();

    let failed = Command::new(padofetch_bin())
        .current_dir(&proj)
        .env("PATH", &bin_dir)
        .arg("outdated")
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(17));
    let fail_err = String::from_utf8_lossy(&failed.stderr);
    assert!(fail_err.contains("outdated-boom"), "stderr: {fail_err}");
    assert!(!fail_err.contains("Error:"), "stderr: {fail_err}");

    // Signal termination exits non-zero (1) without extra Error banner
    fs::write(&fake_cargo, "#!/bin/sh\nkill -TERM $$\n").unwrap();
    fs::set_permissions(&fake_cargo, perms).unwrap();

    let sig = Command::new(padofetch_bin())
        .current_dir(&proj)
        .env("PATH", &bin_dir)
        .arg("outdated")
        .output()
        .unwrap();
    assert!(!sig.status.success());
    assert_ne!(sig.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&sig.stderr).contains("Error:"));
}

#[test]
fn test_padofetch_json_language_schema_compatibility_and_filtering() {
    let tmp = TempDir::new().unwrap();
    let proj = tmp.path().join("schema-proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(
        proj.join("Cargo.toml"),
        "[package]\nname = \"schema-proj\"\n",
    )
    .unwrap();
    fs::write(
        proj.join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )
    .unwrap();
    // Large non-code JSON and Markdown files must not hijack dominant logo or polyglot
    let huge_json = format!("{{\n{}}}", "\"k\": 1,\n".repeat(120));
    fs::write(proj.join("data.json"), huge_json).unwrap();
    fs::write(proj.join("README.md"), "# docs\n".repeat(80)).unwrap();

    // 1. JSON compatibility fixture: internal `kind: tokei::LanguageType` must NOT serialize
    let json_out = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--json"])
        .output()
        .unwrap();
    assert!(json_out.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let langs = parsed["languages"].as_array().unwrap();
    assert!(!langs.is_empty());
    let expected_keys = vec!["blanks", "code", "comments", "lines", "name"];
    for entry in langs {
        let obj = entry.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys, expected_keys,
            "unexpected LanguageStats JSON keys: {obj:?}"
        );
    }

    // 2. Non-code filtering: polyglot excludes JSON/Markdown so single-language Rust repo stays non-polyglot
    let polyglot = parsed["polyglot"].as_array().unwrap();
    assert!(
        polyglot.is_empty(),
        "expected non-code files to be excluded from polyglot, got: {polyglot:?}"
    );

    // 3. Dominant non-code filtering: ASCII logo still picks Rust over huge JSON/Markdown
    let text_out = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--no-color"])
        .output()
        .unwrap();
    assert!(text_out.status.success());
    let text = String::from_utf8_lossy(&text_out.stdout);
    assert!(
        text.contains("RRRRRRRR"),
        "expected Rust logo despite huge JSON/Markdown, got:\n{text}"
    );

    // 4. Explicit --ascii overrides (alias + unknown fallback)
    let py_override = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--no-color", "--ascii", "py"])
        .output()
        .unwrap();
    assert!(py_override.status.success());
    assert!(
        String::from_utf8_lossy(&py_override.stdout).contains("========================== =======")
    );

    let unknown_override = Command::new(padofetch_bin())
        .current_dir(&proj)
        .args(["info", "--no-color", "--ascii", "nonexistent-lang-xyz"])
        .output()
        .unwrap();
    assert!(unknown_override.status.success());
    assert!(String::from_utf8_lossy(&unknown_override.stdout).contains("P A D O"));
}
