use anyhow::{Context, Result};
use pado::{GlobalConfig, is_excluded, load_project_list, normalize_key, save_project_list};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run_import(from: String, path: Option<PathBuf>, merge: bool) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let excludes = config.effective_exclude_dirs();
    let max_age = config.effective_max_age();
    let mut list = load_project_list().context("failed to load project list")?;

    let imported = match from.to_lowercase().as_str() {
        "zoxide" => import_zoxide(
            &mut list,
            path.as_deref(),
            merge,
            &config.markers.additional,
            &excludes,
            max_age,
        )?,
        "projectile" => import_projectile(&mut list, path.as_deref(), merge, &excludes, max_age)?,
        other => {
            anyhow::bail!("unsupported import source '{other}' (expected zoxide or projectile)")
        }
    };

    save_project_list(&list).context("failed to save project list")?;
    println!("Imported {} project(s) from {}", imported, from);
    Ok(())
}

fn import_zoxide(
    list: &mut pado::ProjectList,
    path: Option<&Path>,
    merge: bool,
    additional_markers: &[String],
    excludes: &[String],
    max_age: f64,
) -> Result<usize> {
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

    let mut count = 0;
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
            || is_excluded(&dir, excludes)
        {
            continue;
        }

        let key = normalize_key(&dir);
        if list.projects.contains_key(&key) && !merge {
            continue;
        }

        if list.add_or_bump(dir, score.max(1.0), max_age).is_ok() {
            count += 1;
        }
    }

    Ok(count)
}

fn import_projectile(
    list: &mut pado::ProjectList,
    path: Option<&Path>,
    merge: bool,
    excludes: &[String],
    max_age: f64,
) -> Result<usize> {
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

    let mut count = 0;
    for raw in parse_elisp_strings(&content) {
        let expanded = expand_tilde(&raw);
        let dir = PathBuf::from(expanded.trim_end_matches('/'));
        if !dir.is_dir() || is_excluded(&dir, excludes) {
            continue;
        }
        let key = normalize_key(&dir);
        if list.projects.contains_key(&key) && !merge {
            continue;
        }
        if merge {
            if list.add_or_bump(dir, 1.0, max_age).is_ok() {
                count += 1;
            }
        } else if list.add_project(dir).is_ok() {
            count += 1;
        }
    }

    Ok(count)
}

fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest).to_string_lossy().to_string();
    }
    path.to_string()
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
