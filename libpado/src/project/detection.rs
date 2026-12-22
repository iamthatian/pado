//! Project root detection, ecosystem identification, and workspace classification.

use super::discovery::discover_subprojects;
use super::markers::{PROJECT_EXTENSIONS, PROJECT_FILES, PROJECT_SUBPATHS};
use crate::error::PadoError;
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

/// Lightweight snapshot of top-level entries in a project root directory.
///
/// Tracks entry names alongside file vs. directory classification in a single `read_dir`
/// pass so multiple detectors (project boundaries, ecosystems, build systems, workspaces,
/// health checks) avoid redundant directory scans or per-marker `stat` calls.
#[derive(Debug, Clone, Default)]
pub struct RootEntries {
    names: HashSet<String>,
    files: HashSet<String>,
    dirs: HashSet<String>,
}

impl RootEntries {
    /// Scans the immediate entries of `root` in a single `read_dir` pass.
    ///
    /// Preserves `Path::exists()` symlink semantics: broken symlinks are excluded
    /// while non-symlink entries avoid extra `stat` calls.
    pub fn scan(root: &Path) -> io::Result<Self> {
        let mut names = HashSet::new();
        let mut files = HashSet::new();
        let mut dirs = HashSet::new();
        for entry in root.read_dir()? {
            let Ok(entry) = entry else {
                continue;
            };
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            let is_dir = match entry.file_type() {
                Ok(ft) if ft.is_symlink() => match std::fs::metadata(entry.path()) {
                    Ok(meta) => meta.is_dir(),
                    Err(_) => continue,
                },
                Ok(ft) => ft.is_dir(),
                Err(_) => match std::fs::metadata(entry.path()) {
                    Ok(meta) => meta.is_dir(),
                    Err(_) => continue,
                },
            };
            let owned = name.to_string();
            if is_dir {
                dirs.insert(owned.clone());
            } else {
                files.insert(owned.clone());
            }
            names.insert(owned);
        }
        Ok(Self { names, files, dirs })
    }

    #[inline]
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    #[inline]
    pub fn contains_file(&self, name: &str) -> bool {
        self.files.contains(name)
    }

    #[inline]
    pub fn contains_dir(&self, name: &str) -> bool {
        self.dirs.contains(name)
    }

    #[inline]
    pub fn contains_any(&self, candidates: &[&str]) -> bool {
        candidates.iter().any(|name| self.names.contains(*name))
    }

    #[inline]
    pub fn has_extension(&self, ext: &str) -> bool {
        self.names.iter().any(|name| name.ends_with(ext))
    }

    #[inline]
    pub fn has_any_extension(&self, exts: &[&str]) -> bool {
        self.names
            .iter()
            .any(|name| exts.iter().any(|ext| name.ends_with(ext)))
    }

    /// Iterates over immediate entry names in this root directory.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    /// Iterates over immediate file entry names in this root directory.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    /// Iterates over immediate directory entry names in this root directory.
    pub fn dirs(&self) -> impl Iterator<Item = &str> {
        self.dirs.iter().map(String::as_str)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectType {
    Rust,
    Node,
    Python,
    Go,
    Java,
    Ruby,
    PHP,
    Elixir,
    Scala,
    Swift,
    Dotnet,
    Haskell,
    OCaml,
    Zig,
    Terraform,
    Lua,
    Nix,
    Docker,
    Git,
    C,
    CPP,
    CMake,
    Kotlin,
    Bazel,
    Clojure,
    Dart,
    Elm,
    Julia,
    Crystal,
    R,
    OCamlDune,
    Rails,
    Debian,
    Emacs,
    Unknown,
}

impl ProjectType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectType::Rust => "rust",
            ProjectType::Node => "node",
            ProjectType::Python => "python",
            ProjectType::Go => "go",
            ProjectType::Java => "java",
            ProjectType::Ruby => "ruby",
            ProjectType::PHP => "php",
            ProjectType::Elixir => "elixir",
            ProjectType::Scala => "scala",
            ProjectType::Swift => "swift",
            ProjectType::Dotnet => "dotnet",
            ProjectType::Haskell => "haskell",
            ProjectType::OCaml => "ocaml",
            ProjectType::OCamlDune => "ocaml-dune",
            ProjectType::Zig => "zig",
            ProjectType::Terraform => "terraform",
            ProjectType::Lua => "lua",
            ProjectType::Nix => "nix",
            ProjectType::Docker => "docker",
            ProjectType::Git => "git",
            ProjectType::C => "c",
            ProjectType::CPP => "cpp",
            ProjectType::CMake => "cmake",
            ProjectType::Kotlin => "kotlin",
            ProjectType::Bazel => "bazel",
            ProjectType::Clojure => "clojure",
            ProjectType::Dart => "dart",
            ProjectType::Elm => "elm",
            ProjectType::Julia => "julia",
            ProjectType::Crystal => "crystal",
            ProjectType::R => "r",
            ProjectType::Rails => "rails",
            ProjectType::Debian => "debian",
            ProjectType::Emacs => "emacs",
            ProjectType::Unknown => "unknown",
        }
    }
}

