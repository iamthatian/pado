//! Example demonstrating `libpado` as a standalone project-management toolkit
//! for editors (HHEX) and agent runtimes (Naru) without depending on any CLI crate.
//!
//! Run with:
//! `cargo run -p libpado --features "config,persistence-json" --example embedder_workflow`

use chrono::Utc;
use libpado::{
    BuildSystem, CommandAction, CommandOrigin, InMemoryProjectStore, Invocation, ProjectMetadata,
    ProjectStore, QueryOptions, detect_project_types, find_project_root, resolve_command,
};
use std::env;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cwd = env::current_dir()?;
    let root = find_project_root(&cwd)?;
    let types = detect_project_types(&root);
    let build_systems = BuildSystem::detect_all(&root);

    println!("Project root:  {}", root.display());
    println!(
        "Ecosystems:    {:?}",
        types.iter().map(|t| t.as_str()).collect::<Vec<_>>()
    );
    println!(
        "Build systems: {:?}",
        build_systems.iter().map(|b| b.as_str()).collect::<Vec<_>>()
    );

    // Register in an in-memory store (or swap for JsonProjectStore::new(path)).
    let store = InMemoryProjectStore::new();
    let now = Utc::now();
    store.update(|registry| {
        registry.record_access(ProjectMetadata::inspect(&root), 1.0, 10_000.0, now);
        Ok(())
    })?;

    let snapshot = store.load()?;
    let matches = snapshot.query(&QueryOptions::default(), now);
    println!("Tracked count: {}", matches.len());

    // Resolve a structured test command and inspect provenance before execution.
    if let Some(spec) = resolve_command(&root, CommandAction::Test, &[])? {
        let trust = match &spec.origin {
            CommandOrigin::Builtin(bs) => format!("built-in ({})", bs.as_str()),
            CommandOrigin::Detector(id) => format!("detector ({id})"),
            CommandOrigin::TaskRunner { runner, .. } => format!("task runner ({runner})"),
            CommandOrigin::CustomProjectType(name) => format!("custom project type ({name})"),
            CommandOrigin::ProjectConfig(cfg) => format!("project config ({})", cfg.display()),
        };
        let mode = match &spec.invocation {
            Invocation::Direct { .. } => "direct argv",
            Invocation::Shell { .. } => "shell script",
        };
        println!(
            "Test plan:     {} [{} | {}]",
            spec.invocation.display_command(),
            mode,
            trust
        );
    }

    Ok(())
}
