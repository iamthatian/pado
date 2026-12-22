//! Extensible ecosystem identifiers, project context, and project selection.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::project::{
    ProjectRoots, ProjectType, RootEntries, WorkspaceLayout, detect_project_types_from_entries,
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
            "github-actions" | "gha" => "github",
            "docker" | "oci" | "container" => "oci",
            "git" | "git-submodule" => "generic",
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
}

impl ProjectContext {
    /// Builds a [`ProjectContext`] for `root` using fast filesystem-marker inspection only.
    pub fn discover(root: &Path) -> std::io::Result<Self> {
        let entries = RootEntries::scan(root)?;
        let roots = resolve_roots(root).unwrap_or_else(|_| ProjectRoots {
            package_root: Some(root.to_path_buf()),
            workspace_root: None,
            repo_root: None,
            workspace_kind: None,
        });
        let workspace = inspect_workspace(root);
        let vcs = crate::vcs::detect_from_entries(&entries);

        let mut ecosystems: Vec<EcosystemId> = Vec::new();
        fn push_unique(ecosystems: &mut Vec<EcosystemId>, eco: EcosystemId) {
            if !ecosystems.contains(&eco) {
                ecosystems.push(eco);
            }
        }

        // Refine JS ecosystems by lockfile presence
        if entries.contains("Cargo.toml") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::CARGO));
        }
        if entries.contains("pnpm-lock.yaml") || entries.contains("pnpm-workspace.yaml") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::PNPM));
        }
        if entries.contains("yarn.lock") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::YARN));
        }
        if entries.contains("bun.lock") || entries.contains("bun.lockb") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::BUN));
        }
        if entries.contains("package.json")
            && !ecosystems
                .iter()
                .any(|e| matches!(e.as_str(), "pnpm" | "yarn" | "bun"))
        {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::NPM));
        }
        if entries.contains("pyproject.toml")
            || entries.contains("uv.lock")
            || entries.contains("poetry.lock")
            || entries.contains("Pipfile.lock")
            || entries.contains("pylock.toml")
            || entries.contains("pixi.toml")
            || entries.contains("environment.yml")
            || entries.contains("environment.yaml")
            || entries.contains("requirements.txt")
        {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::PYPI));
        }
        if entries.contains("deno.json")
            || entries.contains("deno.jsonc")
            || entries.contains("deno.lock")
        {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::DENO));
        }
        if entries.contains("go.mod") || entries.contains("go.work") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::GO));
        }
        if entries.contains("Package.swift") || entries.contains("Package.resolved") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::SWIFT));
        }
        if entries.contains("Podfile.lock") || entries.contains("Podfile") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::COCOAPODS));
        }
        if entries.contains("packages.lock.json")
            || entries.contains("project.assets.json")
            || entries.contains("Directory.Packages.props")
        {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::NUGET));
        }
        if entries.contains("pom.xml") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::MAVEN));
        }
        if entries.contains("gradle.lockfile") || entries.contains("libs.versions.toml") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::GRADLE));
        }
        if entries.contains("Gemfile.lock") || entries.contains("Gemfile") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::RUBYGEMS));
        }
        if entries.contains("composer.lock") || entries.contains("composer.json") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::PACKAGIST));
        }
        if entries.contains("pubspec.lock") || entries.contains("pubspec.yaml") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::PUB));
        }
        if entries.contains("mix.lock")
            || entries.contains("mix.exs")
            || entries.contains("rebar.lock")
            || entries.contains("rebar.config")
            || entries.contains("gleam.toml")
            || entries.contains("manifest.toml")
        {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::HEX));
        }
        if entries.contains("vcpkg.json") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::VCPKG));
        }
        if entries.contains("conan.lock") || entries.contains("conanfile.txt") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::CONAN));
        }
        if entries.contains("Dockerfile")
            || entries.contains("Containerfile")
            || entries.contains("compose.yaml")
            || entries.contains("compose.yml")
            || entries.contains("docker-compose.yml")
            || entries.contains("docker-compose.yaml")
        {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::DOCKER));
        }
        if entries.contains(".gitmodules") {
            push_unique(&mut ecosystems, EcosystemId::new(EcosystemId::GIT));
        }

        // Fall back to libpado's project type detection for all remaining ecosystems
        for pt in detect_project_types_from_entries(root, &entries) {
            if matches!(pt, ProjectType::Unknown | ProjectType::Git) {
                continue;
            }
            let eco = EcosystemId::from(pt);
            if eco.as_str() == EcosystemId::NPM
                && ecosystems
                    .iter()
                    .any(|e| matches!(e.as_str(), "pnpm" | "yarn" | "bun"))
            {
                continue;
            }
            push_unique(&mut ecosystems, eco);
        }

        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        Ok(Self {
            name,
            root: root.to_path_buf(),
            roots,
            workspace,
            entries,
            ecosystems,
            vcs,
        })
    }

    pub fn has_ecosystem(&self, id: &str) -> bool {
        let needle = EcosystemId::new(id);
        self.ecosystems.iter().any(|e| e == &needle || e.purl_type() == needle.purl_type())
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
