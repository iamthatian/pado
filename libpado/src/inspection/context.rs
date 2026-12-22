//! Extensible ecosystem identifiers, project context, and project selection.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::project::{
    DetectionResult, DetectorRegistry, ProjectRoots, ProjectType, RootEntries, WorkspaceLayout,
    inspect_workspace, resolve_roots,
};
use crate::vcs::Vcs;

/// Open, extensible ecosystem identifier (normalized lowercase slug).
///
/// Unlike the closed [`ProjectType`] enum, `EcosystemId` can represent any
/// built-in, lockfile-specific, or custom ecosystem (e.g. `"cargo"`, `"npm"`,
/// `"pnpm"`, `"yarn"`, `"bun"`, `"pypi"`, `"go"`, `"swift"`, `"maven"`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EcosystemId(String);

impl EcosystemId {
    pub const CARGO: &'static str = "cargo";
    pub const NPM: &'static str = "npm";
    pub const PNPM: &'static str = "pnpm";
    pub const YARN: &'static str = "yarn";
    pub const BUN: &'static str = "bun";
    pub const PYPI: &'static str = "pypi";
    pub const GO: &'static str = "go";
    pub const SWIFT: &'static str = "swift";
    pub const MAVEN: &'static str = "maven";
    pub const GRADLE: &'static str = "gradle";
    pub const NUGET: &'static str = "nuget";
    pub const RUBYGEMS: &'static str = "rubygems";
    pub const PACKAGIST: &'static str = "packagist";
    pub const PUB: &'static str = "pub";
    pub const HEX: &'static str = "hex";
    pub const COCOAPODS: &'static str = "cocoapods";
    pub const DENO: &'static str = "deno";
    pub const CONAN: &'static str = "conan";
    pub const VCPKG: &'static str = "vcpkg";
    pub const CONDA: &'static str = "conda";
    pub const BAZEL: &'static str = "bazel";
    pub const ZIG: &'static str = "zig";
    pub const KUBERNETES: &'static str = "kubernetes";
    pub const KUSTOMIZE: &'static str = "kustomize";
    pub const GITLAB_CI: &'static str = "gitlab-ci";
    pub const ANSIBLE: &'static str = "ansible";
    pub const DEVBOX: &'static str = "devbox";
    pub const DOCKER: &'static str = "docker";
    pub const GITHUB_ACTIONS: &'static str = "github-actions";
    pub const GIT: &'static str = "git";
    pub const UNKNOWN: &'static str = "unknown";

    pub fn new(id: impl AsRef<str>) -> Self {
        Self(id.as_ref().trim().to_ascii_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Maps an ecosystem ID to its PURL type (`pkg:<type>/...`).
    pub fn purl_type(&self) -> &str {
        match self.0.as_str() {
            "cargo" | "rust" => "cargo",
            "npm" | "pnpm" | "yarn" | "bun" | "node" | "javascript" | "typescript" => "npm",
            "pypi" | "python" | "uv" | "poetry" | "pip" => "pypi",
            "go" | "golang" => "golang",
            "swift" => "swift",
            "maven" | "gradle" | "java" => "maven",
            "nuget" | "dotnet" => "nuget",
            "rubygems" | "ruby" => "gem",
            "packagist" | "php" | "composer" => "composer",
            "pub" | "dart" | "flutter" => "pub",
            "hex" | "elixir" | "erlang" | "gleam" => "hex",
            "cocoapods" => "cocoapods",
            "deno" => "deno",
            "conan" => "conan",
            "vcpkg" => "vcpkg",
            "conda" | "pixi" => "conda",
            "github-actions" | "gha" => "github",
            "gitlab-ci" | "gitlab" => "gitlab",
            "docker" | "oci" | "container" | "kubernetes" | "k8s" => "oci",
            "git" | "git-submodule" | "bazel" | "zig" | "kustomize" | "ansible" | "devbox" => {
                "generic"
            }
            other => other,
        }
    }

    /// Maps an ecosystem ID to its deps.dev v3 system name, if supported.
    pub fn deps_dev_system(&self) -> Option<&'static str> {
        match self.purl_type() {
            "cargo" => Some("CARGO"),
            "npm" => Some("NPM"),
            "pypi" => Some("PYPI"),
            "golang" => Some("GO"),
            "maven" => Some("MAVEN"),
            "nuget" => Some("NUGET"),
            "gem" => Some("RUBYGEMS"),
            _ => None,
        }
    }

    /// Maps an ecosystem ID to its OSV ecosystem string, if standardized.
    pub fn osv_ecosystem(&self) -> Option<&'static str> {
        match self.purl_type() {
            "cargo" => Some("crates.io"),
            "npm" => Some("npm"),
            "pypi" => Some("PyPI"),
            "golang" => Some("Go"),
            "maven" => Some("Maven"),
            "nuget" => Some("NuGet"),
            "gem" => Some("RubyGems"),
            "composer" => Some("Packagist"),
            "pub" => Some("Pub"),
            "hex" => Some("Hex"),
            "swift" => Some("SwiftURL"),
            "github" if matches!(self.0.as_str(), "github-actions" | "gha") => {
                Some("GitHub Actions")
            }
            _ => None,
        }
    }
}