struct ProjectTypeRule {
    project_type: ProjectType,
    any_files: &'static [&'static str],
    all_files: &'static [&'static str],
    any_extensions: &'static [&'static str],
    subpath: Option<(&'static str, &'static str)>,
}

impl ProjectTypeRule {
    const fn files(project_type: ProjectType, any_files: &'static [&'static str]) -> Self {
        Self {
            project_type,
            any_files,
            all_files: &[],
            any_extensions: &[],
            subpath: None,
        }
    }

    const fn files_or_exts(
        project_type: ProjectType,
        any_files: &'static [&'static str],
        any_extensions: &'static [&'static str],
    ) -> Self {
        Self {
            project_type,
            any_files,
            all_files: &[],
            any_extensions,
            subpath: None,
        }
    }

    const fn all_files(project_type: ProjectType, all_files: &'static [&'static str]) -> Self {
        Self {
            project_type,
            any_files: &[],
            all_files,
            any_extensions: &[],
            subpath: None,
        }
    }

    const fn subpath(
        project_type: ProjectType,
        top_entry: &'static str,
        rel_subpath: &'static str,
    ) -> Self {
        Self {
            project_type,
            any_files: &[],
            all_files: &[],
            any_extensions: &[],
            subpath: Some((top_entry, rel_subpath)),
        }
    }

    fn matches(&self, root: &Path, entries: &RootEntries) -> bool {
        if !self.all_files.is_empty() && self.all_files.iter().all(|f| entries.contains(f)) {
            return true;
        }
        if !self.any_files.is_empty() && entries.contains_any(self.any_files) {
            return true;
        }
        if !self.any_extensions.is_empty() && entries.has_any_extension(self.any_extensions) {
            return true;
        }
        if let Some((top_entry, rel_subpath)) = self.subpath
            && entries.contains(top_entry)
            && root.join(rel_subpath).exists()
        {
            return true;
        }
        false
    }
}

