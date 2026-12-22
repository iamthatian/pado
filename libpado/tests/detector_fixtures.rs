//! Comprehensive positive and negative fixture tests for the declarative detector catalog,
//! root-boundary semantics, structured manifest predicates, and user-defined detectors.

use libpado::{
    BUILTIN_DETECTORS, DetectorCategory, DetectorDefinition, DetectorRegistry, MatchRule,
    ProjectType, RootEntries, detect_project, detect_project_types, is_project_root,
};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

enum FixtureOp<'a> {
    File(&'a str, &'a str),
    Dir(&'a str),
}

fn apply_ops(root: &Path, ops: &[FixtureOp<'_>]) {
    for op in ops {
        match op {
            FixtureOp::File(rel, contents) => {
                let p = root.join(rel);
                if let Some(parent) = p.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                fs::write(p, contents).unwrap();
            }
            FixtureOp::Dir(rel) => {
                fs::create_dir_all(root.join(rel)).unwrap();
            }
        }
    }
}

struct DetectorFixture<'a> {
    /// Expected ID in `DetectionResult` (note `bun-lock` normalizes to `"bun"`).
    catalog_id: &'a str,
    expected_id: &'a str,
    category: DetectorCategory,
    positive: &'a [FixtureOp<'a>],
    negative: &'a [FixtureOp<'a>],
}

