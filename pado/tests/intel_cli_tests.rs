use std::fs;
use std::process::Command;
use tempfile::TempDir;

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

#[test]
fn test_pado_health_deps_toolchains_audit_and_exit_codes() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let config_dir = tmp.path().join("config");
    let cache_dir = tmp.path().join("cache");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    let proj = tmp.path().join("sample-rs");
    fs::create_dir_all(&proj).unwrap();
    fs::write(
        proj.join("Cargo.toml"),
        "[package]\nname = \"sample-rs\"\nversion = \"0.1.0\"\nrust-version = \"1.85\"\n\n[dependencies]\ntokio = \"1.48\"\n",
    )
    .unwrap();
    fs::write(
        proj.join("Cargo.lock"),
        "version = 3\n[[package]]\nname = \"sample-rs\"\nversion = \"0.1.0\"\ndependencies = [\"tokio\"]\n[[package]]\nname = \"tokio\"\nversion = \"1.48.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    // 1. pado health --local --json -> schema_version = 1, complete = true, 0 errors
    let health_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .env("PADO_CACHE_DIR", &cache_dir)
        .args(["health", "--local", "--json"])
        .output()
        .unwrap();
    assert!(
        health_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&health_out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&health_out.stdout).unwrap();
    assert_eq!(parsed["schema_version"], 1);
    assert_eq!(parsed["project"]["name"], "sample-rs");
    assert_eq!(parsed["summary"]["errors"], 0);

    // 2. pado deps --why tokio --json
    let why_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .args(["deps", "--why", "tokio", "--json"])
        .output()
        .unwrap();
    assert!(why_out.status.success());
    let why_json: serde_json::Value = serde_json::from_slice(&why_out.stdout).unwrap();
    assert!(!why_json["paths"].as_array().unwrap().is_empty());

    // 3. pado deps --format cyclonedx
    let cdx_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .args(["deps", "--format", "cyclonedx"])
        .output()
        .unwrap();
    assert!(cdx_out.status.success());
    let cdx_json: serde_json::Value = serde_json::from_slice(&cdx_out.stdout).unwrap();
    assert_eq!(cdx_json["bomFormat"], "CycloneDX");

    // 4. pado toolchains --json (static, no probe!)
    let tc_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .args(["toolchains", "--json"])
        .output()
        .unwrap();
    assert!(tc_out.status.success());
    let tc_json: serde_json::Value = serde_json::from_slice(&tc_out.stdout).unwrap();
    assert_eq!(tc_json["toolchains"][0]["tool"], "rust");
    assert_eq!(tc_json["toolchains"][0]["required"], ">=1.85");
    assert_eq!(tc_json["toolchains"][0]["status"], "unprobed");

    // 5. pado audit --offline --require-complete -> exit code 3 (uncached in offline mode!)
    let audit_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .env("PADO_CACHE_DIR", &cache_dir)
        .args(["audit", "--offline", "--require-complete", "--json"])
        .output()
        .unwrap();
    assert_eq!(audit_out.status.code(), Some(3));

    // 6. Conflicting network flags -> exit code 2
    let bad_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .args(["health", "--online", "--offline"])
        .output()
        .unwrap();
    assert_eq!(bad_out.status.code(), Some(2));

    // 7. Register project and run portfolio `pado health --all --local --json`
    let add_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .args(["add", "--quiet"])
        .output()
        .unwrap();
    assert!(add_out.status.success());

    let port_out = Command::new(pado_bin())
        .current_dir(&proj)
        .env("PADO_DATA_DIR", &data_dir)
        .env("PADO_CONFIG_DIR", &config_dir)
        .env("PADO_CACHE_DIR", &cache_dir)
        .args(["health", "--all", "--local", "--json"])
        .output()
        .unwrap();
    assert!(port_out.status.success());
    let port_json: serde_json::Value = serde_json::from_slice(&port_out.stdout).unwrap();
    assert_eq!(port_json["summary"]["total_projects"], 1);
}
