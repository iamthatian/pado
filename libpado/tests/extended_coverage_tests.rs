#![cfg(feature = "inspection")]

use libpado::inspection::context::ProjectContext;
use libpado::inspection::evidence::EvidenceStore;
use libpado::inspection::inventory::custom::{
    CustomExtractorConfig, CustomExtractorFields, CustomExtractorIdentity,
};
use libpado::inspection::inventory::{
    ComponentKind, InventoryCompleteness, extract_project_inventory,
};
use libpado::inspection::providers::registries::{
    NativeRegistry, oci_tags_url, parse_registry_payload, terraform_provider_versions_url,
};
use libpado::inspection::providers::security_enrichment::{CisaKevCatalog, parse_epss_response};
use std::fs;
use tempfile::TempDir;

#[test]
fn native_cpp_extractors_vcpkg_conan_cmake_meson() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("vcpkg.json"),
        r#"{"dependencies":["fmt",{"name":"zlib","version>=":"1.3"}]}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("conan.lock"),
        r#"{"version":"0.5","requires":["boost/1.86.0#rev123"]}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("CMakeLists.txt"),
        "find_package(Freetype 2.12 REQUIRED)\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("meson.build"),
        "dep = dependency('harfbuzz')\n",
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("subprojects")).unwrap();
    fs::write(
        tmp.path().join("subprojects/raylib.wrap"),
        "[wrap-git]\nurl = https://github.com/raysan5/raylib.git\nrevision = 5.5\n",
    )
    .unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    assert!(inv.declarations.iter().any(|d| d.package.name == "fmt"));
    assert!(inv.declarations.iter().any(|d| d.package.name == "zlib"));
    assert!(
        inv.components
            .iter()
            .any(|c| c.package.name == "boost" && c.package.version.as_deref() == Some("1.86.0"))
    );
    assert!(
        inv.declarations
            .iter()
            .any(|d| d.package.name == "Freetype")
    );
    assert!(
        inv.declarations
            .iter()
            .any(|d| d.package.name == "harfbuzz")
    );
    assert!(
        inv.declarations
            .iter()
            .any(|d| d.package.name == "raylib" && d.package.kind == ComponentKind::GitRepository)
    );
    assert!(
        inv.diagnostics
            .iter()
            .any(|d| d.rule_id == "build_system.static_only")
    );
}

#[test]
fn infra_extractors_terraform_helm_nix_homebrew() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join(".terraform.lock.hcl"),
        "provider \"registry.terraform.io/hashicorp/aws\" {\n  version = \"5.80.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("Chart.yaml"),
        "name: demo\ndependencies:\n  - name: postgresql\n    version: \"16.2.0\"\n    repository: \"https://charts.bitnami.com/bitnami\"\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("flake.lock"),
        r#"{"version":7,"nodes":{"nixpkgs":{"locked":{"type":"github","owner":"NixOS","repo":"nixpkgs","rev":"abc123","narHash":"sha256-xyz"}},"root":{}}}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("Brewfile"),
        "brew \"ripgrep\"\ncask \"ghostty\"\n",
    )
    .unwrap();

    let ctx = ProjectContext::discover(tmp.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    assert!(
        inv.components_of_kind(&ComponentKind::InfrastructureProvider)
            .iter()
            .any(|c| c.package.version.as_deref() == Some("5.80.0"))
    );
    assert!(
        inv.declarations
            .iter()
            .any(|d| d.package.kind == ComponentKind::HelmChart && d.package.name == "postgresql")
    );
    assert!(
        inv.components_of_kind(&ComponentKind::GitRepository)
            .iter()
            .any(|c| c.package.name == "nixpkgs")
    );
    assert!(
        inv.declarations
            .iter()
            .any(|d| d.package.kind == ComponentKind::SystemPackage && d.package.name == "ripgrep")
    );
}

#[test]
fn custom_toml_configured_extractor_works_for_json() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("sdk.json"),
        r#"{"dependencies":[{"name":"doodle","version":"0.2.0","repository":"https://github.com/iamthatian/doodle"}]}"#,
    )
    .unwrap();
    let cfg = CustomExtractorConfig {
        id: "custom-sdk".to_string(),
        files: vec!["sdk.json".to_string()],
        format: "json".to_string(),
        collection: "dependencies".to_string(),
        fields: CustomExtractorFields {
            name: "name".to_string(),
            version: Some("version".to_string()),
            repository: Some("repository".to_string()),
        },
        identity: CustomExtractorIdentity {
            kind: ComponentKind::GitRepository,
            ecosystem: Some("jai".to_string()),
            provider: Some("git-releases".to_string()),
        },
    };
    let inv = cfg.extract(tmp.path(), "demo", &mut EvidenceStore::new());
    assert_eq!(inv.completeness, InventoryCompleteness::Declared);
    assert_eq!(inv.declarations.len(), 1);
    assert_eq!(inv.declarations[0].package.name, "doodle");
    assert_eq!(
        inv.declarations[0].package.kind,
        ComponentKind::GitRepository
    );
}

#[test]
fn native_registry_parsers_and_url_builders_work() {
    assert_eq!(
        NativeRegistry::Packagist.metadata_url("monolog/monolog"),
        "https://repo.packagist.org/p2/monolog/monolog.json"
    );
    assert_eq!(
        oci_tags_url("registry-1.docker.io", "postgres"),
        "https://registry-1.docker.io/v2/library/postgres/tags/list"
    );
    assert_eq!(
        terraform_provider_versions_url("hashicorp", "aws"),
        "https://registry.terraform.io/v1/providers/hashicorp/aws/versions"
    );

    let hex_json: serde_json::Value = serde_json::from_str(
        r#"{"latest_stable_version":"1.4.4","meta":{"licenses":["Apache-2.0"]},"html_url":"https://hex.pm/packages/jason"}"#,
    )
    .unwrap();
    let meta = parse_registry_payload(NativeRegistry::HexPm, "jason", &hex_json);
    assert_eq!(meta.latest_version.as_deref(), Some("1.4.4"));
    assert_eq!(meta.license.as_deref(), Some("Apache-2.0"));

    let pub_json: serde_json::Value = serde_json::from_str(
        r#"{"latest":{"version":"1.2.2","pubspec":{"homepage":"https://dart.dev"}},"isDiscontinued":false}"#,
    )
    .unwrap();
    let meta = parse_registry_payload(NativeRegistry::PubDev, "http", &pub_json);
    assert_eq!(meta.latest_version.as_deref(), Some("1.2.2"));
}

#[test]
fn kev_and_epss_parsers_keep_signals_independent() {
    let kev = CisaKevCatalog::parse(r#"{"vulnerabilities":[{"cveID":"CVE-2024-1234"}]}"#).unwrap();
    assert!(kev.is_known_exploited("cve-2024-1234"));
    assert!(!kev.is_known_exploited("CVE-2024-9999"));

    let epss = parse_epss_response(
        r#"{"data":[{"cve":"CVE-2024-1234","epss":"0.875","percentile":"0.991"}]}"#,
    )
    .unwrap();
    let score = &epss["CVE-2024-1234"];
    assert!((score.epss - 0.875).abs() < 1e-6);
    assert!((score.percentile - 0.991).abs() < 1e-6);
}
