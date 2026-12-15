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
