use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

fn run_pado(args: &[&str], cwd: &Path, data_dir: &Path, config_dir: &Path) -> Output {
    Command::new(pado_bin())
        .args(args)
        .current_dir(cwd)
        .env("PADO_DATA_DIR", data_dir)
        .env("PADO_CONFIG_DIR", config_dir)
        .output()
        .expect("failed to run pado binary")
}

#[test]
fn test_custom_project_types_actions_and_search_presets_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let cfg = tmp.path().join("config");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&cfg).unwrap();

    fs::write(
        cfg.join("config.toml"),
        r#"
[project_types.jai]
markers = ["build.jai"]

[project_types.jai.commands]
build = "jai build.jai"

[search.presets.unchecked]
pattern = '^[ \t]*(?:[-*+]|\d+\.)[ \t]+\[ \]'
include = ["**/*.md"]
"#,
    )
    .unwrap();

    let proj = tmp.path().join("engine");
    fs::create_dir_all(proj.join("src")).unwrap();
    fs::write(proj.join("build.jai"), "// TODO(ian): optimize build\n").unwrap();
    fs::write(
        proj.join("src/main.rs"),
        "// FIXME: handle overflow\n// todo: lowercase ignored\nlet TODO_COUNT = 5;\n",
    )
    .unwrap();
    fs::write(
        proj.join("NOTES.md"),
        "- [ ] Implement migration\n- [x] Done\n",
    )
    .unwrap();
    fs::write(
        proj.join(".pado.toml"),
        "[commands]\nverify = \"./scripts/verify.sh\"\n",
    )
    .unwrap();

    // 1. `pado type` detects custom `jai` project type.
    let type_out = run_pado(&["type"], &proj, &data, &cfg);
    assert!(type_out.status.success(), "{:?}", type_out);
    assert_eq!(String::from_utf8_lossy(&type_out.stdout).trim(), "jai");

    // 2. `pado actions --format json` lists both `.pado.toml` verify and `project_types.jai` build.
    let actions_out = run_pado(&["actions", "--format", "json"], &proj, &data, &cfg);
    assert!(actions_out.status.success(), "{:?}", actions_out);
    let actions: Vec<serde_json::Value> = serde_json::from_slice(&actions_out.stdout).unwrap();
    assert!(
        actions
            .iter()
            .any(|a| a["name"] == "verify" && a["source"] == ".pado.toml")
    );
    assert!(actions.iter().any(|a| {
        a["name"] == "build"
            && a["command"] == "jai build.jai"
            && (a["source"] == "project_types.jai" || a["source"] == "detector:jai")
    }));

    // 3. `pado action resolve verify --format json` resolves without executing.
    let resolve_out = run_pado(
        &["action", "resolve", "verify", "--format", "json"],
        &proj,
        &data,
        &cfg,
    );
    assert!(resolve_out.status.success(), "{:?}", resolve_out);
    let resolved: serde_json::Value = serde_json::from_slice(&resolve_out.stdout).unwrap();
    assert_eq!(resolved["name"], "verify");
    assert_eq!(resolved["command"], "./scripts/verify.sh");
    assert_eq!(resolved["mode"], "shell");

    // 4. `pado todo --format json` finds case-sensitive colon-terminated TODO and FIXME only.
    let todo_out = run_pado(&["todo", "--format", "json"], &proj, &data, &cfg);
    assert!(todo_out.status.success(), "{:?}", todo_out);
    let todos: Vec<serde_json::Value> = serde_json::from_slice(&todo_out.stdout).unwrap();
    assert_eq!(todos.len(), 2, "todos: {:?}", todos);
    assert_eq!(todos[0]["keyword"], "TODO");
    assert_eq!(todos[1]["keyword"], "FIXME");

    // 5. `pado todo --keyword FIXME --format jsonl` filters to FIXME only.
    let fixme_out = run_pado(
        &["todo", "--keyword", "FIXME", "--format", "jsonl"],
        &proj,
        &data,
        &cfg,
    );
    assert!(fixme_out.status.success(), "{:?}", fixme_out);
    let lines: Vec<&str> = std::str::from_utf8(&fixme_out.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(lines.len(), 1);
    let rec: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(rec["keyword"], "FIXME");

    // 6. `pado search --preset unchecked --format json` finds Markdown checkbox.
    let md_out = run_pado(
        &["search", "--preset", "unchecked", "--format", "json"],
        &proj,
        &data,
        &cfg,
    );
    assert!(md_out.status.success(), "{:?}", md_out);
    let md_matches: Vec<serde_json::Value> = serde_json::from_slice(&md_out.stdout).unwrap();
    assert_eq!(md_matches.len(), 1);
    assert_eq!(md_matches[0]["path"], "NOTES.md");
    assert_eq!(md_matches[0]["preset"], "unchecked");
}
