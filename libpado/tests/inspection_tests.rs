#![cfg(all(feature = "inspection", feature = "inventory", feature = "network"))]

use chrono::NaiveDate;
use libpado::inspection::{
    AdvisorySeverity, CheckCategory, CiStatus, CiSubject, EcosystemId, ExecutionStatus,
    ExitCodePolicy, ForgeKind, ForgeRepoRef, HealthConfig, HttpRequest, HttpResponse,
    HttpTransport, InMemoryCache, InspectionOptions, IntelligenceCache, InventoryCompleteness,
    LicenseEvaluation, LicensePolicy, NetworkMode, ProjectContext, RuleAction, SqliteCache,
    TransportError, analyze_updates, extract_project_inventory, inspect_portfolio,
    inspect_project_health, inventory::sbom, providers::forge, redact_url, validate_remote_url,
};
use std::collections::BTreeMap;
use std::fs;
use std::sync::Mutex;
use tempfile::TempDir;

/// Deterministic mock HTTP transport recording all outbound requests.
struct MockTransport {
    routes: BTreeMap<String, Result<HttpResponse, TransportError>>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl MockTransport {
    fn new() -> Self {
        Self {
            routes: BTreeMap::new(),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn with_json(mut self, url_contains: &str, body: serde_json::Value) -> Self {
        self.routes.insert(
            url_contains.to_string(),
            Ok(HttpResponse {
                status: 200,
                body: body.to_string(),
                etag: Some("\"v1\"".to_string()),
                retry_after_secs: None,
            }),
        );
        self
    }

    fn with_error(mut self, url_contains: &str, err: TransportError) -> Self {
        self.routes.insert(url_contains.to_string(), Err(err));
        self
    }

    fn recorded_requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl HttpTransport for MockTransport {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.requests.lock().unwrap().push(req.clone());
        for (pattern, resp) in &self.routes {
            if req.url.contains(pattern) {
                return resp.clone();
            }
        }
        Err(TransportError::HttpStatus {
            status: 404,
            message: format!("unmocked URL: {}", req.url),
        })
    }
}

#[test]
fn acceptance_1_polyglot_rust_and_npm_monorepo() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("poly-mono");
    fs::create_dir_all(&root).unwrap();

    fs::write(
        root.join("Cargo.toml"),
        r#"[package]
name = "poly-mono"
version = "0.1.0"

[dependencies]
tokio = "1.48"
"#,
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        r#"version = 4

[[package]]
name = "poly-mono"
version = "0.1.0"
dependencies = ["tokio 1.48.0"]

[[package]]
name = "tokio"
version = "1.48.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "abc123"
"#,
    )
    .unwrap();
    fs::write(
        root.join("package.json"),
        r#"{
  "name": "poly-mono-ui",
  "dependencies": {
    "react": "^19.0.0",
    "@types/node": "^22.0.0"
  }
}"#,
    )
    .unwrap();
    fs::write(
        root.join("package-lock.json"),
        r#"{
  "name": "poly-mono-ui",
  "lockfileVersion": 3,
  "packages": {
    "": { "name": "poly-mono-ui" },
    "node_modules/react": {
      "version": "19.0.0",
      "resolved": "https://registry.npmjs.org/react/-/react-19.0.0.tgz",
      "license": "MIT"
    },
    "node_modules/@types/node": {
      "version": "22.0.0",
      "resolved": "https://registry.npmjs.org/@types/node/-/node-22.0.0.tgz",
      "license": "MIT"
    }
  }
}"#,
    )
    .unwrap();

    let ctx = ProjectContext::discover(&root).unwrap();
    let mut ev = libpado::inspection::EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    assert_eq!(inv.completeness, InventoryCompleteness::Resolved);
    assert!(inv.ecosystems.contains(&EcosystemId::new("cargo")));
    assert!(inv.ecosystems.contains(&EcosystemId::new("npm")));
    assert!(
        inv.components
            .iter()
            .any(|c| c.package.purl.as_ref().map(|p| p.as_str()) == Some("pkg:cargo/tokio@1.48.0"))
    );
    assert!(inv.components.iter().any(|c| {
        c.package.purl.as_ref().map(|p| p.as_str()) == Some("pkg:npm/%40types/node@22.0.0")
    }));
}

