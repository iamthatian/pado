use pado::*;
use std::sync::Mutex;
use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn test_global_config_load_default() {
    let config = GlobalConfig::default();
    assert_eq!(config.defaults.sort_order, "frecency");
    assert_eq!(config.defaults.recent_limit, 10);
    assert_eq!(config.defaults.max_age, 10000.0);
}

#[test]
fn test_project_config_load_missing() {
    let temp_dir = TempDir::new().unwrap();
    let result = ProjectConfig::load(temp_dir.path());
    assert!(result.is_ok());
    assert!(result.unwrap().is_none());
}

#[test]
fn test_prompt_format() {
    let config = GlobalConfig::default();
    let output = config.format_prompt("myproject", "rust", "/path/to/myproject");
    assert_eq!(output, "myproject:rust");

    let mut custom_config = GlobalConfig::default();
    custom_config.prompt.format = "[{type}] {name}".to_string();
    let output = custom_config.format_prompt("myproject", "rust", "/path/to/myproject");
    assert_eq!(output, "[rust] myproject");
}

#[test]
fn test_custom_markers() {
    let mut config = GlobalConfig::default();
    config.markers.additional.push(".mymarker".to_string());

    let markers = config.get_all_markers();
    assert!(markers.contains(&".mymarker"));
    assert!(markers.contains(&".git"));
    assert!(markers.contains(&"Cargo.toml"));
}

#[test]
fn test_is_excluded_exact_and_glob() {
    let temp_dir = TempDir::new().unwrap();
    let excluded_dir = temp_dir.path().join("scratch");
    let nested = excluded_dir.join("proj");
    std::fs::create_dir_all(&nested).unwrap();

    let patterns = vec![
        excluded_dir.to_string_lossy().to_string(),
        "**/node_modules/**".to_string(),
    ];

    assert!(is_excluded(&excluded_dir, &patterns));
    assert!(is_excluded(&nested, &patterns));
    assert!(is_excluded(
        std::path::Path::new("/tmp/app/node_modules/pkg"),
        &patterns
    ));
    assert!(!is_excluded(
        std::path::Path::new("/tmp/app/src"),
        &patterns
    ));
}

#[test]
fn test_env_overrides() {
    let _guard = ENV_LOCK.lock().unwrap();
    let temp_dir = TempDir::new().unwrap();
    let cfg_dir = temp_dir.path().join("cfg");

    unsafe {
        std::env::set_var("PADO_CONFIG_DIR", &cfg_dir);
        std::env::set_var("PADO_MAXAGE", "2500");
        std::env::set_var("PADO_EXCLUDE_DIRS", "/tmp/a:/tmp/b");
    }

    let path = get_global_config_path().unwrap();
    assert_eq!(path, cfg_dir.join("config.toml"));

    let mut cfg = GlobalConfig::default();
    cfg.behavior.exclude_dirs.push("/tmp/c".to_string());
    assert_eq!(cfg.effective_max_age(), 2500.0);
    let excludes = cfg.effective_exclude_dirs();
    assert!(excludes.contains(&"/tmp/c".to_string()));
    assert!(excludes.contains(&"/tmp/a".to_string()));
    assert!(excludes.contains(&"/tmp/b".to_string()));

    unsafe {
        std::env::remove_var("PADO_CONFIG_DIR");
        std::env::remove_var("PADO_MAXAGE");
        std::env::remove_var("PADO_EXCLUDE_DIRS");
    }
}
