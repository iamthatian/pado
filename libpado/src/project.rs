use crate::error::PadoError;
use crate::exclude::COMMON_IGNORED_DIRS;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use phf::{Set, phf_set};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

/// Directory names skipped during recursive project discovery.
///
/// Kept as a separate policy constant from source-statistics ignore lists even
/// when sharing [`COMMON_IGNORED_DIRS`] defaults.
pub const DISCOVERY_IGNORED_DIRS: &[&str] = COMMON_IGNORED_DIRS;

pub static PROJECT_FILES: Set<&'static str> = phf_set! {
    // VCS
    ".git",
    ".hg",
    ".fslckout",
    "_FOSSIL_",
    ".bzr",
    "_darcs",
    ".pijul",
    ".svn",
    "_svn",
    ".sl",
    ".jj",
    ".plastic",
    ".p4config",
    ".got",
    ".diversion",
    ".osc",
    ".citc",
    "_MTN",
    ".bk",
    "$tf",
    ".tfvc",
    ".cvsignore",
    ".gitignore",
    ".gitattributes",
    "CVS",
    "GTAGS",
    "TAGS",
    "cscope.out",

    // Rust
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain",
    "rustfmt.toml",
    "clippy.toml",

    // Python
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "requirements.txt",
    "Pipfile",
    "Pipfile.lock",
    "tox.ini",
    "pytest.ini",
    "MANIFEST.in",
    "poetry.lock",
    "pyvenv.cfg",
    "requirements.lock",
    "uv.lock",
    ".python-version",

    // Node.js,JavaScript,TypeScript
    "package.json",
    "package-lock.json",
    "pnpm-workspace.yaml",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lockb",
    "lerna.json",
    "turbo.json",
    "nx.json",
    "rush.json",
    "tsconfig.json",
    "jsconfig.json",
    "webpack.config.js",
    "vite.config.js",
    "rollup.config.js",
    "gulpfile.js",
    "Gruntfile.js",
    "angular.json",
    ".angular-cli.json",
    "eslint.config.js",
    ".eslintrc",
    ".eslintrc.js",
    ".eslintrc.json",
    ".prettierrc",
    ".prettierrc.js",
    ".prettierrc.json",
    ".npmrc",

    // Java,Kotlin,Scala
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "gradlew",
    "gradlew.bat",
    "gradle.properties",
    "mvnw",
    "mvnw.cmd",
    "build.sbt",
    "build.sc",
    "build.mill",

    // C,C++,Build systems
    "CMakeLists.txt",
    "CMakePresets.json",
    "CMakeUserPresets.json",
    "Makefile",
    "makefile",
    "GNUMakefile",
    "configure",
    "configure.ac",
    "configure.in",
    "meson.build",
    "meson_options.txt",
    "build.ninja",
    "SConstruct",
    "xmake.lua",

    // Docker
    "Dockerfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    ".dockerignore",

    // Kubernetes,Helm
    "Chart.yaml",
    "kustomization.yaml",
    ".helm",

    // CI/CD
    "ansible.cfg",
    "playbook.yml",
    ".circleci",
    ".github",
    ".gitlab-ci.yml",
    ".travis.yml",
    ".jenkinsfile",
    "azure-pipelines.yml",
    "Taskfile.yml",

    // PHP
    "composer.json",
    "composer.lock",
    "phpunit.xml",
    "phpunit.xml.dist",

    // OCaml
    "dune",
    "dune-project",
    "opam",

    // Ruby
    "Gemfile",
    "Gemfile.lock",
    "Rakefile",
    "config.ru",

    // Go
    "go.mod",
    "go.sum",
    "go.work",

    // Zig
    "zig.mod",
    "build.zig",
    "build.zig.zon",

    // Elixir
    "mix.exs",
    "mix.lock",

    // Swift
    "Package.swift",
    "Package.resolved",

    // .NET,C#
    "global.json",
    "nuget.config",

    // Haskell
    "stack.yaml",
    "stack.yaml.lock",
    "cabal.project",

    // Terraform
    "main.tf",
    ".terragrunt.hcl",
    "terraform.tfstate",
    ".terraform",

    // Nix
    "flake.lock",
    "flake.nix",
    "default.nix",
    "shell.nix",

    // Racket
    "info.rkt",

    // Dart
    "pubspec.yaml",

    // Elm
    "elm.json",

    // Julia
    "Project.toml",

    // Emacs
    "Cask",
    "Eask",
    "Eldev",
    "Eldev-local",

    // R
    "DESCRIPTION",

    // Crystal
    "shard.yml",

    // Clojure
    "project.clj",
    ".midje.clj",
    "build.boot",
    "deps.edn",

    // Rails,Grails
    "application.yml",

    // Bazel
    "WORKSPACE",
    "MODULE.bazel",

    // Miscellaneous,Editors,Environments
    ".venv",
    "env",
    ".vscode",
    ".idea",
    ".editorconfig",
    ".code-workspace",
    ".projectile",
};

