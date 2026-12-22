#![cfg(feature = "full")]

use libpado::inspection::{
    CheckCategory, ComponentKind, EcosystemId, EvidenceStore, HealthConfig, HttpRequest,
    HttpResponse, HttpTransport, InMemoryCache, InspectionOptions, InventoryCompleteness,
    NetworkMode, PackageSource, ProjectContext, TransportError, builtin_extractors,
    extract_project_inventory, inspect_project_health,
};
use std::collections::BTreeMap;
use std::fs;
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
        Err(TransportError::HttpStatus {
            status: 404,
            message: format!("mock 404 for {}", req.url),
        })
    }
}

#[test]
fn test_builtin_extractor_count_includes_p0_families() {
    let ids: Vec<&str> = builtin_extractors()
        .into_iter()
        .map(|e| e.descriptor().id)
        .collect();
    assert!(
        ids.len() >= 35,
        "expected >=35 native extractors, got {}",
        ids.len()
    );
    for expected in [
        "conda-native",
        "pixi-native",
        "bazel-native",
        "zig-native",
        "paket-native",
        "kubernetes-native",
        "kustomize-native",
        "gitlab-ci-native",
        "ansible-galaxy-native",
        "devbox-native",
    ] {
        assert!(ids.contains(&expected), "missing extractor '{expected}'");
    }
}

#[test]
fn test_conda_and_pixi_share_conda_ecosystem_model() {
    let mut ev = EvidenceStore::new();

    // Conda environment.yml + conda-lock.yml
    let conda_dir = TempDir::new().unwrap();
    fs::write(
        conda_dir.path().join("environment.yml"),
        r#"name: sci
channels:
  - conda-forge
dependencies:
  - python=3.11
  - numpy>=1.24
  - pip:
      - httpx>=0.27
"#,
    )
    .unwrap();
    fs::write(
        conda_dir.path().join("conda-lock.yml"),
        r#"version: 1
package:
  - name: python
    version: 3.11.8
    manager: conda
    url: https://conda.anaconda.org/conda-forge/linux-64/python-3.11.8-hab00c5b_0_cpython.conda
    hash:
      sha256: abc123
  - name: httpx
    version: 0.27.0
    manager: pip
    url: https://files.pythonhosted.org/packages/httpx-0.27.0-py3-none-any.whl
"#,
    )
    .unwrap();
    let ctx = ProjectContext::discover(conda_dir.path()).unwrap();
    let inv = extract_project_inventory(&ctx, &mut ev);
    assert_eq!(inv.completeness, InventoryCompleteness::Resolved);
    assert!(inv.components.iter().any(|c| {
        c.package.ecosystem == EcosystemId::new(EcosystemId::CONDA)
            && c.package.name == "python"
            && c.package.version.as_deref() == Some("3.11.8")
            && c.package.source.is_public_registry()
    }));
    assert!(inv.components.iter().any(|c| {
        c.package.ecosystem == EcosystemId::new(EcosystemId::PYPI)
            && c.package.name == "httpx"
            && c.package.version.as_deref() == Some("0.27.0")
    }));

    // Pixi pixi.toml + pixi.lock
    let pixi_dir = TempDir::new().unwrap();
    fs::write(
        pixi_dir.path().join("pixi.toml"),
        r#"[project]
name = "demo"
channels = ["conda-forge"]
platforms = ["osx-arm64"]

[dependencies]
python = ">=3.11"

[pypi-dependencies]
rich = ">=13.0"
"#,
    )
    .unwrap();
    fs::write(
        pixi_dir.path().join("pixi.lock"),
        r#"version: 6
packages:
  - conda: https://conda.anaconda.org/conda-forge/osx-arm64/python-3.12.2-h8f8b54e_0_cpython.conda
    sha256: deadbeef
  - pypi: https://files.pythonhosted.org/packages/rich-13.7.1-py3-none-any.whl
"#,
    )
    .unwrap();
    let pctx = ProjectContext::discover(pixi_dir.path()).unwrap();
    let pinv = extract_project_inventory(&pctx, &mut ev);
    assert_eq!(pinv.completeness, InventoryCompleteness::Resolved);
    assert!(pinv.components.iter().any(|c| {
        c.package.ecosystem == EcosystemId::new(EcosystemId::CONDA)
            && c.package.name == "python"
            && c.package.version.as_deref() == Some("3.12.2")
            && c.direct
    }));
    assert!(pinv.components.iter().any(|c| {
        c.package.ecosystem == EcosystemId::new(EcosystemId::PYPI)
            && c.package.name == "rich"
            && c.package.version.as_deref() == Some("13.7.1")
            && c.direct
    }));
}

