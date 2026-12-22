#![cfg(feature = "inspection")]

use libpado::inspection::{
    ComponentKind, DependencyInventory, InventoryCompleteness, builtin_extractors,
    context::ProjectContext, evidence::EvidenceStore, extract_project_inventory,
};
use std::fs;
use tempfile::TempDir;

#[test]
fn container_extractor_parses_dockerfile_compose_and_devcontainer() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Dockerfile"),
        r#"
ARG BASE_IMG=alpine
FROM --platform=linux/amd64 rust:1.83 AS builder
FROM builder AS intermediate
FROM ${BASE_IMG}:3.20
FROM redis:latest
FROM ghcr.io/example/app@sha256:0123456789abcdef
FROM scratch
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("compose.yaml"),
        "services:\n  db:\n    image: postgres:16\n",
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join(".devcontainer")).unwrap();
    fs::write(
        tmp.path().join(".devcontainer/devcontainer.json"),
        "{\n  // comment\n  \"image\": \"mcr.microsoft.com/devcontainers/base:ubuntu\"\n}\n",
    )
    .unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    let images = inv.components_of_kind(&ComponentKind::ContainerImage);
    let names: Vec<&str> = images.iter().map(|c| c.package.name.as_str()).collect();
    assert!(names.contains(&"rust"));
    assert!(names.contains(&"redis"));
    assert!(names.contains(&"ghcr.io/example/app"));
    assert!(names.contains(&"postgres"));
    assert!(names.contains(&"mcr.microsoft.com/devcontainers/base"));
    assert!(!names.contains(&"builder"));
    assert!(!names.contains(&"scratch"));
    assert!(images.iter().all(|c| c.package.purl.is_none()));
    assert!(
        inv.diagnostics
            .iter()
            .any(|d| d.rule_id == "container.unpinned")
    );
    assert!(
        inv.diagnostics
            .iter()
            .any(|d| d.rule_id == "container.unresolved_arg")
    );
}

#[test]
fn ci_and_git_extractors_identify_actions_precommit_and_submodules() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir_all(tmp.path().join(".github/workflows")).unwrap();
    fs::write(
        tmp.path().join(".github/workflows/ci.yml"),
        r#"
steps:
  - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683
  - uses: Swatinem/rust-cache@v2
  - uses: ./local-action
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join(".pre-commit-config.yaml"),
        "repos:\n  - repo: https://github.com/pre-commit/pre-commit-hooks\n    rev: v5.0.0\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join(".gitmodules"),
        "[submodule \"vendor/doodle\"]\n\tpath = vendor/doodle\n\turl = https://github.com/iamthatian/doodle\n\tbranch = main\n",
    )
    .unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    let actions = inv.components_of_kind(&ComponentKind::CiAction);
    assert_eq!(actions.len(), 3);
    assert!(
        actions
            .iter()
            .any(|a| a.package.name == "actions/checkout" && a.checksum.is_some())
    );
    assert!(
        inv.diagnostics
            .iter()
            .any(|d| d.rule_id == "ci.unpinned_action")
    );

    let repos = inv.components_of_kind(&ComponentKind::GitRepository);
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].package.name, "vendor/doodle");
}

#[test]
fn go_replace_after_require_and_exclude_and_go_work() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("go.mod"),
        r#"
module example.com/app

require (
    example.com/local v0.0.0
    example.com/old v1.0.0
    example.com/keep v1.2.3
)

exclude example.com/old v1.0.0
replace example.com/local => ../local
"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("go.work"),
        "go 1.23\nreplace example.com/keep => ../keep-override\n",
    )
    .unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    assert_eq!(inv.components.len(), 2);
    assert!(
        inv.components
            .iter()
            .all(|c| c.package.name != "example.com/old")
    );
    assert!(
        inv.components
            .iter()
            .all(|c| !c.package.source.is_public_registry())
    );
}

#[test]
fn swift_xcode_resolved_and_revision_pin_diagnostic() {
    let tmp = TempDir::new().unwrap();
    let spm_dir = tmp
        .path()
        .join("App.xcodeproj/project.xcworkspace/xcshareddata/swiftpm");
    fs::create_dir_all(&spm_dir).unwrap();
    fs::write(
        spm_dir.join("Package.resolved"),
        r#"{
  "version": 2,
  "pins": [
    {
      "identity": "my-lib",
      "location": "https://github.com/example/my-lib",
      "state": { "branch": "main", "revision": "deadbeef" }
    }
  ]
}"#,
    )
    .unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);
    assert_eq!(inv.components.len(), 1);
    assert_eq!(inv.components[0].package.name, "my-lib");
    assert!(
        inv.diagnostics
            .iter()
            .any(|d| d.rule_id == "swift.revision_pin")
    );
}

