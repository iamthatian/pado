#![cfg(feature = "full")]

use libpado::inspection::inventory::custom::{
    CustomExtractorConfig, CustomExtractorFields, CustomExtractorIdentity,
};
use libpado::inspection::providers::forge;
use libpado::inspection::transport::{
    is_forbidden_ip, same_origin, strip_sensitive_headers, validate_remote_url,
};
use libpado::inspection::versioning::{
    analyze_updates, compare_versions_checked, satisfies_requirement, supports_version_comparison,
};
use libpado::inspection::{
    CheckCategory, ComponentKind, EcosystemId, EvidenceStore, ForgeKind, ForgeRepoRef,
    HealthConfig, HttpRequest, HttpResponse, HttpTransport, InMemoryCache, InspectionOptions,
    InventoryCompleteness, NetworkMode, PackageSource, PackageUrl, ProjectContext, TransportError,
    extract_project_inventory, inspect_project_health,
};
use std::collections::BTreeMap;
use std::fs;
use std::net::IpAddr;
use std::str::FromStr;
use tempfile::TempDir;

struct MockTransport {
    responses: BTreeMap<String, String>,
}

impl HttpTransport for MockTransport {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        if let Some(body) = self.responses.get(&req.url) {
            return Ok(HttpResponse {
                status: 200,
                body: body.clone(),
                etag: None,
                retry_after_secs: None,
            });
        }
        for (prefix, body) in &self.responses {
            if req.url.starts_with(prefix) {
                return Ok(HttpResponse {
                    status: 200,
                    body: body.clone(),
                    etag: None,
                    retry_after_secs: None,
                });
            }
        }
        Err(TransportError::HttpStatus {
            status: 404,
            message: format!("mock 404 for {}", req.url),
        })
    }
}

#[test]
fn test_transport_ssrf_and_redirect_header_isolation() {
    assert!(is_forbidden_ip(IpAddr::from_str("100.64.0.1").unwrap()));
    assert!(is_forbidden_ip(
        IpAddr::from_str("::ffff:127.0.0.1").unwrap()
    ));
    assert!(is_forbidden_ip(IpAddr::from_str("fc00::1").unwrap()));
    assert!(is_forbidden_ip(IpAddr::from_str("fe80::1").unwrap()));
    assert!(!is_forbidden_ip(IpAddr::from_str("93.184.216.34").unwrap()));

    assert!(validate_remote_url("https://service.corp.internal/api").is_err());
    assert!(validate_remote_url("http://[::ffff:127.0.0.1]/admin").is_err());
    assert!(validate_remote_url("https://api.deps.dev/v3/systems/CARGO").is_ok());

    let a = url::Url::parse("https://api.github.com/repos/a/b").unwrap();
    let b = url::Url::parse("https://objects.githubusercontent.com/file").unwrap();
    assert!(!same_origin(&a, &b));

    let mut headers = BTreeMap::new();
    headers.insert("Authorization".to_string(), "Bearer secret".to_string());
    headers.insert("PRIVATE-TOKEN".to_string(), "glpat-secret".to_string());
    headers.insert("Accept".to_string(), "application/json".to_string());
    strip_sensitive_headers(&mut headers);
    assert!(!headers.contains_key("Authorization"));
    assert!(!headers.contains_key("PRIVATE-TOKEN"));
    assert!(headers.contains_key("Accept"));
}

#[test]
fn test_forge_trusted_hosts_reject_substring_spoofing() {
    let spoofed =
        ForgeRepoRef::parse_remote_url("https://evil-gitlab.example.com/org/repo.git").unwrap();
    assert_eq!(spoofed.kind, ForgeKind::Unknown);

    let mut trusted = BTreeMap::new();
    trusted.insert(ForgeKind::GitLab, vec!["git.internal.acme.com".to_string()]);
    let internal = ForgeRepoRef::parse_remote_url_with_trusted_hosts(
        "https://git.internal.acme.com/team/app.git",
        &trusted,
    )
    .unwrap();
    assert_eq!(internal.kind, ForgeKind::GitLab);

    assert!(forge::is_trusted_forge_host(
        ForgeKind::GitHub,
        "github.com",
        None,
        &[]
    ));
    assert!(!forge::is_trusted_forge_host(
        ForgeKind::GitLab,
        "evil-gitlab.example.com",
        None,
        &[]
    ));
    assert!(forge::is_trusted_forge_host(
        ForgeKind::GitLab,
        "git.internal.acme.com",
        None,
        &["git.internal.acme.com".to_string()]
    ));
}