#[test]
fn test_zig_bazel_and_paket_extractors() {
    let mut ev = EvidenceStore::new();

    // Zig build.zig.zon
    let zig_dir = TempDir::new().unwrap();
    fs::write(
        zig_dir.path().join("build.zig.zon"),
        r#".{
    .name = .demo,
    .version = "0.1.0",
    .dependencies = .{
        .zap = .{
            .url = "https://github.com/zigzap/zap/archive/v0.7.0.tar.gz",
            .hash = "1220abcdef",
        },
        .local_lib = .{
            .path = "../local_lib",
        },
    },
}
"#,
    )
    .unwrap();
    let zctx = ProjectContext::discover(zig_dir.path()).unwrap();
    let zinv = extract_project_inventory(&zctx, &mut ev);
    assert_eq!(zinv.completeness, InventoryCompleteness::Resolved);
    assert!(zinv.components.iter().any(|c| {
        c.package.name == "zap"
            && c.checksum.as_deref() == Some("1220abcdef")
            && c.package.version.as_deref() == Some("0.7.0")
    }));
    assert!(zinv.components.iter().any(|c| {
        c.package.name == "local_lib" && matches!(c.package.source, PackageSource::LocalPath { .. })
    }));

    // Bazel MODULE.bazel + MODULE.bazel.lock (v7 registryFileHashes)
    let bazel_dir = TempDir::new().unwrap();
    fs::write(
        bazel_dir.path().join("MODULE.bazel"),
        r#"module(name = "demo")
bazel_dep(name = "rules_rust", version = "0.49.0")
bazel_dep(name = "buildifier_prebuilt", version = "6.4.0", dev_dependency = True)
"#,
    )
    .unwrap();
    fs::write(
        bazel_dir.path().join("MODULE.bazel.lock"),
        r#"{
  "lockFileVersion": 11,
  "registryFileHashes": {
    "https://bcr.bazel.build/modules/rules_rust/0.49.0/MODULE.bazel": "hash1"
  }
}"#,
    )
    .unwrap();
    let bctx = ProjectContext::discover(bazel_dir.path()).unwrap();
    let binv = extract_project_inventory(&bctx, &mut ev);
    assert_eq!(binv.completeness, InventoryCompleteness::Resolved);
    assert_eq!(binv.declarations.len(), 2);
    assert!(binv.components.iter().any(|c| {
        c.package.name == "rules_rust" && c.package.version.as_deref() == Some("0.49.0") && c.direct
    }));

    // Paket paket.dependencies + paket.lock (private feed must stay non-public)
    let paket_dir = TempDir::new().unwrap();
    fs::write(
        paket_dir.path().join("paket.dependencies"),
        "source https://pkgs.internal.acme/nuget\n\nnuget Newtonsoft.Json >= 13.0\n",
    )
    .unwrap();
    fs::write(
        paket_dir.path().join("paket.lock"),
        "NUGET\n  remote: https://pkgs.internal.acme/nuget\n    Newtonsoft.Json (13.0.3)\n      System.Runtime (4.3.0)\n",
    )
    .unwrap();
    let pkctx = ProjectContext::discover(paket_dir.path()).unwrap();
    let pkinv = extract_project_inventory(&pkctx, &mut ev);
    assert_eq!(pkinv.completeness, InventoryCompleteness::Resolved);
    let nj = pkinv
        .components
        .iter()
        .find(|c| c.package.name == "Newtonsoft.Json")
        .unwrap();
    assert_eq!(nj.package.ecosystem, EcosystemId::new(EcosystemId::NUGET));
    assert!(!nj.package.source.is_public_registry());
}