/// Declarative project-type detection table in deterministic output order.
static PROJECT_TYPE_RULES: &[ProjectTypeRule] = &[
    ProjectTypeRule::files(ProjectType::Rust, &["Cargo.toml"]),
    ProjectTypeRule::files(
        ProjectType::Node,
        &[
            "package.json",
            "pnpm-workspace.yaml",
            "bun.lock",
            "bun.lockb",
            "deno.json",
            "deno.jsonc",
        ],
    ),
    ProjectTypeRule::files(
        ProjectType::Python,
        &[
            "uv.lock",
            "pyproject.toml",
            "setup.py",
            "requirements.txt",
            "Pipfile",
            "Pipfile.lock",
        ],
    ),
    ProjectTypeRule::files(ProjectType::Go, &["go.mod"]),
    ProjectTypeRule::files(ProjectType::Java, &["pom.xml"]),
    ProjectTypeRule::files(ProjectType::Scala, &["build.sbt"]),
    ProjectTypeRule::subpath(ProjectType::Kotlin, ".bloop", ".bloop/bloop.settings.json"),
    ProjectTypeRule::all_files(ProjectType::Rails, &["Gemfile", "application.yml"]),
    ProjectTypeRule::files(ProjectType::Ruby, &["Gemfile"]),
    ProjectTypeRule::files(ProjectType::PHP, &["composer.json"]),
    ProjectTypeRule::files(ProjectType::Elixir, &["mix.exs"]),
    ProjectTypeRule::files(ProjectType::Swift, &["Package.swift"]),
    ProjectTypeRule::files_or_exts(
        ProjectType::Dotnet,
        &["global.json"],
        &[".csproj", ".sln", ".fsproj", ".vbproj"],
    ),
    ProjectTypeRule::files_or_exts(ProjectType::Haskell, &["stack.yaml"], &[".cabal"]),
    ProjectTypeRule::files(ProjectType::OCaml, &["dune", "dune-project", "opam"]),
    ProjectTypeRule::files(ProjectType::Zig, &["build.zig"]),
    ProjectTypeRule::files_or_exts(ProjectType::Terraform, &[".terraform"], &[".tf"]),
    ProjectTypeRule::files_or_exts(ProjectType::Lua, &[], &[".rockspec"]),
    ProjectTypeRule::files(ProjectType::Nix, &["flake.nix", "default.nix", "shell.nix"]),
    ProjectTypeRule::files(
        ProjectType::Docker,
        &["Dockerfile", "docker-compose.yml", "docker-compose.yaml"],
    ),
    ProjectTypeRule::files(
        ProjectType::Bazel,
        &["MODULE.bazel", "WORKSPACE", "WORKSPACE.bazel"],
    ),
    ProjectTypeRule::files(
        ProjectType::CMake,
        &[
            "CMakeLists.txt",
            "CMakePresets.json",
            "CMakeUserPresets.json",
        ],
    ),
    ProjectTypeRule::files(
        ProjectType::Clojure,
        &["project.clj", "deps.edn", "build.boot"],
    ),
    ProjectTypeRule::files(ProjectType::Dart, &["pubspec.yaml"]),
    ProjectTypeRule::files(ProjectType::Elm, &["elm.json"]),
    ProjectTypeRule::files(ProjectType::Julia, &["Project.toml"]),
    ProjectTypeRule::files(ProjectType::Crystal, &["shard.yml"]),
    ProjectTypeRule::files(ProjectType::R, &["DESCRIPTION"]),
    ProjectTypeRule::subpath(ProjectType::Debian, "debian", "debian/control"),
    ProjectTypeRule::files(
        ProjectType::Emacs,
        &["Cask", "Eask", "Eldev", "Eldev-local"],
    ),
    ProjectTypeRule::files(ProjectType::Git, &[".git"]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum WorkspaceKind {
    Cargo,
    Pnpm,
    NpmYarn,
    Turbo,
    Nx,
    Lerna,
    Rush,
    Go,
    Uv,
    Bazel,
    Gradle,
    GitMonorepo,
    VcsMonorepo,
}

impl WorkspaceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            WorkspaceKind::Cargo => "cargo",
            WorkspaceKind::Pnpm => "pnpm",
            WorkspaceKind::NpmYarn => "npm/yarn",
            WorkspaceKind::Turbo => "turborepo",
            WorkspaceKind::Nx => "nx",
            WorkspaceKind::Lerna => "lerna",
            WorkspaceKind::Rush => "rush",
            WorkspaceKind::Go => "go",
            WorkspaceKind::Uv => "uv",
            WorkspaceKind::Bazel => "bazel",
            WorkspaceKind::Gradle => "gradle",
            WorkspaceKind::GitMonorepo => "git-monorepo",
            WorkspaceKind::VcsMonorepo => "vcs-monorepo",
        }
    }
}

