use crate::error::PadoError;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use phf::{Set, phf_set};
use std::{
    io,
    path::{Path, PathBuf},
};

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
    ".sl",
    ".jj",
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

#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProjectInfo {
    pub root: PathBuf,
    pub project_types: Vec<ProjectType>,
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
        if detect_workspace_kind(ancestor).is_some() {
            workspace_root = Some(ancestor.to_path_buf());
        }
        if ancestor.join(".git").exists() {
            break;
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

#[allow(clippy::cognitive_complexity)]
pub fn detect_project_types(root: &Path) -> Vec<ProjectType> {
    let Ok(entries) = root.read_dir() else {
        return Vec::new();
    };

    let mut rust = false;
    let mut node = false;
    let mut python = false;
    let mut go = false;
    let mut java = false;
    let mut scala = false;
    let mut has_bloop_dir = false;
    let mut gemfile = false;
    let mut application_yml = false;
    let mut php = false;
    let mut elixir = false;
    let mut swift = false;
    let mut dotnet = false;
    let mut haskell = false;
    let mut ocaml = false;
    let mut zig = false;
    let mut terraform = false;
    let mut lua = false;
    let mut nix = false;
    let mut docker = false;
    let mut bazel = false;
    let mut c = false;
    let mut cmake = false;
    let mut clojure = false;
    let mut dart = false;
    let mut elm = false;
    let mut julia = false;
    let mut crystal = false;
    let mut r_lang = false;
    let mut has_debian_dir = false;
    let mut emacs = false;
    let mut git = false;

    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(name) = fname.to_str() else {
            continue;
        };

        match name {
            "Cargo.toml" => rust = true,
            "package.json" | "pnpm-workspace.yaml" | "bun.lockb" => node = true,
            "uv.lock" | "pyproject.toml" | "setup.py" | "requirements.txt" | "Pipfile"
            | "Pipfile.lock" => python = true,
            "go.mod" => go = true,
            "pom.xml"
            | "build.gradle"
            | "build.gradle.kts"
            | "settings.gradle"
            | "settings.gradle.kts" => java = true,
            "build.sbt" => scala = true,
            ".bloop" => has_bloop_dir = true,
            "Gemfile" => gemfile = true,
            "application.yml" => application_yml = true,
            "composer.json" => php = true,
            "mix.exs" => elixir = true,
            "Package.swift" => swift = true,
            "global.json" => dotnet = true,
            "stack.yaml" => haskell = true,
            "dune" | "dune-project" | "opam" => ocaml = true,
            "build.zig" => zig = true,
            ".terraform" => terraform = true,
            "flake.nix" | "default.nix" | "shell.nix" => nix = true,
            "Dockerfile" | "docker-compose.yml" | "docker-compose.yaml" => docker = true,
            "WORKSPACE" => bazel = true,
            "Makefile" | "makefile" | "GNUMakefile" => c = true,
            "CMakeLists.txt" | "CMakePresets.json" | "CMakeUserPresets.json" => cmake = true,
            "project.clj" | "deps.edn" | "build.boot" => clojure = true,
            "pubspec.yaml" => dart = true,
            "elm.json" => elm = true,
            "Project.toml" => julia = true,
            "shard.yml" => crystal = true,
            "DESCRIPTION" => r_lang = true,
            "debian" => has_debian_dir = true,
            "Cask" | "Eask" | "Eldev" | "Eldev-local" => emacs = true,
            ".git" => git = true,
            _ => {}
        }

        if !dotnet
            && (name.ends_with(".csproj")
                || name.ends_with(".sln")
                || name.ends_with(".fsproj")
                || name.ends_with(".vbproj"))
        {
            dotnet = true;
        }
        if !haskell && name.ends_with(".cabal") {
            haskell = true;
        }
        if !terraform && name.ends_with(".tf") {
            terraform = true;
        }
        if !lua && name.ends_with(".rockspec") {
            lua = true;
        }
    }

    let mut types = Vec::new();
    if rust {
        types.push(ProjectType::Rust);
    }
    if node {
        types.push(ProjectType::Node);
    }
    if python {
        types.push(ProjectType::Python);
    }
    if go {
        types.push(ProjectType::Go);
    }
    if java {
        types.push(ProjectType::Java);
    }
    if scala {
        types.push(ProjectType::Scala);
    }
    if has_bloop_dir && root.join(".bloop/bloop.settings.json").exists() {
        types.push(ProjectType::Kotlin);
    }
    if gemfile {
        if application_yml {
            types.push(ProjectType::Rails);
        }
        types.push(ProjectType::Ruby);
    }
    if php {
        types.push(ProjectType::PHP);
    }
    if elixir {
        types.push(ProjectType::Elixir);
    }
    if swift {
        types.push(ProjectType::Swift);
    }
    if dotnet {
        types.push(ProjectType::Dotnet);
    }
    if haskell {
        types.push(ProjectType::Haskell);
    }
    if ocaml {
        types.push(ProjectType::OCaml);
    }
    if zig {
        types.push(ProjectType::Zig);
    }
    if terraform {
        types.push(ProjectType::Terraform);
    }
    if lua {
        types.push(ProjectType::Lua);
    }
    if nix {
        types.push(ProjectType::Nix);
    }
    if docker {
        types.push(ProjectType::Docker);
    }
    if bazel {
        types.push(ProjectType::Bazel);
    }
    if c {
        types.push(ProjectType::C);
    }
    if cmake {
        types.push(ProjectType::CMake);
    }
    if clojure {
        types.push(ProjectType::Clojure);
    }
    if dart {
        types.push(ProjectType::Dart);
    }
    if elm {
        types.push(ProjectType::Elm);
    }
    if julia {
        types.push(ProjectType::Julia);
    }
    if crystal {
        types.push(ProjectType::Crystal);
    }
    if r_lang {
        types.push(ProjectType::R);
    }
    if has_debian_dir && root.join("debian/control").exists() {
        types.push(ProjectType::Debian);
    }
    if emacs {
        types.push(ProjectType::Emacs);
    }
    if git {
        types.push(ProjectType::Git);
    }

    types
}