#[test]
fn test_package_provenance_protects_private_registries() {
    // 1. pnpm without tarball URL or public .npmrc must NOT assume public npmjs
    let pnpm_dir = TempDir::new().unwrap();
    fs::write(
        pnpm_dir.path().join("package.json"),
        r#"{"name":"app","dependencies":{"@acme/private":"^1.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        pnpm_dir.path().join("pnpm-lock.yaml"),
        "lockfileVersion: '9.0'\npackages:\n  '@acme/private@1.0.0':\n    resolution: {integrity: sha512-abc}\n",
    )
    .unwrap();
    fs::write(
        pnpm_dir.path().join(".npmrc"),
        "@acme:registry=https://npm.internal.acme.com/\n",
    )
    .unwrap();
    let ctx = ProjectContext::discover(pnpm_dir.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);
    let comp = inv
        .components
        .iter()
        .find(|c| c.package.name == "@acme/private")
        .unwrap();
    assert!(
        !comp.package.source.is_public_registry(),
        "private scoped pnpm package must never be marked public"
    );

    // 2. NuGet with private nuget.config must NOT assume public nuget.org
    let nuget_dir = TempDir::new().unwrap();
    fs::write(
        nuget_dir.path().join("nuget.config"),
        r#"<configuration><packageSources><clear /><add key="corp" value="https://pkgs.internal.acme/v3/index.json" /></packageSources></configuration>"#,
    )
    .unwrap();
    fs::write(
        nuget_dir.path().join("packages.lock.json"),
        r#"{"version":1,"dependencies":{"net8.0":{"Acme.Internal":{"type":"Direct","resolved":"1.2.3"}}}}"#,
    )
    .unwrap();
    let nctx = ProjectContext::discover(nuget_dir.path()).unwrap();
    let ninv = extract_project_inventory(&nctx, &mut ev);
    let ncomp = ninv
        .components
        .iter()
        .find(|c| c.package.name == "Acme.Internal")
        .unwrap();
    assert!(!ncomp.package.source.is_public_registry());
}

#[test]
fn test_ecosystem_specific_versioning_and_spec_purls() {
    let pypi = EcosystemId::new(EcosystemId::PYPI);
    assert!(supports_version_comparison(&pypi));
    assert_eq!(
        compare_versions_checked(&pypi, "1.0a1", "1.0rc1"),
        Some(std::cmp::Ordering::Less)
    );
    assert_eq!(
        compare_versions_checked(&pypi, "1.0", "1.0.post1"),
        Some(std::cmp::Ordering::Less)
    );
    assert!(satisfies_requirement(&pypi, "1.4.9", "~=1.4.2"));
    assert!(!satisfies_requirement(&pypi, "1.5.0", "~=1.4.2"));

    let npm = EcosystemId::new(EcosystemId::NPM);
    assert!(satisfies_requirement(
        &npm,
        "3.2.1",
        ">=1.0.0 <2.0.0 || ^3.0.0"
    ));
    assert!(!satisfies_requirement(
        &npm,
        "2.0.0",
        ">=1.0.0 <2.0.0 || ^3.0.0"
    ));

    // Maven / NuGet / RubyGems must NOT fabricate compatibility via Cargo SemVer
    let maven = EcosystemId::new(EcosystemId::MAVEN);
    assert!(!supports_version_comparison(&maven));
    let cand = analyze_updates(
        &maven,
        "org.example:demo",
        Some("[1.0,2.0)"),
        "1.5.0",
        &[
            "1.5.0".to_string(),
            "1.9.0".to_string(),
            "2.0.0".to_string(),
        ],
        Some("2.0.0"),
    );
    assert!(!cand.comparison_supported);
    assert!(!cand.has_compatible_update);

    // Spec-compliant PURLs
    assert_eq!(
        PackageUrl::build(&npm, "@types/node", Some("22.0.0")).as_str(),
        "pkg:npm/%40types/node@22.0.0"
    );
    assert_eq!(
        PackageUrl::build(&maven, "org.junit.jupiter:junit-jupiter", Some("5.10.0")).as_str(),
        "pkg:maven/org.junit.jupiter/junit-jupiter@5.10.0"
    );
    assert_eq!(
        PackageUrl::build(
            &EcosystemId::new(EcosystemId::PACKAGIST),
            "symfony/console",
            Some("7.0.0")
        )
        .as_str(),
        "pkg:composer/symfony/console@7.0.0"
    );
}