fn all_fixtures() -> Vec<DetectorFixture<'static>> {
    use DetectorCategory::*;
    use FixtureOp::*;

    vec![
        // Ecosystems
        DetectorFixture {
            catalog_id: "cargo",
            expected_id: "cargo",
            category: Ecosystem,
            positive: &[File("Cargo.toml", "[package]\nname = \"a\"\n")],
            negative: &[File("Cargo.lock", "")],
        },
        DetectorFixture {
            catalog_id: "node",
            expected_id: "node",
            category: Ecosystem,
            positive: &[File("package.json", "{}")],
            negative: &[File("package-lock.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "bun",
            expected_id: "bun",
            category: Ecosystem,
            positive: &[File("bunfig.toml", "")],
            negative: &[File("README.md", "bun")],
        },
        DetectorFixture {
            catalog_id: "bun-lock",
            expected_id: "bun",
            category: Ecosystem,
            positive: &[File("package.json", "{}"), File("bun.lock", "")],
            negative: &[File("bun.lock", "")],
        },
        DetectorFixture {
            catalog_id: "pnpm",
            expected_id: "pnpm",
            category: Ecosystem,
            positive: &[File("package.json", "{}"), File("pnpm-lock.yaml", "")],
            negative: &[File("pnpm-lock.yaml", "")],
        },
        DetectorFixture {
            catalog_id: "yarn",
            expected_id: "yarn",
            category: Ecosystem,
            positive: &[File("package.json", "{}"), File("yarn.lock", "")],
            negative: &[File("yarn.lock", "")],
        },
        DetectorFixture {
            catalog_id: "npm",
            expected_id: "npm",
            category: Ecosystem,
            positive: &[File("package.json", "{}")],
            negative: &[File("package.json", "{}"), File("pnpm-lock.yaml", "")],
        },
        DetectorFixture {
            catalog_id: "deno",
            expected_id: "deno",
            category: Ecosystem,
            positive: &[File("deno.jsonc", "{}")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "uv",
            expected_id: "uv",
            category: Ecosystem,
            positive: &[
                File("pyproject.toml", "[project]\nname='a'\n"),
                File("uv.lock", ""),
            ],
            negative: &[File("uv.lock", "")],
        },
        DetectorFixture {
            catalog_id: "poetry",
            expected_id: "poetry",
            category: Ecosystem,
            positive: &[File("pyproject.toml", "[tool.poetry]\nname = \"demo\"\n")],
            negative: &[File("pyproject.toml", "[project]\nname = \"demo\"\n")],
        },
        DetectorFixture {
            catalog_id: "pdm",
            expected_id: "pdm",
            category: Ecosystem,
            positive: &[File("pyproject.toml", "[tool.pdm]\n")],
            negative: &[File("pyproject.toml", "[project]\nname = \"demo\"\n")],
        },
        DetectorFixture {
            catalog_id: "hatch",
            expected_id: "hatch",
            category: Ecosystem,
            positive: &[File("pyproject.toml", "[tool.hatch.version]\n")],
            negative: &[File("pyproject.toml", "[project]\nname = \"demo\"\n")],
        },
        DetectorFixture {
            catalog_id: "pipenv",
            expected_id: "pipenv",
            category: Ecosystem,
            positive: &[File("Pipfile", "")],
            negative: &[File("Pipfile.lock", "")],
        },
        DetectorFixture {
            catalog_id: "conda",
            expected_id: "conda",
            category: Ecosystem,
            positive: &[File("environment.yml", "name: env\n")],
            negative: &[File("requirements.txt", "pytest\n")],
        },
        DetectorFixture {
            catalog_id: "python",
            expected_id: "python",
            category: Ecosystem,
            positive: &[File("pyproject.toml", "[project]\nname = \"a\"\n")],
            negative: &[Dir(".venv")],
        },
        DetectorFixture {
            catalog_id: "go",
            expected_id: "go",
            category: Ecosystem,
            positive: &[File("go.mod", "module example.com/a\n")],
            negative: &[File("go.sum", "")],
        },
        DetectorFixture {
            catalog_id: "conan",
            expected_id: "conan",
            category: Ecosystem,
            positive: &[File("conanfile.txt", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "vcpkg",
            expected_id: "vcpkg",
            category: Ecosystem,
            positive: &[File("vcpkg.json", "{}")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "maven",
            expected_id: "maven",
            category: Ecosystem,
            positive: &[File("pom.xml", "<project/>")],
            negative: &[File("build.gradle", "")],
        },
        DetectorFixture {
            catalog_id: "sbt",
            expected_id: "sbt",
            category: Ecosystem,
            positive: &[File("build.sbt", "")],
            negative: &[File("pom.xml", "")],
        },
        DetectorFixture {
            catalog_id: "mill",
            expected_id: "mill",
            category: Ecosystem,
            positive: &[File("build.mill", "")],
            negative: &[File("build.sbt", "")],
        },
        DetectorFixture {
            catalog_id: "leiningen",
            expected_id: "leiningen",
            category: Ecosystem,
            positive: &[File("project.clj", "")],
            negative: &[File("deps.edn", "")],
        },
        DetectorFixture {
            catalog_id: "clojure-cli",
            expected_id: "clojure-cli",
            category: Ecosystem,
            positive: &[File("deps.edn", "{}")],
            negative: &[File("project.clj", "")],
        },
        DetectorFixture {
            catalog_id: "swiftpm",
            expected_id: "swiftpm",
            category: Ecosystem,
            positive: &[File("Package.swift", "")],
            negative: &[File("Package.resolved", "")],
        },
        DetectorFixture {
            catalog_id: "cocoapods",
            expected_id: "cocoapods",
            category: Ecosystem,
            positive: &[File("Podfile", "")],
            negative: &[File("Podfile.lock", "")],
        },
        DetectorFixture {
            catalog_id: "dotnet",
            expected_id: "dotnet",
            category: Ecosystem,
            positive: &[File("App.csproj", "<Project/>")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "nuget",
            expected_id: "nuget",
            category: Ecosystem,
            positive: &[File("nuget.config", "<configuration/>")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "paket",
            expected_id: "paket",
            category: Ecosystem,
            positive: &[File("paket.dependencies", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "bundler",
            expected_id: "bundler",
            category: Ecosystem,
            positive: &[File("Gemfile", "")],
            negative: &[File("Gemfile.lock", "")],
        },
        DetectorFixture {
            catalog_id: "rubygems",
            expected_id: "rubygems",
            category: Ecosystem,
            positive: &[File("demo.gemspec", "")],
            negative: &[File("Gemfile", "")],
        },
        DetectorFixture {
            catalog_id: "composer",
            expected_id: "composer",
            category: Ecosystem,
            positive: &[File("composer.json", "{}")],
            negative: &[File("composer.lock", "{}")],
        },
        DetectorFixture {
            catalog_id: "mix",
            expected_id: "mix",
            category: Ecosystem,
            positive: &[File("mix.exs", "")],
            negative: &[File("mix.lock", "")],
        },
        DetectorFixture {
            catalog_id: "rebar3",
            expected_id: "rebar3",
            category: Ecosystem,
            positive: &[File("rebar.config", "")],
            negative: &[File("mix.exs", "")],
        },
        DetectorFixture {
            catalog_id: "gleam",
            expected_id: "gleam",
            category: Ecosystem,
            positive: &[File("gleam.toml", "")],
            negative: &[File("mix.exs", "")],
        },
        DetectorFixture {
            catalog_id: "stack",
            expected_id: "stack",
            category: Ecosystem,
            positive: &[File("stack.yaml", "")],
            negative: &[File("stack.yaml.lock", "")],
        },
        DetectorFixture {
            catalog_id: "cabal",
            expected_id: "cabal",
            category: Ecosystem,
            positive: &[File("demo.cabal", "")],
            negative: &[File("stack.yaml", "")],
        },
        DetectorFixture {
            catalog_id: "dune",
            expected_id: "dune",
            category: Ecosystem,
            positive: &[File("dune-project", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "opam",
            expected_id: "opam",
            category: Ecosystem,
            positive: &[File("demo.opam", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "racket",
            expected_id: "racket",
            category: Ecosystem,
            positive: &[File("info.rkt", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "purescript",
            expected_id: "purescript",
            category: Ecosystem,
            positive: &[File("spago.yaml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "julia",
            expected_id: "julia",
            category: Ecosystem,
            positive: &[File("Project.toml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "r",
            expected_id: "r",
            category: Ecosystem,
            positive: &[File("DESCRIPTION", "Package: demo\n")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "matlab",
            expected_id: "matlab",
            category: Ecosystem,
            positive: &[File("model.prj", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "quarto",
            expected_id: "quarto",
            category: Ecosystem,
            positive: &[File("_quarto.yml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "zig",
            expected_id: "zig",
            category: Ecosystem,
            positive: &[File("build.zig", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "odin",
            expected_id: "odin",
            category: Ecosystem,
            positive: &[File("ols.json", "{}")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "nimble",
            expected_id: "nimble",
            category: Ecosystem,
            positive: &[File("demo.nimble", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "dub",
            expected_id: "dub",
            category: Ecosystem,
            positive: &[File("dub.json", "{}")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "v",
            expected_id: "v",
            category: Ecosystem,
            positive: &[File("v.mod", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "crystal",
            expected_id: "crystal",
            category: Ecosystem,
            positive: &[File("shard.yml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "luarocks",
            expected_id: "luarocks",
            category: Ecosystem,
            positive: &[File("demo-1.0-1.rockspec", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "cpan",
            expected_id: "cpan",
            category: Ecosystem,
            positive: &[File("cpanfile", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "elm",
            expected_id: "elm",
            category: Ecosystem,
            positive: &[File("elm.json", "{}")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "pub",
            expected_id: "pub",
            category: Ecosystem,
            positive: &[File("pubspec.yaml", "name: demo\n")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "debian",
            expected_id: "debian",
            category: Ecosystem,
            positive: &[File("debian/control", "Source: demo\n")],
            negative: &[Dir("debian")],
        },
        DetectorFixture {
            catalog_id: "emacs",
            expected_id: "emacs",
            category: Ecosystem,
            positive: &[File("Eask", "")],
            negative: &[File("README.md", "")],
        },
        // Build Systems
        DetectorFixture {
            catalog_id: "cmake",
            expected_id: "cmake",
            category: BuildSystem,
            positive: &[File("CMakeLists.txt", "")],
            negative: &[File("Makefile", "")],
        },
        DetectorFixture {
            catalog_id: "make",
            expected_id: "make",
            category: BuildSystem,
            positive: &[File("Makefile", "all:\n\techo hi\n")],
            negative: &[File("CMakeLists.txt", "")],
        },
        DetectorFixture {
            catalog_id: "meson",
            expected_id: "meson",
            category: BuildSystem,
            positive: &[File("meson.build", "")],
            negative: &[File("Makefile", "")],
        },
        DetectorFixture {
            catalog_id: "ninja",
            expected_id: "ninja",
            category: BuildSystem,
            positive: &[File("build.ninja", "")],
            negative: &[File("Makefile", "")],
        },
        DetectorFixture {
            catalog_id: "autotools",
            expected_id: "autotools",
            category: BuildSystem,
            positive: &[File("configure.ac", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "scons",
            expected_id: "scons",
            category: BuildSystem,
            positive: &[File("SConstruct", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "xmake",
            expected_id: "xmake",
            category: BuildSystem,
            positive: &[File("xmake.lua", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "gradle",
            expected_id: "gradle",
            category: BuildSystem,
            positive: &[File("build.gradle.kts", "")],
            negative: &[File("pom.xml", "")],
        },
        DetectorFixture {
            catalog_id: "ant",
            expected_id: "ant",
            category: BuildSystem,
            positive: &[File("build.xml", "<project/>")],
            negative: &[File("pom.xml", "")],
        },
        DetectorFixture {
            catalog_id: "xcode",
            expected_id: "xcode",
            category: BuildSystem,
            positive: &[Dir("MyApp.xcodeproj")],
            negative: &[File("MyApp.xcodeproj", "not a dir")],
        },
        DetectorFixture {
            catalog_id: "bazel",
            expected_id: "bazel",
            category: BuildSystem,
            positive: &[File("MODULE.bazel", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "buck2",
            expected_id: "buck2",
            category: BuildSystem,
            positive: &[File(".buckconfig", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "pants",
            expected_id: "pants",
            category: BuildSystem,
            positive: &[File("pants.toml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "please",
            expected_id: "please",
            category: BuildSystem,
            positive: &[File(".plzconfig", "")],
            negative: &[File("README.md", "")],
        },
        // Workspaces
        DetectorFixture {
            catalog_id: "cargo-workspace",
            expected_id: "cargo-workspace",
            category: Workspace,
            positive: &[File("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n")],
            negative: &[File("Cargo.toml", "[package]\nname = \"a\"\n")],
        },
        DetectorFixture {
            catalog_id: "pnpm-workspace",
            expected_id: "pnpm-workspace",
            category: Workspace,
            positive: &[File("pnpm-workspace.yaml", "packages:\n  - packages/*\n")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "npm-workspace",
            expected_id: "npm-workspace",
            category: Workspace,
            positive: &[File("package.json", r#"{"workspaces": ["packages/*"]}"#)],
            negative: &[File(
                "package.json",
                r#"{"description": "mentions \"workspaces\" in prose"}"#,
            )],
        },
        DetectorFixture {
            catalog_id: "go-workspace",
            expected_id: "go-workspace",
            category: Workspace,
            positive: &[File("go.work", "go 1.22\n")],
            negative: &[File("go.mod", "module a\n")],
        },
        DetectorFixture {
            catalog_id: "uv-workspace",
            expected_id: "uv-workspace",
            category: Workspace,
            positive: &[File(
                "pyproject.toml",
                "[tool.uv.workspace]\nmembers = [\"a\"]\n",
            )],
            negative: &[File("pyproject.toml", "[project]\nname = \"a\"\n")],
        },
        DetectorFixture {
            catalog_id: "pdm-workspace",
            expected_id: "pdm-workspace",
            category: Workspace,
            positive: &[File("pyproject.toml", "[tool.pdm.workspace]\n")],
            negative: &[File("pyproject.toml", "[project]\nname = \"a\"\n")],
        },
        DetectorFixture {
            catalog_id: "turborepo",
            expected_id: "turborepo",
            category: Workspace,
            positive: &[File("turbo.json", "{}")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "nx",
            expected_id: "nx",
            category: Workspace,
            positive: &[File("nx.json", "{}")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "rush",
            expected_id: "rush",
            category: Workspace,
            positive: &[File("rush.json", "{}")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "lerna",
            expected_id: "lerna",
            category: Workspace,
            positive: &[File("lerna.json", "{}")],
            negative: &[File("package.json", "{}")],
        },
        // Task Runners
        DetectorFixture {
            catalog_id: "just",
            expected_id: "just",
            category: TaskRunner,
            positive: &[File("justfile", "build:\n\techo hi\n")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "task",
            expected_id: "task",
            category: TaskRunner,
            positive: &[File("Taskfile.yml", "version: '3'\n")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "mise",
            expected_id: "mise",
            category: TaskRunner,
            positive: &[File("mise.toml", "[tasks.test]\nrun = \"echo ok\"\n")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "rake",
            expected_id: "rake",
            category: TaskRunner,
            positive: &[File("Rakefile", "")],
            negative: &[File("Gemfile", "")],
        },
        // Frameworks
        DetectorFixture {
            catalog_id: "nextjs",
            expected_id: "nextjs",
            category: Framework,
            positive: &[File("next.config.mjs", "")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "rails",
            expected_id: "rails",
            category: Framework,
            positive: &[File("Gemfile", ""), File("config/application.rb", "")],
            negative: &[File("Gemfile", "")],
        },
        DetectorFixture {
            catalog_id: "flutter",
            expected_id: "flutter",
            category: Framework,
            positive: &[File(
                "pubspec.yaml",
                "name: app\nflutter:\n  uses-material-design: true\n",
            )],
            negative: &[File("pubspec.yaml", "name: cli\n")],
        },
        DetectorFixture {
            catalog_id: "react-native",
            expected_id: "react-native",
            category: Framework,
            positive: &[
                File("package.json", "{}"),
                File("metro.config.js", ""),
                Dir("ios"),
            ],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "android",
            expected_id: "android",
            category: Framework,
            positive: &[File("app/src/main/AndroidManifest.xml", "<manifest/>")],
            negative: &[File("build.gradle.kts", "")],
        },
        DetectorFixture {
            catalog_id: "unity",
            expected_id: "unity",
            category: Framework,
            positive: &[
                Dir("Assets"),
                File(
                    "ProjectSettings/ProjectVersion.txt",
                    "m_EditorVersion: 2022.3",
                ),
            ],
            negative: &[Dir("Assets")],
        },
        DetectorFixture {
            catalog_id: "unreal",
            expected_id: "unreal",
            category: Framework,
            positive: &[File("Game.uproject", "{}")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "godot",
            expected_id: "godot",
            category: Framework,
            positive: &[File("project.godot", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "mdbook",
            expected_id: "mdbook",
            category: Framework,
            positive: &[File("book.toml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "mkdocs",
            expected_id: "mkdocs",
            category: Framework,
            positive: &[File("mkdocs.yml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "sphinx",
            expected_id: "sphinx",
            category: Framework,
            positive: &[File("docs/conf.py", "")],
            negative: &[Dir("docs")],
        },
        DetectorFixture {
            catalog_id: "hugo",
            expected_id: "hugo",
            category: Framework,
            positive: &[File("hugo.toml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "jekyll",
            expected_id: "jekyll",
            category: Framework,
            positive: &[File("_config.yml", ""), File("Gemfile", "")],
            negative: &[File("_config.yml", "")],
        },
        DetectorFixture {
            catalog_id: "docusaurus",
            expected_id: "docusaurus",
            category: Framework,
            positive: &[File("docusaurus.config.ts", "")],
            negative: &[File("package.json", "{}")],
        },
        DetectorFixture {
            catalog_id: "typst",
            expected_id: "typst",
            category: Framework,
            positive: &[File("typst.toml", "")],
            negative: &[File("README.md", "")],
        },
        // Infrastructure
        DetectorFixture {
            catalog_id: "terraform",
            expected_id: "terraform",
            category: Infrastructure,
            positive: &[File("main.tf", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "opentofu",
            expected_id: "opentofu",
            category: Infrastructure,
            positive: &[File("main.tofu", "")],
            negative: &[File("main.tf", "")],
        },
        DetectorFixture {
            catalog_id: "terragrunt",
            expected_id: "terragrunt",
            category: Infrastructure,
            positive: &[File("terragrunt.hcl", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "pulumi",
            expected_id: "pulumi",
            category: Infrastructure,
            positive: &[File("Pulumi.yaml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "ansible",
            expected_id: "ansible",
            category: Infrastructure,
            positive: &[File("ansible.cfg", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "helm",
            expected_id: "helm",
            category: Infrastructure,
            positive: &[File("Chart.yaml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "kubernetes",
            expected_id: "kubernetes",
            category: Infrastructure,
            positive: &[File("kustomization.yaml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "docker",
            expected_id: "docker",
            category: Infrastructure,
            positive: &[File("Dockerfile", "FROM scratch\n")],
            negative: &[File(".dockerignore", "")],
        },
        DetectorFixture {
            catalog_id: "docker-compose",
            expected_id: "docker-compose",
            category: Infrastructure,
            positive: &[File("compose.yaml", "services: {}\n")],
            negative: &[File("Dockerfile", "")],
        },
        DetectorFixture {
            catalog_id: "devcontainer",
            expected_id: "devcontainer",
            category: Infrastructure,
            positive: &[Dir(".devcontainer")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "nix",
            expected_id: "nix",
            category: Infrastructure,
            positive: &[File("flake.nix", "")],
            negative: &[File("flake.lock", "")],
        },
        DetectorFixture {
            catalog_id: "devenv",
            expected_id: "devenv",
            category: Infrastructure,
            positive: &[File("devenv.nix", "")],
            negative: &[File("flake.nix", "")],
        },
        DetectorFixture {
            catalog_id: "devbox",
            expected_id: "devbox",
            category: Infrastructure,
            positive: &[File("devbox.json", "{}")],
            negative: &[File("README.md", "")],
        },
        // Generic
        DetectorFixture {
            catalog_id: "pado",
            expected_id: "pado",
            category: Generic,
            positive: &[File(".pado.toml", "")],
            negative: &[File("README.md", "")],
        },
        DetectorFixture {
            catalog_id: "projectile",
            expected_id: "projectile",
            category: Generic,
            positive: &[File(".projectile", "")],
            negative: &[File("README.md", "")],
        },
    ]
}

#[test]
fn every_builtin_detector_has_positive_and_negative_fixtures() {
    let fixtures = all_fixtures();
    let covered: HashSet<&str> = fixtures.iter().map(|f| f.catalog_id).collect();
    for det in BUILTIN_DETECTORS {
        assert!(
            covered.contains(det.id),
            "built-in detector '{}' is missing from detector_fixtures.rs",
            det.id
        );
    }

    let registry = DetectorRegistry::builtin();
    for fixture in &fixtures {
        let pos_dir = TempDir::new().unwrap();
        apply_ops(pos_dir.path(), fixture.positive);
        let pos = registry.detect(pos_dir.path()).unwrap();
        assert!(
            pos.evidence
                .iter()
                .any(|e| e.id == fixture.expected_id && e.category == fixture.category),
            "expected positive match for '{}' ({:?}) in {:?}",
            fixture.catalog_id,
            fixture.category,
            pos.evidence
        );

        let neg_dir = TempDir::new().unwrap();
        apply_ops(neg_dir.path(), fixture.negative);
        let neg = registry.detect(neg_dir.path()).unwrap();
        assert!(
            !neg.evidence
                .iter()
                .any(|e| e.id == fixture.expected_id && e.category == fixture.category),
            "unexpected positive match for '{}' ({:?}) on negative fixture: {:?}",
            fixture.catalog_id,
            fixture.category,
            neg.evidence
        );
    }
}

#[test]
fn polyglot_project_separates_dimensions_without_false_positives() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"engine\"\n").unwrap();
    fs::write(root.join("Makefile"), "all:\n\tcargo build\n").unwrap();
    fs::write(root.join("Dockerfile"), "FROM rust:latest\n").unwrap();
    fs::write(root.join("package.json"), r#"{"name": "frontend"}"#).unwrap();

    let det = detect_project(root).unwrap();
    assert_eq!(det.vcs, Some(libpado::Vcs::Git));
    assert!(det.has_ecosystem("cargo"));
    assert!(det.has_ecosystem("node"));
    assert!(det.has_build_system("make"));
    assert!(det.has_infrastructure("docker"));

    // Legacy ProjectType must NOT misclassify a Rust+Makefile repo as C.
    let legacy = detect_project_types(root);
    assert!(legacy.contains(&ProjectType::Rust));
    assert!(!legacy.contains(&ProjectType::C));
}

#[test]
fn gradle_does_not_misclassify_as_java_and_bazel_recognizes_module_bazel() {
    let gradle_dir = TempDir::new().unwrap();
    fs::write(gradle_dir.path().join("build.gradle.kts"), "").unwrap();
    let det = detect_project(gradle_dir.path()).unwrap();
    assert!(det.has_build_system("gradle"));
    assert!(!detect_project_types(gradle_dir.path()).contains(&ProjectType::Java));

    let bazel_dir = TempDir::new().unwrap();
    fs::write(bazel_dir.path().join("MODULE.bazel"), "").unwrap();
    let bdet = detect_project(bazel_dir.path()).unwrap();
    assert!(bdet.has_build_system("bazel"));
    assert!(detect_project_types(bazel_dir.path()).contains(&ProjectType::Bazel));
}

#[test]
fn user_defined_detectors_support_all_files_and_commands_and_disabling() {
    let mut commands = BTreeMap::new();
    commands.insert(
        "build".to_string(),
        vec!["jai".to_string(), "build.jai".to_string()],
    );

    let user_detectors = vec![
        DetectorDefinition {
            id: "jai".to_string(),
            category: DetectorCategory::Ecosystem,
            root_marker: true,
            enabled: true,
            priority: 100,
            match_rule: MatchRule {
                all_files: vec!["build.jai".to_string(), "main.jai".to_string()],
                ..Default::default()
            },
            commands,
            shell_commands: BTreeMap::new(),
            source: libpado::DetectorSource::UserConfig,
        },
        DetectorDefinition {
            id: "docker".to_string(),
            category: DetectorCategory::Infrastructure,
            root_marker: false,
            enabled: false,
            priority: 50,
            match_rule: MatchRule::default(),
            commands: BTreeMap::new(),
            shell_commands: BTreeMap::new(),
            source: libpado::DetectorSource::UserConfig,
        },
    ];

    let reg = DetectorRegistry::with_user_config(&user_detectors, &BTreeMap::new()).unwrap();

    // Positive: both build.jai and main.jai present; Dockerfile ignored because docker disabled.
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("build.jai"), "").unwrap();
    fs::write(tmp.path().join("main.jai"), "").unwrap();
    fs::write(tmp.path().join("Dockerfile"), "").unwrap();

    let entries = RootEntries::scan(tmp.path()).unwrap();
    assert!(reg.is_project_root(tmp.path(), &entries, &[]));
    let res = reg.detect_from_entries(tmp.path(), &entries);
    assert!(res.has_ecosystem("jai"));
    assert!(!res.has_infrastructure("docker"));
    assert!(
        reg.find_command_for(tmp.path(), &entries, "build")
            .is_some()
    );

    // Negative: only build.jai present -> all_files must NOT match.
    let partial = TempDir::new().unwrap();
    fs::write(partial.path().join("build.jai"), "").unwrap();
    let p_entries = RootEntries::scan(partial.path()).unwrap();
    assert!(!reg.is_project_root(partial.path(), &p_entries, &[]));
    assert!(
        !reg.detect_from_entries(partial.path(), &p_entries)
            .has_ecosystem("jai")
    );
}

#[test]
fn auxiliary_entries_never_establish_project_root() {
    for file in [
        ".editorconfig",
        "Cargo.lock",
        "package-lock.json",
        "Dockerfile",
    ] {
        let tmp = TempDir::new().unwrap();
        fs::write(tmp.path().join(file), "").unwrap();
        assert!(
            !is_project_root(tmp.path()),
            "{file} must not be a root marker"
        );
        let entries = RootEntries::scan(tmp.path()).unwrap();
        assert!(
            !DetectorRegistry::builtin().is_project_root(tmp.path(), &entries, &[]),
            "registry: {file} must not be a root marker"
        );
    }
}

#[test]
fn level2_task_discovery_parses_package_json_just_taskfile_mise_and_makefile() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    fs::write(
        root.join("package.json"),
        r#"{"name":"web","scripts":{"dev":"vite","format":"prettier -w ."}}"#,
    )
    .unwrap();
    fs::write(
        root.join("justfile"),
        "ci:\n\tcargo test\n_private:\n\techo skip\n",
    )
    .unwrap();
    fs::write(
        root.join("Taskfile.yml"),
        "version: '3'\ntasks:\n  release:\n    cmds:\n      - echo rel\n",
    )
    .unwrap();
    fs::write(
        root.join("mise.toml"),
        "[tasks.bench]\nrun = \"cargo bench\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Makefile"),
        "VAR := 1\n.PHONY: clean\nclean:\n\trm -rf dist\n",
    )
    .unwrap();

    let entries = RootEntries::scan(root).unwrap();
    let tasks = libpado::discover_tasks(root, &entries);
    let names: Vec<&str> = tasks.iter().map(|t| t.action.as_str()).collect();
    assert!(names.contains(&"dev"));
    assert!(names.contains(&"format"));
    assert!(names.contains(&"ci"));
    assert!(!names.contains(&"_private"));
    assert!(names.contains(&"release"));
    assert!(names.contains(&"bench"));
    assert!(names.contains(&"clean"));
}

#[test]
fn expanded_workspace_parsers_resolve_go_work_and_gradle() {
    let go_ws = TempDir::new().unwrap();
    fs::create_dir_all(go_ws.path().join("svc-a")).unwrap();
    fs::create_dir_all(go_ws.path().join("svc-b")).unwrap();
    fs::write(
        go_ws.path().join("go.work"),
        "go 1.22\n\nuse (\n\t./svc-a\n\t./svc-b\n)\n",
    )
    .unwrap();
    let layout = libpado::inspect_workspace(go_ws.path()).unwrap();
    let names: Vec<&str> = layout
        .declared_members
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, vec!["svc-a", "svc-b"]);

    let gradle_ws = TempDir::new().unwrap();
    fs::create_dir_all(gradle_ws.path().join("app")).unwrap();
    fs::create_dir_all(gradle_ws.path().join("core/lib")).unwrap();
    fs::write(
        gradle_ws.path().join("settings.gradle.kts"),
        "rootProject.name = \"demo\"\ninclude(\":app\", \":core:lib\")\n",
    )
    .unwrap();
    let glayout = libpado::inspect_workspace(gradle_ws.path()).unwrap();
    let gnames: Vec<&str> = glayout
        .declared_members
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(gnames, vec!["app", "lib"]);
}
