//! Configurable project-wide search presets and `pado todo` execution via `ripgrep`.

use anyhow::{Context, Result, bail};
use chrono::Utc;
use libpado::{
    CheckoutRole, ProjectConfig, ProjectFilter, SortOrder, extract_matched_keyword,
    resolve_search_preset,
};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::common::{SilentExit, check_status, resolve_current_root};
use super::output::{
    OUTPUT_SCHEMA_VERSION, OutputFormat, resolve_output_format, write_json, write_jsonl,
    write_paths, write_tsv_rows,
};

pub struct SearchCliArgs {
    pub query: Option<String>,
    pub preset: Option<String>,
    pub keywords: Vec<String>,
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub format: Option<OutputFormat>,
    pub json: bool,
    pub null: bool,
    pub workspace: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchMatchRecord {
    pub schema_version: u32,
    pub project_id: String,
    pub checkout_id: String,
    pub root: String,
    pub path: String,
    pub line: usize,
    pub column: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

struct SearchTarget {
    project_id: String,
    checkout_id: String,
    root: PathBuf,
}

fn resolve_search_targets(
    args: &SearchCliArgs,
    config: &pado::GlobalConfig,
) -> Result<Vec<SearchTarget>> {
    let multi_project =
        args.all || !args.tags.is_empty() || args.project_type.is_some() || args.starred;

    if !multi_project {
        let root = resolve_current_root(config, args.workspace)?;
        let project_id = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project")
            .to_string();
        let checkout_id = libpado::inspect_git_worktree(&root)
            .and_then(|w| {
                if w.role == CheckoutRole::LinkedWorktree {
                    w.worktree_name
                } else {
                    Some("main".to_string())
                }
            })
            .unwrap_or_else(|| "main".to_string());
        return Ok(vec![SearchTarget {
            project_id,
            checkout_id,
            root,
        }]);
    }

    let store = pado::default_project_store().context("failed to resolve project store")?;
    let registry = store
        .load_readonly()
        .context("failed to load project list")?;

    let filter = ProjectFilter {
        exclude: None,
        project_type: args.project_type.clone(),
        tags: args.tags.clone(),
        starred_only: args.starred,
    };

    let logical = registry.logical_projects(&filter, SortOrder::Name, Utc::now());
    let mut targets = Vec::new();
    for view in logical {
        if !view.preferred.path.exists() {
            continue;
        }
        let checkout_id = view
            .preferred
            .worktree_name
            .clone()
            .unwrap_or_else(|| "main".to_string());
        targets.push(SearchTarget {
            project_id: view.name,
            checkout_id,
            root: view.preferred.path.clone(),
        });
    }
    Ok(targets)
}

fn run_rg_json_in_target(
    target: &SearchTarget,
    pattern: &str,
    case_sensitive: bool,
    include: &[String],
    exclude: &[String],
    keywords: &[String],
    preset_name: Option<&str>,
) -> Result<Vec<SearchMatchRecord>> {
    let mut cmd = Command::new("rg");
    cmd.arg("--json")
        .arg("--no-config")
        .arg("--color=never")
        .arg(if case_sensitive {
            "--case-sensitive"
        } else {
            "--ignore-case"
        });

    for glob in include {
        cmd.arg("-g").arg(glob);
    }
    for glob in exclude {
        cmd.arg("-g").arg(format!("!{glob}"));
    }

    cmd.arg("-e")
        .arg(pattern)
        .arg(".")
        .current_dir(&target.root);

    let output = cmd
        .output()
        .context("failed to execute rg - is ripgrep installed?")?;

    // ripgrep exits 0 (matches), 1 (no matches), 2 (error).
    if output.status.code() == Some(2) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "ripgrep error in {}: {}",
            target.root.display(),
            stderr.trim()
        );
    }

    let root_str = target.root.to_string_lossy().into_owned();
    let mut records = Vec::new();

    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("type").and_then(|t| t.as_str()) != Some("match") {
            continue;
        }
        let Some(data) = val.get("data") else {
            continue;
        };

