# libpado

A synchronous, lightweight, library-first Rust toolkit for project root detection, ecosystem & build-system discovery, file indexing, structured command resolution, and project tracking.

`libpado` is designed to be embedded directly by CLIs (`pado`), editors, agent runtimes, and analytics tools (`padofetch`) without pulling in CLI, TUI, async runtime, or heavyweight analytics dependencies.

## Cargo Features

| Feature | Default | Responsibility |
| --- | --- | --- |
| *(default)* | Yes | Root & workspace detection, ecosystem & multi-build-system detection, discovery, file enumeration, structured built-in command plans, exclusions |
| `config` | No | Strict `.pado.toml` parsing (`ProjectConfig`) and config-aware command resolution (`resolve_command`) |
| `registry` | No | Pure in-memory `ProjectRegistry`, lossless `ProjectId`, deterministic frecency ranking, multi-keyword querying, `ProjectStore` trait, `InMemoryProjectStore` |
| `persistence-json` | No | Explicit-path `JsonProjectStore` with stable sidecar interprocess locking (`<path>.lock`) and durable atomic replacement |
| `vcs-git` | No | Native Git introspection backend powered by `gitoxide` (`gix`) |
| `full` | No | Enables `config`, `registry`, `persistence-json`, and `vcs-git` |

## Architecture

- **`project`** (`detection`, `discovery`, `markers`, `metadata`): Granular root resolution (`find_project_root`, `find_workspace_root`), single-pass `RootEntries::scan`, ecosystem classification (`detect_project_types`), workspace detection (`detect_workspace_kind`), recursive discovery (`discover_projects`, `discover_subprojects`), and opt-in full inspection (`inspect_project`).
- **`index`**: `.gitignore`-aware file enumeration (`list_project_files`).
- **`build` & `command`**: Multi-build-system detection (`BuildSystem::detect_all`) preserving deterministic default priority (`BuildSystem::detect`), plus execution-agnostic `CommandSpec` plans separating `Invocation::Direct` (built-in toolchains) from `Invocation::Shell` (`.pado.toml`) with explicit `CommandOrigin` provenance.
- **`exclude`**: Prefix and glob path exclusions (`ExcludeMatcher::with_home` for explicit home directories, plus `ExcludeMatcher::new` convenience wrapper).
- **`registry`** *(feature `registry`)*: Pure, clock-injected, lossless-path `ProjectRegistry` with deterministic `SortOrder`, zoxide-style frecency scoring, `query_projects`, `InMemoryProjectStore`, and *(feature `persistence-json`)* concurrency-safe `JsonProjectStore`.

## Examples

### Granular Detection & Multi-Build-System Discovery

```rust
use libpado::{BuildSystem, ProjectType, detect_project_types, find_project_root};
use std::path::Path;

let root = find_project_root(Path::new("."))?;
let types: Vec<ProjectType> = detect_project_types(&root);
let build_systems: Vec<BuildSystem> = BuildSystem::detect_all(&root);
```

### Structured Command Plans with Provenance

```rust
use libpado::{CommandAction, CommandOrigin, Invocation, resolve_command};
use std::path::Path;

if let Some(spec) = resolve_command(Path::new("."), CommandAction::Test, &[])? {
    match (&spec.origin, &spec.invocation) {
        (CommandOrigin::Builtin(bs), Invocation::Direct { program, args }) => {
            println!("Built-in {} command: {:?} {:?}", bs.as_str(), program, args);
        }
        (CommandOrigin::ProjectConfig(cfg), Invocation::Shell { script }) => {
            println!("Repo command from {}: {}", cfg.display(), script);
        }
        _ => {}
    }
}
```

### Pure Registry & Transactional JSON Store

```rust
use chrono::Utc;
use libpado::{JsonProjectStore, ProjectMetadata, ProjectStore, QueryOptions};

let store = JsonProjectStore::new("/tmp/pado-projects.json");
let now = Utc::now();

store.update(|registry| {
    registry.record_access(ProjectMetadata::inspect("/path/to/repo"), 1.0, 10_000.0, now);
    Ok(())
})?;

let snapshot = store.load()?;
let matches = snapshot.query(&QueryOptions::default(), now);
```

Run the standalone embedder example:

```sh
cargo run -p libpado --features "config,persistence-json" --example embedder_workflow
```

## License

MIT