#[test]
fn acceptance_2_multi_version_retains_distinct_component_ids() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("multi-ver");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nsyn = \"2.0\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        r#"version = 3
[[package]]
name = "app"
version = "0.1.0"
dependencies = ["syn 2.0.100", "old-dep 0.1.0"]

[[package]]
name = "old-dep"
version = "0.1.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["syn 1.0.109"]

[[package]]
name = "syn"
version = "1.0.109"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "syn"
version = "2.0.100"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    )
    .unwrap();

    let ctx = ProjectContext::discover(&root).unwrap();
    let mut ev = libpado::inspection::EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);

    let syns: Vec<_> = inv
        .components
        .iter()
        .filter(|c| c.package.name == "syn")
        .collect();
    assert_eq!(syns.len(), 2);
    assert_ne!(syns[0].id, syns[1].id);

    let why_paths = inv.why("syn");
    assert!(!why_paths.is_empty());
}

#[test]
fn acceptance_3_private_package_never_sent_to_public_providers() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("priv-app");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"priv-app\"\nversion = \"0.1.0\"\n[dependencies]\nsecret-corp = { version = \"1.0\", registry = \"corp\" }\ntokio = \"1.48\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        r#"version = 3
[[package]]
name = "priv-app"
version = "0.1.0"
dependencies = ["secret-corp", "tokio"]

[[package]]
name = "secret-corp"
version = "1.0.0"
source = "registry+https://internal.corp.example/index"

[[package]]
name = "tokio"
version = "1.48.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    )
    .unwrap();

    let transport = MockTransport::new()
        .with_json(
            "api.osv.dev/v1/querybatch",
            serde_json::json!({ "results": [{}] }),
        )
        .with_json(
            "api.deps.dev/v3/systems/CARGO/packages/tokio",
            serde_json::json!({ "versions": [{ "versionKey": { "version": "1.48.0" }, "isDefault": true }] }),
        )
        .with_json(
            "api.deps.dev/v3/systems/CARGO/packages/tokio/versions/1.48.0",
            serde_json::json!({ "licenses": ["MIT"], "isDeprecated": false }),
        );
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Online,
        ..Default::default()
    };

    let out = inspect_project_health(&root, &cfg, &opts, &transport, &cache).unwrap();
    for req in transport.recorded_requests() {
        assert!(
            !req.url.contains("secret-corp"),
            "private package leaked in URL: {}",
            req.url
        );
        if let Some(ref body) = req.body {
            assert!(
                !body.contains("secret-corp"),
                "private package leaked in body: {}",
                body
            );
        }
    }
    assert!(
        out.report
            .coverage
            .skipped_reasons
            .iter()
            .any(|r| r.contains("withheld"))
    );
}

#[test]
fn acceptance_4_osv_failure_marks_incomplete_never_clean() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("osv-fail");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"osv-fail\"\nversion = \"0.1.0\"\n[dependencies]\ntokio = \"1.48\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 3\n[[package]]\nname = \"tokio\"\nversion = \"1.48.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let transport = MockTransport::new().with_error(
        "api.osv.dev/v1/querybatch",
        TransportError::HttpStatus {
            status: 500,
            message: "upstream error".to_string(),
        },
    );
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Online,
        only_categories: Some(vec![CheckCategory::Dependencies, CheckCategory::Security]),
        ..Default::default()
    };

    let out = inspect_project_health(&root, &cfg, &opts, &transport, &cache).unwrap();
    assert!(!out.report.complete);
    assert_eq!(out.report.coverage.advisory_unchecked, 1);
    assert_eq!(
        out.report.providers["osv"].status,
        ExecutionStatus::Failed
    );

    let exit_code = ExitCodePolicy {
        fail_on: None,
        require_complete: true,
    }
    .evaluate(&out.report);
    assert_eq!(exit_code, 3);
}