        let raw_path = data
            .pointer("/path/text")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let rel_path = raw_path
            .strip_prefix("./")
            .or_else(|| raw_path.strip_prefix(".\\"))
            .unwrap_or(raw_path)
            .to_string();
        let line_num = data
            .get("line_number")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let line_text = data
            .pointer("/lines/text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim_end_matches(['\r', '\n'])
            .to_string();

        let submatches = data
            .get("submatches")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if submatches.is_empty() {
            records.push(SearchMatchRecord {
                schema_version: OUTPUT_SCHEMA_VERSION,
                project_id: target.project_id.clone(),
                checkout_id: target.checkout_id.clone(),
                root: root_str.clone(),
                path: rel_path,
                line: line_num,
                column: 1,
                keyword: None,
                text: line_text,
                preset: preset_name.map(str::to_string),
            });
        } else {
            for sm in submatches {
                let start_byte = sm.get("start").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let matched_str = sm
                    .pointer("/match/text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let keyword = extract_matched_keyword(matched_str, keywords, case_sensitive);
                records.push(SearchMatchRecord {
                    schema_version: OUTPUT_SCHEMA_VERSION,
                    project_id: target.project_id.clone(),
                    checkout_id: target.checkout_id.clone(),
                    root: root_str.clone(),
                    path: rel_path.clone(),
                    line: line_num,
                    column: start_byte + 1,
                    keyword,
                    text: line_text.clone(),
                    preset: preset_name.map(str::to_string),
                });
            }
        }
    }

    Ok(records)
}

pub fn run_search(args: SearchCliArgs) -> Result<()> {
    let fmt = resolve_output_format(args.format, args.json, false, args.null)?;
    let config = pado::GlobalConfig::load().unwrap_or_default();

    let is_passthrough_raw = args.preset.is_none()
        && !args.all
        && args.tags.is_empty()
        && args.project_type.is_none()
        && !args.starred
        && fmt == OutputFormat::Text
        && args.keywords.is_empty();

    if is_passthrough_raw {
        let query = args
            .query
            .as_deref()
            .context("search query or --preset is required")?;
        let root = resolve_current_root(&config, args.workspace)?;
        let status = Command::new("rg")
            .arg(query)
            .current_dir(root)
            .status()
            .context("failed to execute rg - is ripgrep installed?")?;
        return check_status(status);
    }

    let targets = resolve_search_targets(&args, &config)?;
    let mut all_matches = Vec::new();

    for target in &targets {
        let project_cfg = ProjectConfig::load(&target.root).ok().flatten();
        let (pattern, case_sensitive, include, exclude, keywords, preset_name) =
            if let Some(ref preset) = args.preset {
                let resolved = resolve_search_preset(
                    preset,
                    Some(&config.search),
                    project_cfg.as_ref().map(|c| &c.search),
                    if args.keywords.is_empty() {
                        None
                    } else {
                        Some(args.keywords.as_slice())
                    },
                )
                .with_context(|| format!("failed to resolve search preset '{preset}'"))?;
                (
                    resolved.pattern,
                    resolved.case_sensitive,
                    resolved.include,
                    resolved.exclude,
                    resolved.keywords,
                    Some(resolved.name),
                )
            } else {
                let q = args
                    .query
                    .clone()
                    .context("search query or --preset is required")?;
                (q, true, Vec::new(), Vec::new(), Vec::new(), None)
            };

        let mut target_matches = run_rg_json_in_target(
            target,
            &pattern,
            case_sensitive,
            &include,
            &exclude,
            &keywords,
            preset_name.as_deref(),
        )?;
        all_matches.append(&mut target_matches);
    }

    // Stable deterministic ordering: project_id -> path -> line -> column.
    all_matches.sort_by(|a, b| {
        a.project_id
            .cmp(&b.project_id)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });

    if all_matches.is_empty() {
        match fmt {
            OutputFormat::Json => {
                let empty: [SearchMatchRecord; 0] = [];
                write_json(&empty)?;
                return Ok(());
            }
            OutputFormat::Jsonl | OutputFormat::Tsv | OutputFormat::Path => return Ok(()),
            OutputFormat::Text => {
                if let Some(ref preset) = args.preset {
                    eprintln!("No matches for preset '{}'.", preset);
                } else {
                    eprintln!("No matches found.");
                }
                return Err(SilentExit(1).into());
            }
        }
    }

    match fmt {
        OutputFormat::Json => write_json(&all_matches),
        OutputFormat::Jsonl => write_jsonl(all_matches),
        OutputFormat::Tsv => write_tsv_rows(all_matches.into_iter().map(|m| {
            vec![
                m.project_id,
                m.path,
                m.line.to_string(),
                m.column.to_string(),
                m.keyword.unwrap_or_default(),
                m.text,
            ]
        })),
        OutputFormat::Path => {
            let mut unique_paths = BTreeSet::new();
            for m in &all_matches {
                let full = Path::new(&m.root).join(&m.path);
                unique_paths.insert(full);
            }
            write_paths(unique_paths, args.null)
        }
        OutputFormat::Text => {
            let multi = targets.len() > 1;
            for m in all_matches {
                let kw_badge = m
                    .keyword
                    .as_deref()
                    .map(|k| format!("[{k}] "))
                    .unwrap_or_default();
                if multi {
                    println!(
                        "{} :: {}:{}:{}: {}{}",
                        m.project_id, m.path, m.line, m.column, kw_badge, m.text
                    );
                } else {
                    println!("{}:{}:{}: {}{}", m.path, m.line, m.column, kw_badge, m.text);
                }
            }
            Ok(())
        }
    }
}