pub fn contains_project_file(dir: &Path) -> io::Result<bool> {
    contains_project_file_with_markers(dir, &[])
}

/// Checks whether `dir` contains any built-in or user-configured project marker without heap allocations.
pub fn contains_project_file_with_markers(
    dir: &Path,
    additional_markers: &[String],
) -> io::Result<bool> {
    let mut has_subpath_custom = false;

    for entry in dir.read_dir()? {
        let entry = entry?;
        let fname = entry.file_name();
        let Some(name) = fname.to_str() else {
            continue;
        };

        if PROJECT_FILES.contains(name) || PROJECT_EXTENSIONS.iter().any(|ext| name.ends_with(ext))
        {
            return Ok(true);
        }

        for marker in additional_markers {
            let trimmed = marker.trim_end_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.contains('/') {
                has_subpath_custom = true;
            } else if trimmed.contains(['*', '?', '[', '{']) {
                if let Ok(glob) = globset::Glob::new(trimmed)
                    && glob.compile_matcher().is_match(name)
                {
                    return Ok(true);
                }
            } else if name == trimmed {
                return Ok(true);
            }
        }
    }

    if PROJECT_SUBPATHS.iter().any(|sub| dir.join(sub).exists()) {
        return Ok(true);
    }

    if has_subpath_custom {
        for marker in additional_markers {
            let trimmed = marker.trim_end_matches('/');
            if trimmed.contains('/') && dir.join(trimmed).exists() {
                return Ok(true);
            }
        }
    }

    Ok(false)
}

pub fn find_project_root(start: &Path) -> Result<PathBuf, PadoError> {
    find_project_root_with_markers(start, &[])
}

/// Walks ancestors of `start` to find the nearest project root, including custom markers.
pub fn find_project_root_with_markers(
    start: &Path,
    additional_markers: &[String],
) -> Result<PathBuf, PadoError> {
    for ancestor in start.ancestors() {
        if contains_project_file_with_markers(ancestor, additional_markers)
            .map_err(PadoError::Io)?
        {
            return Ok(ancestor.to_path_buf());
        }
    }
    Err(PadoError::NoProjectRoot(start.to_path_buf()))
}

/// Walks ancestors of `start` to find the enclosing workspace/monorepo root, falling back to project root.
pub fn find_workspace_root(start: &Path) -> Result<PathBuf, PadoError> {
    find_workspace_root_with_markers(start, &[])
}

/// Walks ancestors of `start` to find the enclosing workspace/monorepo root, including custom markers.
pub fn find_workspace_root_with_markers(
    start: &Path,
    additional_markers: &[String],
) -> Result<PathBuf, PadoError> {
    let mut workspace_root: Option<PathBuf> = None;

    for ancestor in start.ancestors() {
        if let Ok(entries) = RootEntries::scan(ancestor) {
            if detect_workspace_kind_from_entries(ancestor, &entries).is_some() {
                workspace_root = Some(ancestor.to_path_buf());
            }
            if crate::vcs::has_any_vcs_marker(&entries) {
                break;
            }
        }
    }

    if let Some(ws) = workspace_root {
        return Ok(ws);
    }

    find_project_root_with_markers(start, additional_markers)
}

pub fn is_project_root(path: &Path) -> bool {
    contains_project_file(path).unwrap_or(false)
}

/// Checks whether `path` is a project root, including custom markers.
pub fn is_project_root_with_markers(path: &Path, additional_markers: &[String]) -> bool {
    contains_project_file_with_markers(path, additional_markers).unwrap_or(false)
}

/// Detects project types at `root` from a pre-scanned [`RootEntries`] snapshot.
pub fn detect_project_types_from_entries(root: &Path, entries: &RootEntries) -> Vec<ProjectType> {
    PROJECT_TYPE_RULES
        .iter()
        .filter(|rule| rule.matches(root, entries))
        .map(|rule| rule.project_type)
        .collect()
}