/// Detects whether `root` is a workspace or monorepo and identifies its kind from manifests.
pub fn detect_workspace_kind(root: &Path) -> Option<WorkspaceKind> {
    if root.join("pnpm-workspace.yaml").is_file() {
        return Some(WorkspaceKind::Pnpm);
    }
    if root.join("turbo.json").is_file() {
        return Some(WorkspaceKind::Turbo);
    }
    if root.join("nx.json").is_file() {
        return Some(WorkspaceKind::Nx);
    }
    if root.join("lerna.json").is_file() {
        return Some(WorkspaceKind::Lerna);
    }
    if root.join("rush.json").is_file() {
        return Some(WorkspaceKind::Rush);
    }
    if root.join("go.work").is_file() {
        return Some(WorkspaceKind::Go);
    }
    if root.join("MODULE.bazel").is_file() || root.join("WORKSPACE").is_file() {
        return Some(WorkspaceKind::Bazel);
    }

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

    let package_json = root.join("package.json");
    if package_json.is_file()
        && let Ok(contents) = std::fs::read_to_string(package_json)
        && contents.contains("\"workspaces\"")
    {
        return Some(WorkspaceKind::NpmYarn);
    }

    let pyproject = root.join("pyproject.toml");
    if pyproject.is_file()
        && let Ok(contents) = std::fs::read_to_string(pyproject)
        && (contents.contains("[tool.uv.workspace]") || contents.contains("[tool.pdm.workspace]"))
    {
        return Some(WorkspaceKind::Uv);
    }

    for gradle_file in ["settings.gradle", "settings.gradle.kts"] {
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

    if root.join(".git").exists() && discover_subprojects(root, 2).len() >= 2 {
        return Some(WorkspaceKind::GitMonorepo);
    }

    None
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

pub fn get_project_info(start: &Path) -> Result<ProjectInfo, PadoError> {
    let root = find_project_root(start)?;
    let project_types = detect_project_types(&root);
    let workspace_kind = detect_workspace_kind(&root);
    let monorepo = workspace_kind.is_some();
    let subprojects = if monorepo {
        discover_subprojects(&root, 3)
    } else {
        Vec::new()
    };

    let files = list_project_files(&root, None)?;
    let file_count = files.len();

    Ok(ProjectInfo {
        root,
        project_types,
        file_count,
        monorepo,
        workspace_kind,
        subprojects,
    })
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
    use std::collections::HashSet;

    let mut found = Vec::new();
    let mut visited = HashSet::new();

    let walker = WalkBuilder::new(root)
        .hidden(true)
        .ignore(true)
        .git_ignore(true)
        .max_depth(Some(max_depth))
        .filter_entry(|entry| {
            entry.depth() == 0
                || !matches!(
                    entry.file_name().to_str(),
                    Some(
                        "target"
                            | "node_modules"
                            | "vendor"
                            | "third_party"
                            | "dist"
                            | "build"
                            | ".venv"
                            | "venv"
                            | "__pycache__"
                    )
                )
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