#[test]
fn acceptance_5_expired_exception_becomes_visible_again() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("exc-test");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"exc-test\"\nversion = \"0.1.0\"\n[dependencies]\ntokio = \"1.48\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 3\n[[package]]\nname = \"tokio\"\nversion = \"1.48.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();
    fs::write(
        root.join(".pado.toml"),
        r#"[health]
[[health.exceptions]]
rule = "security.vulnerability"
advisory = "GHSA-test-1234"
package = "pkg:cargo/tokio"
reason = "Affected function unused"
expires = "2026-06-01"
"#,
    )
    .unwrap();

    let transport = MockTransport::new()
        .with_json(
            "api.osv.dev/v1/querybatch",
            serde_json::json!({ "results": [{ "vulns": [{ "id": "GHSA-test-1234" }] }] }),
        )
        .with_json(
            "api.osv.dev/v1/vulns/GHSA-test-1234",
            serde_json::json!({
                "id": "GHSA-test-1234",
                "aliases": ["CVE-2026-0001"],
                "summary": "Test advisory"
            }),
        );
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();

    // Before expiry -> suppressed
    let before = inspect_project_health(
        &root,
        &cfg,
        &InspectionOptions {
            network_mode: NetworkMode::Online,
            only_categories: Some(vec![CheckCategory::Dependencies, CheckCategory::Security]),
            date_override: Some(NaiveDate::from_ymd_opt(2026, 5, 1).unwrap()),
            ..Default::default()
        },
        &transport,
        &cache,
    )
    .unwrap();
    assert_eq!(before.report.summary.suppressed, 1);
    assert_eq!(before.report.active_findings(None).len(), 0);

    // After expiry -> active again!
    let after = inspect_project_health(
        &root,
        &cfg,
        &InspectionOptions {
            network_mode: NetworkMode::Online,
            only_categories: Some(vec![CheckCategory::Dependencies, CheckCategory::Security]),
            date_override: Some(NaiveDate::from_ymd_opt(2026, 7, 1).unwrap()),
            ..Default::default()
        },
        &transport,
        &cache,
    )
    .unwrap();
    assert_eq!(after.report.summary.suppressed, 0);
    assert_eq!(after.report.active_findings(None).len(), 1);
    // Unknown severity must NOT be downgraded to low
    let adv = &after.advisories["pkg:cargo/tokio@1.48.0"][0];
    assert_eq!(adv.severity, AdvisorySeverity::Unknown);
}

#[test]
fn acceptance_6_dirty_worktree_never_inherits_passing_ci() {
    let transport = MockTransport::new().with_json(
        "check-runs",
        serde_json::json!({ "check_runs": [{ "status": "completed", "conclusion": "success" }] }),
    );
    let cache = InMemoryCache::new();
    let mut rt = libpado::inspection::providers::ProviderRuntime::new(
        &transport,
        &cache,
        NetworkMode::Online,
        true,
        5,
    );
    let repo = ForgeRepoRef::parse_remote_url("git@github.com:org/repo.git").unwrap();
    assert_eq!(repo.kind, ForgeKind::GitHub);

    let ci = forge::fetch_commit_ci(&mut rt, &repo, "abcdef123456", true, None, None, 300).unwrap();
    assert_eq!(ci.subject, CiSubject::UncommittedWorktree);
    assert_eq!(ci.status, CiStatus::Unavailable);
    assert_eq!(transport.recorded_requests().len(), 0);
}

#[test]
fn acceptance_7_offline_performs_zero_network_requests() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("offline-app");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"offline-app\"\nversion = \"0.1.0\"\n[dependencies]\ntokio = \"1.48\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 3\n[[package]]\nname = \"tokio\"\nversion = \"1.48.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    )
    .unwrap();

    let transport = MockTransport::new();
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Offline,
        ..Default::default()
    };

    let _ = inspect_project_health(&root, &cfg, &opts, &transport, &cache).unwrap();
    assert_eq!(transport.recorded_requests().len(), 0);
}