#[test]
fn test_completed_extractors_nuget_assets_maven_gradle_beam() {
    let mut ev = EvidenceStore::new();

    // 1. NuGet project.assets.json with public nuget.org restore source
    let nuget_dir = TempDir::new().unwrap();
    fs::write(
        nuget_dir.path().join("project.assets.json"),
        r#"{
            "version": 3,
            "libraries": {
                "Newtonsoft.Json/13.0.3": { "type": "package", "sha512": "abc123" },
                "System.Buffers/4.5.1": { "type": "package" }
            },
            "project": {
                "frameworks": {
                    "net8.0": {
                        "dependencies": {
                            "Newtonsoft.Json": { "target": "Package", "version": "[13.0.3, )" }
                        }
                    }
                },
                "restore": {
                    "sources": {
                        "https://api.nuget.org/v3/index.json": {}
                    }
                }
            }
        }"#,
    )
    .unwrap();
    let nctx = ProjectContext::discover(nuget_dir.path()).unwrap();
    let ninv = extract_project_inventory(&nctx, &mut ev);
    assert_eq!(ninv.completeness, InventoryCompleteness::Resolved);
    let newtonsoft = ninv
        .components
        .iter()
        .find(|c| c.package.name == "Newtonsoft.Json")
        .unwrap();
    assert!(newtonsoft.direct);
    assert!(newtonsoft.package.source.is_public_registry());
    let buffers = ninv
        .components
        .iter()
        .find(|c| c.package.name == "System.Buffers")
        .unwrap();
    assert!(!buffers.direct);

    // 2. Maven pom.xml with roxmltree + property interpolation
    let maven_dir = TempDir::new().unwrap();
    fs::write(
        maven_dir.path().join("pom.xml"),
        r#"<project>
            <properties><junit.version>5.10.2</junit.version></properties>
            <dependencies>
                <dependency>
                    <groupId>org.junit.jupiter</groupId>
                    <artifactId>junit-jupiter</artifactId>
                    <version>${junit.version}</version>
                    <scope>test</scope>
                </dependency>
            </dependencies>
        </project>"#,
    )
    .unwrap();
    let mctx = ProjectContext::discover(maven_dir.path()).unwrap();
    let minv = extract_project_inventory(&mctx, &mut ev);
    assert_eq!(minv.declarations.len(), 1);
    assert_eq!(
        minv.declarations[0].package.name,
        "org.junit.jupiter:junit-jupiter"
    );
    assert_eq!(minv.declarations[0].requirement.as_deref(), Some("5.10.2"));

    // 3. Gradle libs.versions.toml
    let gradle_dir = TempDir::new().unwrap();
    fs::create_dir_all(gradle_dir.path().join("gradle")).unwrap();
    fs::write(
        gradle_dir.path().join("gradle/libs.versions.toml"),
        "[versions]\nguava = \"33.0.0-jre\"\n[libraries]\nguava = { module = \"com.google.guava:guava\", version.ref = \"guava\" }\n",
    )
    .unwrap();
    let gctx = ProjectContext::discover(gradle_dir.path()).unwrap();
    let ginv = extract_project_inventory(&gctx, &mut ev);
    assert_eq!(ginv.declarations.len(), 1);
    assert_eq!(ginv.declarations[0].package.name, "com.google.guava:guava");
    assert_eq!(
        ginv.declarations[0].requirement.as_deref(),
        Some("33.0.0-jre")
    );

    // 4. BEAM rebar.lock (direct level 0 vs transitive level 1)
    let beam_dir = TempDir::new().unwrap();
    fs::write(
        beam_dir.path().join("rebar.lock"),
        r#"{"1.2.0",
[{<<"cowboy">>,{pkg,<<"cowboy">>,<<"2.12.0">>},0},
 {<<"cowlib">>,{pkg,<<"cowlib">>,<<"2.13.0">>},1}]}.
