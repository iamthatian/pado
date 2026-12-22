use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::path::Path;

const DEFINITION_FILES: &[&str] = &[
    "definitions/ecosystems.toml",
    "definitions/build-systems.toml",
    "definitions/workspaces.toml",
    "definitions/task-runners.toml",
    "definitions/frameworks.toml",
    "definitions/infrastructure.toml",
    "definitions/generic.toml",
];

#[derive(Debug, Deserialize)]
struct CatalogFile {
    #[serde(default)]
    detectors: Vec<RawDetector>,
}

#[derive(Debug, Deserialize)]
struct RawDetector {
    id: String,
    category: String,
    #[serde(default)]
    root_marker: bool,
    #[serde(default)]
    priority: i32,
    #[serde(rename = "match")]
    match_rule: RawMatchRule,
    #[serde(default)]
    commands: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
struct RawMatchRule {
    #[serde(default)]
    any_files: Vec<String>,
    #[serde(default)]
    all_files: Vec<String>,
    #[serde(default)]
    any_directories: Vec<String>,
    #[serde(default)]
    all_directories: Vec<String>,
    #[serde(default)]
    any_subpaths: Vec<String>,
    #[serde(default)]
    all_subpaths: Vec<String>,
    #[serde(default)]
    not_files: Vec<String>,
    #[serde(default)]
    not_directories: Vec<String>,
    #[serde(default)]
    manifest: Vec<RawManifestPredicate>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum RawManifestPredicate {
    JsonHas {
        file: String,
        path: String,
    },
    TomlHas {
        file: String,
        path: String,
    },
    TomlEq {
        file: String,
        path: String,
        value: String,
    },
    YamlHas {
        file: String,
        path: String,
    },
}

fn validate_id(id: &str) {
    assert!(!id.is_empty(), "detector id must not be empty");
    let bytes = id.as_bytes();
    assert!(
        bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit(),
        "detector id '{id}' must start with lowercase ASCII letter or digit"
    );
    assert!(
        bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_'),
        "detector id '{id}' contains invalid characters"
    );
}

fn category_variant(cat: &str) -> &'static str {
    match cat {
        "ecosystem" => "DetectorCategory::Ecosystem",
        "build-system" => "DetectorCategory::BuildSystem",
        "task-runner" => "DetectorCategory::TaskRunner",
        "framework" => "DetectorCategory::Framework",
        "infrastructure" => "DetectorCategory::Infrastructure",
        "workspace" => "DetectorCategory::Workspace",
        "vcs" => "DetectorCategory::Vcs",
        "language" => "DetectorCategory::Language",
        "generic" => "DetectorCategory::Generic",
        other => panic!("unknown detector category '{other}'"),
    }
}

fn emit_str_slice(items: &[String]) -> String {
    if items.is_empty() {
        return "&[]".to_string();
    }
    let inner: Vec<String> = items.iter().map(|s| format!("{s:?}")).collect();
    format!("&[{}]", inner.join(", "))
}

fn emit_manifest_slice(items: &[RawManifestPredicate]) -> String {
    if items.is_empty() {
        return "&[]".to_string();
    }
    let mut parts = Vec::with_capacity(items.len());
    for item in items {
        let code = match item {
            RawManifestPredicate::JsonHas { file, path } => {
                format!("StaticManifestPredicate::JsonHas {{ file: {file:?}, path: {path:?} }}")
            }
            RawManifestPredicate::TomlHas { file, path } => {
                format!("StaticManifestPredicate::TomlHas {{ file: {file:?}, path: {path:?} }}")
            }
            RawManifestPredicate::TomlEq { file, path, value } => {
                format!(
                    "StaticManifestPredicate::TomlEq {{ file: {file:?}, path: {path:?}, value: {value:?} }}"
                )
            }
            RawManifestPredicate::YamlHas { file, path } => {
                format!("StaticManifestPredicate::YamlHas {{ file: {file:?}, path: {path:?} }}")
            }
        };
        parts.push(code);
    }
    format!("&[{}]", parts.join(", "))
}

fn emit_commands_slice(cmds: &BTreeMap<String, Vec<String>>) -> String {
    if cmds.is_empty() {
        return "&[]".to_string();
    }
    let mut parts = Vec::with_capacity(cmds.len());
    for (action, argv) in cmds {
        assert!(
            !argv.is_empty(),
            "command '{action}' must have at least a program name"
        );
        let program = &argv[0];
        let args = emit_str_slice(&argv[1..]);
        parts.push(format!("({action:?}, {program:?}, {args})"));
    }
    format!("&[{}]", parts.join(", "))
}

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let manifest_path = Path::new(&manifest_dir);
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    let dest_path = Path::new(&out_dir).join("builtin_detectors.rs");

    let mut seen_ids = HashSet::new();
    let mut entries_code = String::new();

    for rel in DEFINITION_FILES {
        println!("cargo:rerun-if-changed={rel}");
        let full = manifest_path.join(rel);
        let content = fs::read_to_string(&full)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", full.display()));
        let catalog: CatalogFile = toml::from_str(&content)
            .unwrap_or_else(|e| panic!("failed to parse {}: {e}", full.display()));

        for det in catalog.detectors {
            validate_id(&det.id);
            assert!(
                seen_ids.insert(det.id.clone()),
                "duplicate detector id '{}' in {rel}",
                det.id
            );

            let cat = category_variant(&det.category);
            let m = &det.match_rule;
            entries_code.push_str(&format!(
                "    StaticDetectorDef {{\n\
                 \x20       id: {:?},\n\
                 \x20       category: {cat},\n\
                 \x20       root_marker: {},\n\
                 \x20       priority: {},\n\
                 \x20       any_files: {},\n\
                 \x20       all_files: {},\n\
                 \x20       any_directories: {},\n\
                 \x20       all_directories: {},\n\
                 \x20       any_subpaths: {},\n\
                 \x20       all_subpaths: {},\n\
                 \x20       not_files: {},\n\
                 \x20       not_directories: {},\n\
                 \x20       manifest: {},\n\
                 \x20       commands: {},\n\
                 \x20   }},\n",
                det.id,
                det.root_marker,
                det.priority,
                emit_str_slice(&m.any_files),
                emit_str_slice(&m.all_files),
                emit_str_slice(&m.any_directories),
                emit_str_slice(&m.all_directories),
                emit_str_slice(&m.any_subpaths),
                emit_str_slice(&m.all_subpaths),
                emit_str_slice(&m.not_files),
                emit_str_slice(&m.not_directories),
                emit_manifest_slice(&m.manifest),
                emit_commands_slice(&det.commands),
            ));
        }
    }

    let generated = format!(
        "// @generated by libpado/build.rs from libpado/definitions/*.toml\n\
         pub static BUILTIN_DETECTORS: &[StaticDetectorDef] = &[\n\
         {entries_code}\
         ];\n"
    );

    fs::write(&dest_path, generated).expect("failed to write builtin_detectors.rs");
}