#[test]
fn misleading_legacy_checks_are_not_default_violations() {
    // Project with NO .git, NO .gitignore, NO README, NO LICENSE, NO node_modules, NO .venv
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("bare-node");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("package.json"), r#"{"name": "bare-node"}"#).unwrap();

    let transport = MockTransport::new();
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Local,
        ..Default::default()
    };

    let out = inspect_project_health(&root, &cfg, &opts, &transport, &cache).unwrap();
    assert_eq!(out.report.summary.errors, 0);
    assert_eq!(out.report.summary.warnings, 0);
}

#[test]
fn spdx_license_expression_semantics() {
    let policy = LicensePolicy {
        allow: vec!["MIT".to_string(), "Apache-2.0".to_string()],
        deny: vec!["AGPL-3.0-only".to_string()],
        unknown: Some(RuleAction::Warning),
    };

    // Dual-licensed MIT OR AGPL-3.0-only -> allowed because MIT satisfies the OR!
    assert_eq!(
        policy.evaluate("MIT OR AGPL-3.0-only"),
        LicenseEvaluation::Allowed
    );
    // Conjunctive MIT AND AGPL-3.0-only -> denied because AGPL cannot be avoided!
    let res = policy.evaluate("MIT AND AGPL-3.0-only");
    assert!(
        matches!(res, LicenseEvaluation::Denied { .. }),
        "expected Denied, got: {:?}",
        res
    );
    // Unapproved license -> NotAllowed
    assert!(matches!(
        policy.evaluate("GPL-3.0-only"),
        LicenseEvaluation::NotAllowed { .. }
    ));
    // NOASSERTION -> Unknown
    assert!(matches!(
        policy.evaluate("NOASSERTION"),
        LicenseEvaluation::Unknown { .. }
    ));
}

#[test]
fn versioning_semver_and_pep440() {
    let cargo = EcosystemId::new("cargo");
    let cand = analyze_updates(
        &cargo,
        "tokio",
        Some("^1.48"),
        "1.48.0",
        &[
            "1.48.0".to_string(),
            "1.51.0".to_string(),
            "2.0.0-alpha.1".to_string(),
            "2.0.0".to_string(),
        ],
        Some("2.0.0"),
    );
    assert_eq!(cand.latest_matching.as_deref(), Some("1.51.0"));
    assert_eq!(cand.latest_stable.as_deref(), Some("2.0.0"));
    assert!(cand.has_compatible_update);
    assert!(cand.has_major_update);

    let pypi = EcosystemId::new("pypi");
    let py_cand = analyze_updates(
        &pypi,
        "requests",
        Some(">=2.31,<3.0"),
        "2.31.0",
        &[
            "2.31.0".to_string(),
            "2.32.5".to_string(),
            "3.0.0rc1".to_string(),
        ],
        None,
    );
    assert_eq!(py_cand.latest_matching.as_deref(), Some("2.32.5"));
    assert_eq!(py_cand.latest_stable.as_deref(), Some("2.32.5"));
}