"#,
    )
    .unwrap();
    let bctx = ProjectContext::discover(beam_dir.path()).unwrap();
    let binv = extract_project_inventory(&bctx, &mut ev);
    let cowboy = binv
        .components
        .iter()
        .find(|c| c.package.name == "cowboy")
        .unwrap();
    let cowlib = binv
        .components
        .iter()
        .find(|c| c.package.name == "cowlib")
        .unwrap();
    assert!(cowboy.direct);
    assert!(!cowlib.direct);
}

#[test]
fn test_end_to_end_provider_routing_native_registries_kev_epss_and_custom_extractor() {
    let dir = TempDir::new().unwrap();
    // Dart pubspec.lock -> routes to pub.dev + OSV + KEV + EPSS
    fs::write(
        dir.path().join("pubspec.lock"),
        "packages:\n  http:\n    dependency: \"direct main\"\n    version: \"1.1.0\"\n",
    )
    .unwrap();
    // Terraform lockfile -> routes to terraform-registry
    fs::write(
        dir.path().join(".terraform.lock.hcl"),
        "provider \"registry.terraform.io/hashicorp/aws\" {\n  version = \"5.0.0\"\n}\n",
    )
    .unwrap();
    // Custom YAML dependency file -> extracted by CustomExtractorConfig
    fs::write(
        dir.path().join("vendor-deps.yaml"),
        "meta:\n  items:\n    - pkg:\n        name: custom-sdk\n        ver: '2.1.0'\n",
    )
    .unwrap();

    let mut responses = BTreeMap::new();
    responses.insert(
        "https://pub.dev/api/packages/http".to_string(),
        r#"{"latest":{"version":"1.2.2"},"versions":[{"version":"1.1.0"},{"version":"1.2.2"}]}"#
            .to_string(),
    );
    responses.insert(
        "https://registry.terraform.io/v1/providers/hashicorp/aws/versions".to_string(),
        r#"{"versions":[{"version":"5.0.0"},{"version":"5.50.0"}]}"#.to_string(),
    );
    responses.insert(
        "https://api.osv.dev/v1/querybatch".to_string(),
        r#"{"results":[{"vulns":[{"id":"GHSA-test-1234"}]}]}"#.to_string(),
    );
    responses.insert(
        "https://api.osv.dev/v1/vulns/GHSA-test-1234".to_string(),
        r#"{"id":"GHSA-test-1234","aliases":["CVE-2024-99999"],"summary":"Test vuln","database_specific":{"severity":"HIGH"}}"#
            .to_string(),
    );
    responses.insert(
        "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json"
            .to_string(),
        r#"{"vulnerabilities":[{"cveID":"CVE-2024-99999"}]}"#.to_string(),
    );
    responses.insert(
        "https://api.first.org/data/v1/epss?cve=CVE-2024-99999".to_string(),
        r#"{"data":[{"cve":"CVE-2024-99999","epss":"0.9123","percentile":"0.995"}]}"#.to_string(),
    );

    let transport = MockTransport { responses };
    let cache = InMemoryCache::new();
    let mut cfg = HealthConfig::default();
    cfg.extractors.push(CustomExtractorConfig {
        id: "vendor-yaml".to_string(),
        files: vec!["vendor-deps.yaml".to_string()],
        format: "yaml".to_string(),
        collection: "meta.items".to_string(),
        fields: CustomExtractorFields {
            name: "pkg.name".to_string(),
            version: Some("pkg.ver".to_string()),
            repository: None,
        },
        identity: CustomExtractorIdentity {
            kind: ComponentKind::ExternalArtifact,
            ecosystem: Some("vendor".to_string()),
            provider: None,
        },
    });

    let opts = InspectionOptions {
        network_mode: NetworkMode::Online,
        only_categories: Some(vec![CheckCategory::Updates, CheckCategory::Security]),
        ..Default::default()
    };

    let out = inspect_project_health(dir.path(), &cfg, &opts, &transport, &cache).unwrap();

    // Verify native pub.dev and terraform-registry were routed and found updates
    assert!(out.report.providers.contains_key("pub.dev"));
    assert!(out.report.providers.contains_key("terraform-registry"));
    assert!(
        out.updates
            .iter()
            .any(|u| u.package == "http" && u.has_compatible_update)
    );
    assert!(
        out.updates
            .iter()
            .any(|u| u.package.contains("hashicorp/aws") && u.has_compatible_update)
    );

    // Verify CISA KEV and FIRST EPSS enriched the OSV advisory
    assert!(out.report.providers.contains_key("cisa-kev"));
    assert!(out.report.providers.contains_key("first-epss"));
    let adv = out
        .advisories
        .values()
        .flatten()
        .find(|a| a.id == "GHSA-test-1234")
        .unwrap();
    assert_eq!(adv.known_exploited, Some(true));
    assert_eq!(adv.epss_score, Some(0.9123));

    // Verify custom YAML extractor was invoked by inspect_project_health
    assert!(
        out.inventory
            .declarations
            .iter()
            .any(|d| d.package.name == "custom-sdk" && d.requirement.as_deref() == Some("2.1.0"))
    );
}