pub static PROJECT_EXTENSIONS: &[&str] = &[
    ".csproj",
    ".sln",
    ".fsproj",
    ".vbproj",
    ".cabal",
    ".tf",
    ".rockspec",
];

pub static PROJECT_SUBPATHS: &[&str] = &[
    "project/build.properties",
    ".bloop/bloop.settings.json",
    "debian/control",
];

/// Lightweight snapshot of top-level entries in a project root directory.
///
/// Allows multiple detectors (project types, build system, workspace kind, health checks)
/// to consume a single `read_dir` pass instead of issuing redundant directory scans or
/// per-marker `stat` calls.
#[derive(Debug, Clone, Default)]
pub struct RootEntries {
    names: HashSet<String>,
}

impl RootEntries {
    /// Scans the immediate entries of `root` in a single `read_dir` pass.
    ///
    /// Preserves `Path::exists()` symlink semantics: broken symlinks are excluded
    /// while non-symlink entries avoid extra `stat` calls.
    pub fn scan(root: &Path) -> io::Result<Self> {
        let mut names = HashSet::new();
        for entry in root.read_dir()? {
            let Ok(entry) = entry else {
                continue;
            };
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if entry.file_type().map(|ft| ft.is_symlink()).unwrap_or(true) && !entry.path().exists()
            {
                continue;
            }
            names.insert(name.to_string());
        }
        Ok(Self { names })
    }

