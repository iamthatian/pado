use anyhow::{Context, Result};
use pado::{ExcludeMatcher, GlobalConfig, expand_tilde};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run_import(from: String, path: Option<PathBuf>, merge: bool) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let excludes = config.exclude_matcher();
    let max_age = config.effective_max_age();

    let entries = match from.to_lowercase().as_str() {
        "zoxide" => collect_zoxide_entries(
            path.as_deref(),
            &config.markers.additional,
            &excludes,
        )?,
        "projectile" => collect_projectile_entries(path.as_deref(), &excludes)?,
        other => {
            anyhow::bail!("unsupported import source '{other}' (expected zoxide or projectile)")
        }
    };

    let store = pado::default_project_store().context("failed to resolve project store")?;
    let now = chrono::Utc::now();
    let imported = libpado::ProjectStore::update(&store, |registry| {
        let mut count = 0;
        for (meta, score_opt) in entries {
            if !merge && registry.contains(&meta.path) {
                continue;
            }
            if let Some(score) = score_opt {
                registry.record_access(meta, score.max(1.0), max_age, now);
            } else if merge {
                registry.record_access(meta, 1.0, max_age, now);
            } else {
                registry.upsert(meta, now);
            }
            count += 1;
        }
        Ok(count)
    })
    .context("failed to update project list")?;

    println!("Imported {} project(s) from {}", imported, from);
    Ok(())
}

fn collect_zoxide_entries(
    path: Option<&Path>,
    additional_markers: &[String],
    excludes: &ExcludeMatcher,
) -> Result<Vec<(libpado::ProjectMetadata, Option<f64>)>> {
    let content = if let Some(file_path) = path {
        fs::read_to_string(file_path)
            .with_context(|| format!("failed to read zoxide export file {}", file_path.display()))?
    } else {
        let output = Command::new("zoxide")
            .args(["query", "-ls"])
            .output()
            .context("failed to run `zoxide query -ls` - pass a file path or install zoxide")?;
        if !output.status.success() {
            anyhow::bail!(
                "zoxide query failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    let mut entries = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(score_str) = parts.next() else {
            continue;
        };
        let Some(raw_path) = parts.next() else {
            continue;
        };
        let Ok(score) = score_str.trim().parse::<f64>() else {
            continue;
        };
        let dir = PathBuf::from(raw_path.trim());
        if !dir.is_dir()
            || !libpado::is_project_root_with_markers(&dir, additional_markers)
            || excludes.matches_lexical(&dir)
        {
            continue;
        }

        let Ok(canon) = dir.canonicalize() else {
            continue;
        };
        if canon != dir && excludes.matches_lexical(&canon) {
            continue;
        }

        entries.push((libpado::ProjectMetadata::inspect(canon), Some(score)));
    }

    Ok(entries)
}

fn collect_projectile_entries(
    path: Option<&Path>,
    excludes: &ExcludeMatcher,
) -> Result<Vec<(libpado::ProjectMetadata, Option<f64>)>> {
    let resolved_path = if let Some(p) = path {
        p.to_path_buf()
    } else {
        let home = dirs::home_dir().context("could not determine home directory")?;
        let emacs_d = home.join(".emacs.d/projectile-bookmarks.eld");
        if emacs_d.exists() {
            emacs_d
        } else {
            home.join(".config/emacs/projectile-bookmarks.eld")
        }
    };

    let content = fs::read_to_string(&resolved_path).with_context(|| {
        format!(
            "failed to read projectile bookmarks at {}",
            resolved_path.display()
        )
    })?;

    let mut entries = Vec::new();
    for raw in parse_elisp_strings(&content) {
        let expanded = expand_tilde(&raw);
        let dir = PathBuf::from(expanded.trim_end_matches('/'));
        if !dir.is_dir() || excludes.matches_lexical(&dir) {
            continue;
        }
        let Ok(canon) = dir.canonicalize() else {
            continue;
        };
        if canon != dir && excludes.matches_lexical(&canon) {
            continue;
        }
        entries.push((libpado::ProjectMetadata::inspect(canon), None));
    }

    Ok(entries)
}

fn parse_elisp_strings(input: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == ';' {
            for c in chars.by_ref() {
                if c == '\n' {
                    break;
                }
            }
            continue;
        }
        if ch == '"' {
            let mut s = String::new();
            let mut escaped = false;
            for c in chars.by_ref() {
                if escaped {
                    s.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    results.push(s);
                    break;
                } else {
                    s.push(c);
                }
            }
        }
    }
    results
}