#[test]
fn test_workspace_wide_inventory_and_detector_registry_unification() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - packages/*\n",
    )
    .unwrap();
    fs::write(dir.path().join("package.json"), r#"{"name":"mono"}"#).unwrap();
    fs::create_dir_all(dir.path().join("packages/web")).unwrap();
    fs::write(
        dir.path().join("packages/web/package.json"),
        r#"{"name":"web","dependencies":{"zod":"^3.23.0"}}"#,
    )
    .unwrap();

    let ctx = ProjectContext::discover(dir.path()).unwrap();
    assert!(ctx.detection.has_workspace("pnpm-workspace") || ctx.workspace.is_some());

    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);
    assert!(
        inv.declarations.iter().any(|d| d.package.name == "zod"),
        "workspace member declarations must be included in workspace-wide inventory"
    );

    // Ensure unknown/skipped components keep report.complete == false
    let mut report = libpado::inspection::InspectionReport {
        schema_version: libpado::inspection::INSPECTION_SCHEMA_VERSION,
        project: libpado::inspection::ProjectRef {
            name: "mono".to_string(),
            root: dir.path().to_path_buf(),
            workspace_root: None,
            ecosystems: vec![EcosystemId::new(EcosystemId::PNPM)],
            vcs: None,
            workspace_members: 1,
        },
        snapshot: libpado::inspection::SnapshotMeta {
            inspected_at: chrono::Utc::now(),
            network_mode: NetworkMode::Offline,
            revision: None,
            dirty: None,
            input_fingerprints: BTreeMap::new(),
        },
        observations: Vec::new(),
        findings: Vec::new(),
        evidence: Vec::new(),
        coverage: libpado::inspection::CoverageReport {
            unsupported_components: 1,
            ..Default::default()
        },
        providers: BTreeMap::new(),
        planned_operations: Vec::new(),
        summary: libpado::inspection::ReportSummary::default(),
        complete: true,
    };
    report.finalize();
    assert!(!report.complete);
    assert_eq!(
        report.summary.status,
        libpado::inspection::ExecutionStatus::Partial
    );
}

#[test]
fn test_package_source_unknown_not_public() {
    assert!(!PackageSource::Unknown.is_public_registry());
}