pub fn detect_project_types(root: &Path) -> Vec<ProjectType> {
    let Ok(entries) = RootEntries::scan(root) else {
        return Vec::new();
    };
    detect_project_types_from_entries(root, &entries)
}

/// Detects whether `root` is a workspace or monorepo from a pre-scanned [`RootEntries`] snapshot.
pub fn detect_workspace_kind_from_entries(
    root: &Path,
    entries: &RootEntries,
) -> Option<WorkspaceKind> {
    static FIXED_WORKSPACES: &[(WorkspaceKind, &[&str])] = &[
        (WorkspaceKind::Pnpm, &["pnpm-workspace.yaml"]),
        (WorkspaceKind::Turbo, &["turbo.json"]),
        (WorkspaceKind::Nx, &["nx.json"]),
        (WorkspaceKind::Lerna, &["lerna.json"]),
        (WorkspaceKind::Rush, &["rush.json"]),
        (WorkspaceKind::Go, &["go.work"]),
        (WorkspaceKind::Bazel, &["MODULE.bazel", "WORKSPACE"]),
    ];

    for &(kind, files) in FIXED_WORKSPACES {
        if files
            .iter()
            .any(|f| entries.contains(f) && root.join(f).is_file())
        {
            return Some(kind);
        }
    }

    if entries.contains("Cargo.toml") {
        let cargo_toml = root.join("Cargo.toml");
        if cargo_toml.is_file()
            && let Ok(contents) = std::fs::read_to_string(cargo_toml)
            && contents.lines().any(|line| {
                let t = line.trim_start();
                t.starts_with("[workspace]") || t.starts_with("[workspace.")
            })
        {
            return Some(WorkspaceKind::Cargo);
        }
    }

    if entries.contains("package.json") {
        let package_json = root.join("package.json");
        if package_json.is_file()
            && let Ok(contents) = std::fs::read_to_string(package_json)
            && super::predicates::json_has_key_path(&contents, "workspaces")
        {
            return Some(WorkspaceKind::NpmYarn);
        }
    }

    if entries.contains("pyproject.toml") {
        let pyproject = root.join("pyproject.toml");
        if pyproject.is_file()
            && let Ok(contents) = std::fs::read_to_string(pyproject)
            && (contents.contains("[tool.uv.workspace]")
                || contents.contains("[tool.pdm.workspace]"))
        {
            return Some(WorkspaceKind::Uv);
        }
    }

    for gradle_file in ["settings.gradle", "settings.gradle.kts"] {
        if !entries.contains(gradle_file) {
            continue;
        }
        let p = root.join(gradle_file);
        if p.is_file()
            && let Ok(contents) = std::fs::read_to_string(p)
        {
            let include_lines: Vec<&str> = contents
                .lines()
                .map(str::trim)
                .filter(|l| !l.starts_with("//") && l.contains("include"))
                .collect();
            if include_lines.len() >= 2 || include_lines.iter().any(|l| l.contains(',')) {
                return Some(WorkspaceKind::Gradle);
            }
        }
    }

    if crate::vcs::has_any_vcs_marker(entries) && discover_subprojects(root, 2).len() >= 2 {
        if crate::vcs::detect_from_entries(entries) == Some(crate::vcs::Vcs::Git) {
            return Some(WorkspaceKind::GitMonorepo);
        }
        return Some(WorkspaceKind::VcsMonorepo);
    }

    None
}

/// Detects whether `root` is a workspace or monorepo and identifies its kind from manifests.
pub fn detect_workspace_kind(root: &Path) -> Option<WorkspaceKind> {
    let Ok(entries) = RootEntries::scan(root) else {
        return None;
    };
    detect_workspace_kind_from_entries(root, &entries)
}

pub fn detect_monorepo(root: &Path) -> bool {
    detect_workspace_kind(root).is_some()
}

pub fn detect_project_type(root: &Path) -> ProjectType {
    detect_project_types(root)
        .into_iter()
        .next()
        .unwrap_or(ProjectType::Unknown)
}