impl fmt::Display for EcosystemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for EcosystemId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for EcosystemId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<ProjectType> for EcosystemId {
    fn from(pt: ProjectType) -> Self {
        match pt {
            ProjectType::Rust => Self::new(Self::CARGO),
            ProjectType::Node => Self::new(Self::NPM),
            ProjectType::Python => Self::new(Self::PYPI),
            ProjectType::Go => Self::new(Self::GO),
            ProjectType::Swift => Self::new(Self::SWIFT),
            ProjectType::Java => Self::new(Self::MAVEN),
            ProjectType::Dotnet => Self::new(Self::NUGET),
            ProjectType::Ruby => Self::new(Self::RUBYGEMS),
            ProjectType::PHP => Self::new(Self::PACKAGIST),
            ProjectType::Dart => Self::new(Self::PUB),
            ProjectType::Elixir => Self::new(Self::HEX),
            other => Self::new(other.as_str()),
        }
    }
}

/// Consistent project context shared across extractors, toolchains, and policy evaluation.
#[derive(Debug, Clone)]
pub struct ProjectContext {
    pub name: String,
    pub root: PathBuf,
    pub roots: ProjectRoots,
    pub workspace: Option<WorkspaceLayout>,
    pub entries: RootEntries,
    pub ecosystems: Vec<EcosystemId>,
    pub vcs: Option<Vcs>,
    pub detection: DetectionResult,
}

impl ProjectContext {
    /// Builds a [`ProjectContext`] for `root` using the authoritative [`DetectorRegistry`].
    pub fn discover(root: &Path) -> std::io::Result<Self> {
        let entries = RootEntries::scan(root)?;
        let roots = resolve_roots(root).unwrap_or_else(|_| ProjectRoots {
            package_root: Some(root.to_path_buf()),
            workspace_root: None,
            repo_root: None,
            workspace_kind: None,
        });
        let workspace = inspect_workspace(root);
        let detection = DetectorRegistry::builtin().detect_from_entries(root, &entries);
        let vcs = detection.vcs;

        let mut ecosystems: Vec<EcosystemId> = Vec::new();
        fn push_unique(ecosystems: &mut Vec<EcosystemId>, eco: EcosystemId) {
            if !ecosystems.contains(&eco) {
                ecosystems.push(eco);
            }
        }

        // Derive canonical EcosystemIds from the authoritative DetectorRegistry result
        let mut raw_ids: Vec<&str> = Vec::new();
        for id in detection
            .ecosystems
            .iter()
            .chain(&detection.build_systems)
            .chain(&detection.infrastructure)
        {
            raw_ids.push(id.as_str());
        }

        let has_specific_js = raw_ids
            .iter()
            .any(|id| matches!(*id, "pnpm" | "yarn" | "bun"))
            || entries.contains("pnpm-lock.yaml")
            || entries.contains("pnpm-workspace.yaml")
            || entries.contains("yarn.lock")
            || entries.contains("bun.lock")
            || entries.contains("bun.lockb");

        for id in raw_ids {
            if matches!(id, "git" | "unknown") {
                continue;
            }
            let eco = map_detector_id_to_ecosystem(id);
            if eco.as_str() == EcosystemId::NPM && has_specific_js {
                continue;
            }
            push_unique(&mut ecosystems, eco);
        }

        // Also include ecosystems recognized by any built-in inventory extractor whose
        // lockfile/manifest is present (e.g. standalone lockfiles without a manifest).
        let temp_ctx_name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        let mut ctx = Self {
            name: temp_ctx_name,
            root: root.to_path_buf(),
            roots,
            workspace,
            entries,
            ecosystems,
            vcs,
            detection,
        };

        for ext in crate::inspection::inventory::builtin_extractors() {
            if ext.supports(&ctx) != crate::inspection::inventory::SupportLevel::None {
                for &eco_slug in ext.descriptor().ecosystems {
                    if eco_slug == EcosystemId::NPM && has_specific_js {
                        continue;
                    }
                    if matches!(eco_slug, "pnpm" | "yarn" | "bun") {
                        // Only add the JS manager whose lockfile/workspace actually exists
                        let present = match eco_slug {
                            "pnpm" => {
                                ctx.entries.contains("pnpm-lock.yaml")
                                    || ctx.entries.contains("pnpm-workspace.yaml")
                            }
                            "yarn" => ctx.entries.contains("yarn.lock"),
                            "bun" => {
                                ctx.entries.contains("bun.lock")
                                    || ctx.entries.contains("bun.lockb")
                            }
                            _ => false,
                        };
                        if !present {
                            continue;
                        }
                    }
                    push_unique(&mut ctx.ecosystems, EcosystemId::new(eco_slug));
                }
            }
        }

        Ok(ctx)
    }