#[test]
fn test_k8s_kustomize_gitlab_ci_ansible_and_devbox() {
    let mut ev = EvidenceStore::new();

    // Kubernetes structurally validated manifest + ignores unrelated YAML
    let k8s_dir = TempDir::new().unwrap();
    fs::create_dir_all(k8s_dir.path().join("k8s")).unwrap();
    fs::write(
        k8s_dir.path().join("random.yaml"),
        "foo: bar\nlist:\n  - one\n",
    )
    .unwrap();
    fs::write(
        k8s_dir.path().join("k8s/deployment.yaml"),
        r#"apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  template:
    spec:
      containers:
        - name: app
          image: ghcr.io/acme/web:1.2.3
"#,
    )
    .unwrap();
    let kctx = ProjectContext::discover(k8s_dir.path()).unwrap();
    let kinv = extract_project_inventory(&kctx, &mut ev);
    assert!(kinv.components.iter().any(|c| {
        c.package.kind == ComponentKind::ContainerImage && c.package.name == "ghcr.io/acme/web"
    }));
    assert!(kinv.declarations.iter().any(|d| {
        d.package.name == "Deployment" && d.requirement.as_deref() == Some("apps/v1")
    }));

    // Kustomize
    let kust_dir = TempDir::new().unwrap();
    fs::write(
        kust_dir.path().join("kustomization.yaml"),
        r#"resources:
  - https://github.com/org/repo//base?ref=v1.0.0
images:
  - name: app
    newName: ghcr.io/acme/app
    newTag: 2.0.0
helmCharts:
  - name: ingress-nginx
    repo: https://kubernetes.github.io/ingress-nginx
    version: 4.10.0
"#,
    )
    .unwrap();
    let kust_ctx = ProjectContext::discover(kust_dir.path()).unwrap();
    let kust_inv = extract_project_inventory(&kust_ctx, &mut ev);
    assert!(
        kust_inv
            .components
            .iter()
            .any(|c| c.package.kind == ComponentKind::GitRepository)
    );
    assert!(
        kust_inv
            .components
            .iter()
            .any(|c| c.package.kind == ComponentKind::ContainerImage
                && c.package.name == "ghcr.io/acme/app")
    );
    assert!(
        kust_inv.declarations.iter().any(
            |d| d.package.kind == ComponentKind::HelmChart && d.package.name == "ingress-nginx"
        )
    );

    // GitLab CI
    let gl_dir = TempDir::new().unwrap();
    fs::write(
        gl_dir.path().join(".gitlab-ci.yml"),
        r#"include:
  - project: 'acme/ci-templates'
    ref: main
    file: '/build.yml'
  - component: gitlab.com/acme/scan/sast@1.0.0
default:
  image: rust:1.83
test:
  services:
    - name: postgres:16
"#,
    )
    .unwrap();
    let gl_ctx = ProjectContext::discover(gl_dir.path()).unwrap();
    let gl_inv = extract_project_inventory(&gl_ctx, &mut ev);
    assert!(gl_inv.components.iter().any(
        |c| c.package.kind == ComponentKind::CiAction && c.package.name == "acme/ci-templates"
    ));
    assert!(
        gl_inv
            .components
            .iter()
            .any(|c| c.package.kind == ComponentKind::ContainerImage && c.package.name == "rust")
    );
    assert!(
        gl_inv.components.iter().any(
            |c| c.package.kind == ComponentKind::ContainerImage && c.package.name == "postgres"
        )
    );

    // Ansible Galaxy
    let ans_dir = TempDir::new().unwrap();
    fs::write(
        ans_dir.path().join("requirements.yml"),
        r#"collections:
  - name: community.general
    version: 9.0.0
roles:
  - name: geerlingguy.docker
    src: https://github.com/geerlingguy/ansible-role-docker.git
    type: git
    version: 7.4.0
"#,
    )
    .unwrap();
    let ans_ctx = ProjectContext::discover(ans_dir.path()).unwrap();
    let ans_inv = extract_project_inventory(&ans_ctx, &mut ev);
    assert_eq!(ans_inv.declarations.len(), 2);

    // Devbox
    let db_dir = TempDir::new().unwrap();
    fs::write(
        db_dir.path().join("devbox.json"),
        r#"{"packages":["ripgrep@14.1.0"]}"#,
    )
    .unwrap();
    fs::write(
        db_dir.path().join("devbox.lock"),
        r#"{"lockfile_version":"1","packages":{"ripgrep@14.1.0":{"version":"14.1.0","systems":{"aarch64-darwin":{"store_path":"/nix/store/abc-ripgrep-14.1.0"}}}}}"#,
    )
    .unwrap();
    let db_ctx = ProjectContext::discover(db_dir.path()).unwrap();
    let db_inv = extract_project_inventory(&db_ctx, &mut ev);
    assert_eq!(db_inv.completeness, InventoryCompleteness::Resolved);
    assert!(
        db_inv
            .components
            .iter()
            .any(|c| c.package.name == "ripgrep" && c.checksum.is_some())
    );
}