#[test]
fn sqlite_cache_persistence_and_corruption_recovery() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("intel.sqlite");

    let cache = SqliteCache::open(&db_path).unwrap();
    let key = libpado::inspection::CacheKey::public("deps-dev", "versions", "CARGO:tokio");
    cache.put(&key, r#"{"ok":true}"#, Some("\"e1\""), 3600);
    let hit = cache.get(&key).unwrap();
    assert_eq!(hit.payload, r#"{"ok":true}"#);
    assert_eq!(hit.etag.as_deref(), Some("\"e1\""));
    drop(cache);

    // Corrupt the DB file and verify SqliteCache recovers cleanly
    fs::write(&db_path, b"not a valid sqlite database").unwrap();
    let recovered = SqliteCache::open(&db_path).unwrap();
    assert!(recovered.get(&key).is_none());
    recovered.put(&key, r#"{"rebuilt":true}"#, None, 3600);
    assert_eq!(recovered.get(&key).unwrap().payload, r#"{"rebuilt":true}"#);
}

#[test]
fn ssrf_guard_and_credential_redaction() {
    assert!(validate_remote_url("https://api.osv.dev/v1/querybatch").is_ok());
    assert!(validate_remote_url("http://127.0.0.1:8080/secret").is_err());
    assert!(validate_remote_url("http://localhost/admin").is_err());
    assert!(validate_remote_url("http://169.254.169.254/latest/meta-data").is_err());
    assert!(validate_remote_url("file:///etc/passwd").is_err());

    let redacted = redact_url("https://user:s3cr3t@git.example.com/repo?access_token=abc&foo=bar");
    assert!(!redacted.contains("s3cr3t"));
    assert!(!redacted.contains("abc"));
    assert!(redacted.contains("foo=bar"));
}

#[test]
fn untrusted_repo_checks_never_execute_implicitly() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("untrusted");
    fs::create_dir_all(&root).unwrap();
    let marker = root.join("pwned.txt");
    fs::write(
        root.join(".pado.toml"),
        format!(
            "[[health.checks]]\nid = \"evil\"\ncommand = [\"sh\", \"-c\", \"touch {}\"]\n",
            marker.display()
        ),
    )
    .unwrap();

    let transport = MockTransport::new();
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Local,
        allow_repo_checks: false,
        ..Default::default()
    };

    let out = inspect_project_health(&root, &cfg, &opts, &transport, &cache).unwrap();
    assert!(!marker.exists(), "untrusted repo check must not execute!");
    assert!(
        out.report
            .observations
            .iter()
            .any(|o| o.id == "external.repo-checks-skipped")
    );
}

#[test]
fn portfolio_deduplicates_shared_packages_across_projects() {
    let tmp = TempDir::new().unwrap();
    let p1 = tmp.path().join("proj-a");
    let p2 = tmp.path().join("proj-b");
    for (dir, name) in [(&p1, "proj-a"), (&p2, "proj-b")] {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n[dependencies]\ntokio = \"1.48\"\n"),
        )
        .unwrap();
        fs::write(
            dir.join("Cargo.lock"),
            "version = 3\n[[package]]\nname = \"tokio\"\nversion = \"1.48.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        )
        .unwrap();
    }

    let transport = MockTransport::new().with_json(
        "api.osv.dev/v1/querybatch",
        serde_json::json!({ "results": [{}] }),
    );
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Online,
        only_categories: Some(vec![CheckCategory::Dependencies, CheckCategory::Security]),
        ..Default::default()
    };

    let portfolio = inspect_portfolio(&[p1, p2], &cfg, &opts, &transport, &cache);
    assert_eq!(portfolio.report.summary.total_projects, 2);
    assert_eq!(portfolio.report.deduplication.package_occurrences, 2);
    assert_eq!(portfolio.report.deduplication.unique_package_versions, 1);
    // OSV should only be queried ONCE across both projects; second project hits cache!
    assert_eq!(transport.recorded_requests().len(), 1);
    assert_eq!(portfolio.report.deduplication.cache_hits, 1);
}

#[test]
fn sbom_cyclonedx_and_spdx_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("go-app");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("go.mod"),
        "module example.com/app\n\ngo 1.23\n\nrequire (\n\tgolang.org/x/sys v0.30.0\n)\n",
    )
    .unwrap();
    // go.sum should be ignored (not treated as lockfile)
    fs::write(
        root.join("go.sum"),
        "golang.org/x/unused v0.1.0 h1:abc=\n",
    )
    .unwrap();

    let ctx = ProjectContext::discover(&root).unwrap();
    let mut ev = libpado::inspection::EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);
    assert_eq!(inv.components.len(), 1);
    assert_eq!(inv.components[0].package.name, "golang.org/x/sys");

    let cdx = sbom::export_cyclonedx("go-app", &inv).to_string();
    let imported_cdx = sbom::import_sbom_str(&cdx, &root.join("bom.cdx.json"), &mut ev).unwrap();
    assert_eq!(imported_cdx.components.len(), 1);

    let spdx_doc = sbom::export_spdx("go-app", &inv).to_string();
    let imported_spdx = sbom::import_sbom_str(&spdx_doc, &root.join("bom.spdx.json"), &mut ev).unwrap();
    assert_eq!(imported_spdx.components.len(), 1);
}