#[test]
fn python_pylock_and_bun_lockb_diagnostic() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("pylock.toml"),
        "lock-version = \"1.0\"\n[[packages]]\nname = \"requests\"\nversion = \"2.32.3\"\n",
    )
    .unwrap();
    fs::write(tmp.path().join("bun.lockb"), b"binary").unwrap();
    fs::write(tmp.path().join("package.json"), "{}").unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    assert!(inv.components.iter().any(|c| c.package.name == "requests" && c.package.version.as_deref() == Some("2.32.3")));
    assert!(
        inv.diagnostics
            .iter()
            .any(|d| d.rule_id == "lockfile.unsupported_format")
    );
}

#[test]
fn high_priority_ecosystem_extractors_work() {
    // NuGet
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("packages.lock.json"),
        r#"{"version":1,"dependencies":{"net8.0":{"Newtonsoft.Json":{"type":"Direct","resolved":"13.0.3","contentHash":"abc"}}}}"#,
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.completeness, InventoryCompleteness::Resolved);
    assert_eq!(inv.components[0].package.name, "Newtonsoft.Json");

    // Maven (declarations only)
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("pom.xml"),
        "<project><dependencies><dependency>\n<groupId>org.slf4j</groupId>\n<artifactId>slf4j-api</artifactId>\n<version>2.0.16</version>\n</dependency></dependencies></project>",
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.completeness, InventoryCompleteness::Declared);
    assert_eq!(inv.declarations[0].package.name, "org.slf4j:slf4j-api");

    // Gradle
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("gradle.lockfile"),
        "org.junit.jupiter:junit-jupiter:5.11.0=test\n",
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(
        inv.components[0].package.name,
        "org.junit.jupiter:junit-jupiter"
    );

    // Ruby
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Gemfile.lock"),
        "GEM\n  specs:\n    rack (3.1.8)\n",
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.components[0].package.name, "rack");

    // PHP
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("composer.lock"),
        r#"{"packages":[{"name":"monolog/monolog","version":"v3.7.0","dist":{"shasum":"xyz"}}]}"#,
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.components[0].package.version.as_deref(), Some("3.7.0"));

    // Dart
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("pubspec.lock"),
        "packages:\n  http:\n    dependency: \"direct main\"\n    version: \"1.2.2\"\n",
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.components[0].package.name, "http");

    // BEAM / Elixir
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("mix.lock"),
        "%{\n  \"jason\": {:hex, :jason, \"1.4.4\", \"abc\", [:mix], [], \"hexpm\", \"def\"},\n}\n",
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.components[0].package.name, "jason");

    // CocoaPods
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Podfile.lock"),
        "PODS:\n  - Alamofire (5.9.1)\n",
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.components[0].package.name, "Alamofire");

    // Deno
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("deno.lock"),
        r#"{"version":"4","jsr":{"@std/path@1.0.8":{"integrity":"sha256-abc"}}}"#,
    )
    .unwrap();
    let inv = extract_project_inventory(
        &ProjectContext::discover(tmp.path()).unwrap(),
        &mut EvidenceStore::new(),
    );
    assert_eq!(inv.components[0].package.name, "@std/path");
}

#[test]
fn merge_adopts_other_completeness_when_empty_and_capabilities_are_honest() {
    let mut base = DependencyInventory::default();
    let other = DependencyInventory {
        completeness: InventoryCompleteness::Resolved,
        ..Default::default()
    };
    base.merge(other);
    assert_eq!(base.completeness, InventoryCompleteness::Resolved);

    let extractors = builtin_extractors();
    let maven = extractors
        .iter()
        .find(|e| e.descriptor().id == "maven-native")
        .unwrap();
    assert!(!maven.capabilities().resolved_inventory);
    let containers = extractors
        .iter()
        .find(|e| e.descriptor().id == "containers-native")
        .unwrap();
    assert!(!containers.capabilities().resolved_inventory);
}