#[test]
fn test_python_private_index_provenance_never_assumes_public_pypi() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pyproject.toml"),
        r#"[project]
name = "corp-app"
dependencies = ["internal-sdk>=1.0"]

[[tool.uv.index]]
url = "https://pypi.internal.acme.com/simple"
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("uv.lock"),
        r#"version = 1
[[package]]
name = "internal-sdk"
version = "1.2.3"
"#,
    )
    .unwrap();
    let ctx = ProjectContext::discover(dir.path()).unwrap();
    let mut ev = EvidenceStore::new();
    let inv = extract_project_inventory(&ctx, &mut ev);
    let comp = inv
        .components
        .iter()
        .find(|c| c.package.name == "internal-sdk")
        .unwrap();
    assert!(
        !comp.package.source.is_public_registry(),
        "Python packages in a project with a custom index must not default to public PyPI"
    );
}

#[test]
fn test_transitive_license_enrichment_runs_in_engine() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\ndirect-dep = \"1.0\"\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Cargo.lock"),
        r#"version = 3
[[package]]
name = "app"
version = "0.1.0"
dependencies = ["direct-dep 1.0.0"]

[[package]]
name = "direct-dep"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["trans-dep 2.0.0"]

[[package]]
name = "trans-dep"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    )
    .unwrap();

    let mut responses = BTreeMap::new();
    responses.insert(
        "https://api.deps.dev/v3/systems/CARGO/packages/direct-dep/versions/1.0.0".to_string(),
        r#"{"licenses":["MIT"],"isDeprecated":false}"#.to_string(),
    );
    responses.insert(
        "https://api.deps.dev/v3/systems/CARGO/packages/trans-dep/versions/2.0.0".to_string(),
        r#"{"licenses":["GPL-3.0-only"],"isDeprecated":false}"#.to_string(),
    );

    let transport = MockTransport { responses };
    let cache = InMemoryCache::new();
    let cfg = HealthConfig::default();
    let opts = InspectionOptions {
        network_mode: NetworkMode::Online,
        only_categories: Some(vec![CheckCategory::Licensing]),
        ..Default::default()
    };

    let out = inspect_project_health(dir.path(), &cfg, &opts, &transport, &cache).unwrap();
    let trans = out
        .inventory
        .components
        .iter()
        .find(|c| c.package.name == "trans-dep")
        .unwrap();
    assert!(
        trans.licenses.iter().any(|l| l == "GPL-3.0-only"),
        "transitive component should receive license metadata from deps.dev"
    );
}