    pub fn has_ecosystem(&self, id: &str) -> bool {
        let needle = EcosystemId::new(id);
        self.ecosystems
            .iter()
            .any(|e| e == &needle || e.purl_type() == needle.purl_type())
    }
}

fn map_detector_id_to_ecosystem(id: &str) -> EcosystemId {
    match id {
        "rust" | "cargo" => EcosystemId::new(EcosystemId::CARGO),
        "node" | "nodejs" | "npm" | "javascript" | "typescript" => {
            EcosystemId::new(EcosystemId::NPM)
        }
        "pnpm" => EcosystemId::new(EcosystemId::PNPM),
        "yarn" => EcosystemId::new(EcosystemId::YARN),
        "bun" | "bun-lock" => EcosystemId::new(EcosystemId::BUN),
        "python" | "pypi" | "uv" | "poetry" | "pip" | "pipenv" | "conda" | "pixi" => {
            EcosystemId::new(EcosystemId::PYPI)
        }
        "deno" => EcosystemId::new(EcosystemId::DENO),
        "go" | "golang" => EcosystemId::new(EcosystemId::GO),
        "swift" | "swiftpm" => EcosystemId::new(EcosystemId::SWIFT),
        "cocoapods" => EcosystemId::new(EcosystemId::COCOAPODS),
        "dotnet" | "nuget" | "csharp" | "fsharp" => EcosystemId::new(EcosystemId::NUGET),
        "maven" | "java" => EcosystemId::new(EcosystemId::MAVEN),
        "gradle" => EcosystemId::new(EcosystemId::GRADLE),
        "ruby" | "bundler" | "rubygems" => EcosystemId::new(EcosystemId::RUBYGEMS),
        "php" | "composer" | "packagist" => EcosystemId::new(EcosystemId::PACKAGIST),
        "dart" | "flutter" | "pub" => EcosystemId::new(EcosystemId::PUB),
        "elixir" | "erlang" | "gleam" | "mix" | "rebar" | "hex" => {
            EcosystemId::new(EcosystemId::HEX)
        }
        "docker" | "container" | "docker-compose" | "devcontainer" => {
            EcosystemId::new(EcosystemId::DOCKER)
        }
        "github-actions" => EcosystemId::new(EcosystemId::GITHUB_ACTIONS),
        other => EcosystemId::new(other),
    }
}

/// Selector for choosing which projects to inspect (single project, workspace, or portfolio).
#[derive(Debug, Clone, Default)]
pub struct ProjectSelector {
    pub path: Option<PathBuf>,
    pub workspace: bool,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
}
