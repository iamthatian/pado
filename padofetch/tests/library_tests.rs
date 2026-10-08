use padofetch::{
    DependencySource, HealthStatus, check_health, get_language_stats, inspect_dependencies,
};
use std::fs;
use tempfile::TempDir;

#[test]
fn test_padofetch_library_stats_health_and_dependencies() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("demo-rust");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo-rust\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1.0\"\nanyhow = \"1.0\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.rs"),
        "fn main() {\n    println!(\"hi\");\n}\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "/target\n").unwrap();
    fs::write(root.join("README.md"), "# Demo\n").unwrap();
    fs::write(root.join("LICENSE"), "MIT\n").unwrap();

    // Language stats
    let stats = get_language_stats(&root).unwrap();
    assert!(stats.total_code > 0);
    assert!(stats.languages.iter().any(|l| l.name == "Rust"));

    // Structured health report
    let health = check_health(&root).unwrap();
    assert_eq!(health.name, "demo-rust");
    assert!(health.is_healthy());
    assert!(
        health
            .checks
            .iter()
            .any(|c| c.status == HealthStatus::Ok && c.message.contains("Git"))
    );

    // Structured dependency report
    let deps = inspect_dependencies(&root).unwrap();
    assert_eq!(deps.sections.len(), 1);
    assert_eq!(deps.sections[0].source, DependencySource::CargoToml);
    assert!(deps.sections[0].entries.iter().any(|e| e.contains("serde")));
    assert!(
        deps.sections[0]
            .entries
            .iter()
            .any(|e| e.contains("anyhow"))
    );
}