    #[inline]
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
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
        &["package.json", "pnpm-workspace.yaml", "bun.lockb"],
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
    ProjectTypeRule::files(
        ProjectType::Java,
        &[
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ],
    ),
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
    ProjectTypeRule::files(ProjectType::Bazel, &["WORKSPACE"]),
    ProjectTypeRule::files(ProjectType::C, &["Makefile", "makefile", "GNUMakefile"]),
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

#[derive(Debug, Clone)]
pub struct ProjectInfo {
    pub root: PathBuf,
    pub project_types: Vec<ProjectType>,
    pub vcs: Option<crate::vcs::Vcs>,
    pub file_count: usize,
    pub monorepo: bool,
    pub workspace_kind: Option<WorkspaceKind>,
    pub subprojects: Vec<PathBuf>,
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
            } else if let Some(ext) = trimmed.strip_prefix('*') {
                if name.ends_with(ext) {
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
            && contents.contains("\"workspaces\"")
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

pub fn list_project_files(root: &Path, pattern: Option<&str>) -> Result<Vec<PathBuf>, PadoError> {
    let mut files = Vec::new();

    let matcher = if let Some(pat) = pattern {
        let mut builder = GlobSetBuilder::new();
        builder.add(Glob::new(pat)?);
        Some(builder.build()?)
    } else {
        None
    };

    for result in WalkBuilder::new(root)
        .hidden(false)
        .ignore(true)
        .git_ignore(true)
        .build()
    {
        let entry =
            result.map_err(|e| io::Error::other(format!("walking project files: {}", e)))?;

        if entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
            let path = entry.path().to_path_buf();
            if let Some(matcher) = &matcher {
                if let Some(name) = path.file_name().and_then(|n| n.to_str())
                    && matcher.is_match(name)
                {
                    files.push(path);
                }
            } else {
                files.push(path);
            }
        }
    }

    Ok(files)
}

/// Performs full, recursive inspection of a project starting at `start`.
///
/// This walks the repository tree to count files and (for workspaces) discover subprojects.
/// Callers that only need the project root or types should use [`find_project_root`] and
/// [`detect_project_types`] instead.
pub fn inspect_project(start: &Path) -> Result<ProjectInfo, PadoError> {
    let root = find_project_root(start)?;
    inspect_project_root(&root)
}

/// Performs full, recursive inspection of an already-resolved project `root`.
pub fn inspect_project_root(root: &Path) -> Result<ProjectInfo, PadoError> {
    let entries = RootEntries::scan(root).map_err(PadoError::Io)?;
    inspect_project_root_with_entries(root, &entries)
}

/// Performs full, recursive inspection of `root` using an already-scanned [`RootEntries`].
pub fn inspect_project_root_with_entries(
    root: &Path,
    entries: &RootEntries,
) -> Result<ProjectInfo, PadoError> {
    let project_types = detect_project_types_from_entries(root, entries);
    let vcs = crate::vcs::detect_from_entries(entries);
    let workspace_kind = detect_workspace_kind_from_entries(root, entries);
    let monorepo = workspace_kind.is_some();
    let subprojects = if monorepo {
        discover_subprojects(root, 3)
    } else {
        Vec::new()
    };

    let files = list_project_files(root, None)?;
    let file_count = files.len();

    Ok(ProjectInfo {
        root: root.to_path_buf(),
        project_types,
        vcs,
        file_count,
        monorepo,
        workspace_kind,
        subprojects,
    })
}

/// Backward-compatible alias for [`inspect_project`].
///
/// Prefer [`find_project_root`] + [`detect_project_types`] when file counts and subproject
/// discovery are not needed.
pub fn get_project_info(start: &Path) -> Result<ProjectInfo, PadoError> {
    inspect_project(start)
}

pub fn discover_subprojects(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    scan_projects(root, max_depth, |p| {
        contains_project_file(p).unwrap_or(false)
    })
    .unwrap_or_default()
}

pub fn discover_projects(search_path: &Path, max_depth: usize) -> Result<Vec<PathBuf>, PadoError> {
    discover_projects_with_markers(search_path, max_depth, &[])
}

/// Discovers project roots under `search_path` up to `max_depth`, including custom markers.
pub fn discover_projects_with_markers(
    search_path: &Path,
    max_depth: usize,
    additional_markers: &[String],
) -> Result<Vec<PathBuf>, PadoError> {
    scan_projects(search_path, max_depth, |p| {
        is_project_root_with_markers(p, additional_markers)
    })
}

fn scan_projects<F>(
    root: &Path,
    max_depth: usize,
    mut predicate: F,
) -> Result<Vec<PathBuf>, PadoError>
where
    F: FnMut(&Path) -> bool,
{
    let mut found = Vec::new();
    let mut visited = HashSet::new();

    let walker = WalkBuilder::new(root)
        .hidden(true)
        .ignore(true)
        .git_ignore(true)
        .max_depth(Some(max_depth))
        .filter_entry(|entry| {
            entry.depth() == 0
                || entry
                    .file_name()
                    .to_str()
                    .map(|name| !DISCOVERY_IGNORED_DIRS.contains(&name))
                    .unwrap_or(true)
        })
        .build();

    for result in walker {
        let entry =
            result.map_err(|e| std::io::Error::other(format!("walking project tree: {}", e)))?;
        let path = entry.path();

        if path == root {
            continue;
        }

        if path.is_dir() && predicate(path) && visited.insert(path.to_path_buf()) {
            found.push(path.to_path_buf());
        }
    }

    Ok(found)
}
