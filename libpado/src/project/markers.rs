//! Internal built-in project marker tables.
//!
//! Raw marker storage (`phf::Set` and static slices) is kept crate-private so internal
//! representation changes do not constrain the public API. Callers that need to inspect
//! the built-in marker names should use [`default_project_markers`].

use crate::exclude::COMMON_IGNORED_DIRS;
use phf::{Set, phf_set};

/// Directory names skipped during recursive project discovery.
pub(crate) const DISCOVERY_IGNORED_DIRS: &[&str] = COMMON_IGNORED_DIRS;

pub(crate) static PROJECT_FILES: Set<&'static str> = phf_set! {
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

pub(crate) static PROJECT_EXTENSIONS: &[&str] = &[
    ".csproj",
    ".sln",
    ".fsproj",
    ".vbproj",
    ".cabal",
    ".tf",
    ".rockspec",
];

pub(crate) static PROJECT_SUBPATHS: &[&str] = &[
    "project/build.properties",
    ".bloop/bloop.settings.json",
    "debian/control",
];

/// Iterates over the built-in exact project marker filenames.
pub fn default_project_markers() -> impl Iterator<Item = &'static str> {
    PROJECT_FILES.iter().copied()
}
