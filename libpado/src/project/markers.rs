//! Internal built-in project marker tables.
//!
//! Raw marker storage (`phf::Set` and static slices) is kept crate-private so internal
//! representation changes do not constrain the public API. Callers that need to inspect
//! the built-in marker names should use [`default_project_markers`].
//!
//! Auxiliary/editor/CI/lockfile entries (such as `.editorconfig`, `.github`, `.venv`,
//! `Cargo.lock`, `package-lock.json`) are intentionally excluded from root-establishing
//! markers so they do not falsely create project boundaries.

use crate::exclude::COMMON_IGNORED_DIRS;
use phf::{Set, phf_set};

/// Directory names skipped during recursive project discovery.
pub(crate) const DISCOVERY_IGNORED_DIRS: &[&str] = COMMON_IGNORED_DIRS;

/// Exact top-level filenames/directories that independently establish a project root.
pub(crate) static PROJECT_FILES: Set<&'static str> = phf_set! {
    // Explicit Pado / generic project markers
    ".pado.toml",
    ".projectile",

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
    "CVS",

    // Rust
    "Cargo.toml",

    // Python
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "requirements.txt",
    "Pipfile",
    "environment.yml",
    "environment.yaml",
    "conda.yaml",
    "meta.yaml",

    // Node.js / JavaScript / TypeScript / Bun / Deno
    "package.json",
    "pnpm-workspace.yaml",
    "bunfig.toml",
    "deno.json",
    "deno.jsonc",
    "lerna.json",
    "turbo.json",
    "nx.json",
    "rush.json",

    // JVM
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "build.xml",
    "build.sbt",
    "build.sc",
    "build.mill",
    "project.clj",
    "deps.edn",
    "build.boot",

    // C / C++ / Build systems
    "CMakeLists.txt",
    "CMakePresets.json",
    "CMakeUserPresets.json",
    "Makefile",
    "makefile",
    "GNUmakefile",
    "GNUMakefile",
    "configure.ac",
    "configure.in",
    "meson.build",
    "SConstruct",
    "xmake.lua",
    "conanfile.txt",
    "conanfile.py",
    "vcpkg.json",

    // Build orchestration
    "WORKSPACE",
    "WORKSPACE.bazel",
    "MODULE.bazel",
    ".buckconfig",
    ".buckroot",
    "pants.toml",
    ".plzconfig",

    // PHP
    "composer.json",

    // OCaml
    "dune",
    "dune-project",
    "opam",

    // Ruby
    "Gemfile",

    // Go
    "go.mod",
    "go.work",

    // Zig / Odin / V / Crystal / D
    "zig.mod",
    "build.zig",
    "build.zig.zon",
    "ols.json",
    "v.mod",
    "shard.yml",
    "dub.json",
    "dub.sdl",

    // BEAM
    "mix.exs",
    "rebar.config",
    "gleam.toml",

    // Apple
    "Package.swift",
    "Podfile",

    // .NET
    "global.json",
    "paket.dependencies",

    // Haskell / Functional
    "stack.yaml",
    "cabal.project",
    "info.rkt",
    "spago.yaml",
    "spago.dhall",

    // Infrastructure / Dev envs
    "terragrunt.hcl",
    ".terragrunt.hcl",
    "Pulumi.yaml",
    "Pulumi.yml",
    "Chart.yaml",
    "flake.nix",
    "default.nix",
    "shell.nix",
    "devenv.nix",
    "devenv.yaml",
    "devbox.json",

    // Dart / Elm / Julia / R / Quarto / CPAN / Emacs
    "pubspec.yaml",
    "elm.json",
    "Project.toml",
    "DESCRIPTION",
    "_quarto.yml",
    "_quarto.yaml",
    "cpanfile",
    "Makefile.PL",
    "Build.PL",
    "Cask",
    "Eask",
    "Eldev",
    "Eldev-local",

    // Game engines & Documentation
    "project.godot",
    "book.toml",
    "mkdocs.yml",
    "mkdocs.yaml",
    "hugo.toml",
    "hugo.yaml",
    "hugo.json",
    "typst.toml",
};

pub(crate) static PROJECT_EXTENSIONS: &[&str] = &[
    ".csproj",
    ".sln",
    ".fsproj",
    ".vbproj",
    ".cabal",
    ".tf",
    ".tofu",
    ".rockspec",
    ".xcodeproj",
    ".xcworkspace",
    ".gemspec",
    ".opam",
    ".nimble",
    ".uproject",
    ".prj",
];

pub(crate) static PROJECT_SUBPATHS: &[&str] = &[
    "project/build.properties",
    ".bloop/bloop.settings.json",
    "debian/control",
    "ProjectSettings/ProjectVersion.txt",
];

/// Iterates over the built-in exact project marker filenames.
pub fn default_project_markers() -> impl Iterator<Item = &'static str> {
    PROJECT_FILES.iter().copied()
}
