use anyhow::{Context, Result};
use libpado::{
    BuildSystem, DirtyStatus, HistoryStats, ProjectConfig, RootEntries, StatusOptions, VcsMetadata,
    find_project_root, find_workspace_root, inspect_project_root_with_entries, vcs,
};
use serde::Serialize;
use std::env;
use std::io::IsTerminal;

use crate::ascii::{color_palette_line, is_non_code_language, render_side_by_side, select_logo};
use crate::utils::{create_percentage_bar, format_time_ago};
use padofetch::stats::{LanguageStats, get_language_stats};

pub struct InfoOptions {
    pub no_color: bool,
    pub no_ascii: bool,
    pub ascii: Option<String>,
    pub json: bool,
    pub workspace: bool,
    pub dirty: bool,
    pub untracked: bool,
    pub history: bool,
}

#[derive(Serialize)]
struct VcsInfoJson {
    #[serde(flatten)]
    metadata: VcsMetadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<DirtyStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<HistoryStats>,
}

#[derive(Serialize)]
struct InfoJson {
    name: String,
    root: String,
    types: Vec<&'static str>,
    build_system: String,
    monorepo: bool,
    workspace_kind: Option<&'static str>,
    polyglot: Vec<String>,
    subprojects: Vec<String>,
    file_count: usize,
    total_lines: usize,
    total_code: usize,
    total_comments: usize,
    total_blanks: usize,
    languages: Vec<LanguageStats>,
    vcs: Option<VcsInfoJson>,
}

fn compute_polyglot(languages: &[LanguageStats]) -> Vec<String> {
    let prog_langs: Vec<&LanguageStats> = languages
        .iter()
        .filter(|l| !is_non_code_language(l.kind) && l.lines > 0)
        .collect();
    let total_prog_lines: usize = prog_langs.iter().map(|l| l.lines).sum();
    if total_prog_lines == 0 {
        return Vec::new();
    }

    let significant: Vec<String> = prog_langs
        .into_iter()
        .filter_map(|l| {
            let pct = (l.lines as f64 / total_prog_lines as f64) * 100.0;
            if pct >= 15.0 {
                Some(format!("{} ({:.0}%)", l.name, pct))
            } else {
                None
            }
        })
        .collect();

    if significant.len() >= 2 {
        significant
    } else {
        Vec::new()
    }
}

pub fn run_info(opts: InfoOptions) -> Result<()> {
    let cwd = env::current_dir().context("failed to get current directory")?;
    let root = if opts.workspace {
        find_workspace_root(&cwd).context("no project or workspace root found")?
    } else {
        find_project_root(&cwd).context("no project root found")?
    };

    let entries = RootEntries::scan(&root).context("failed to read project root")?;
    let info =
        inspect_project_root_with_entries(&root, &entries).context("failed to inspect project")?;
    let override_cfg = ProjectConfig::load(&info.root)
        .ok()
        .flatten()
        .unwrap_or_default();

    let project_name = info
        .root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();

    let build_sys = BuildSystem::detect_from_entries(&entries);
    let build_label = build_sys.as_str();
    let lang_stats = get_language_stats(&info.root).ok();

    let vcs_root_and_kind = info
        .vcs
        .map(|kind| (info.root.clone(), kind))
        .or_else(|| vcs::find_vcs_root(&info.root));

    let vcs_metadata = vcs_root_and_kind
        .as_ref()
        .and_then(|(vcs_root, kind)| vcs::inspect_metadata_for(vcs_root, *kind).ok().flatten());

    let vcs_status = if opts.dirty {
        vcs_root_and_kind.as_ref().and_then(|(vcs_root, kind)| {
            vcs::inspect_status_for(
                vcs_root,
                *kind,
                StatusOptions {
                    include_untracked: opts.untracked,
                },
            )
            .ok()
            .flatten()
        })
    } else {
        None
    };

    let vcs_history = if opts.history {
        vcs_root_and_kind
            .as_ref()
            .and_then(|(vcs_root, kind)| vcs::inspect_history_for(vcs_root, *kind).ok().flatten())
    } else {
        None
    };

    let langs_slice = lang_stats
        .as_ref()
        .map(|s| s.languages.as_slice())
        .unwrap_or(&[]);
    let polyglot = compute_polyglot(langs_slice);
    let workspace_kind_str = info.workspace_kind.as_ref().map(|k| k.as_str());

    if opts.json {
        let vcs_json = vcs_metadata.map(|metadata| VcsInfoJson {
            metadata,
            status: vcs_status,
            history: vcs_history,
        });
        let payload = InfoJson {
            name: project_name,
            root: info.root.display().to_string(),
            types: info.project_types.iter().map(|t| t.as_str()).collect(),
            build_system: build_label.to_string(),
            monorepo: info.monorepo || override_cfg.workspace == Some(true),
            workspace_kind: workspace_kind_str,
            polyglot,
            subprojects: info
                .subprojects
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            file_count: info.file_count,
            total_lines: lang_stats.as_ref().map(|s| s.total_lines).unwrap_or(0),
            total_code: lang_stats.as_ref().map(|s| s.total_code).unwrap_or(0),
            total_comments: lang_stats.as_ref().map(|s| s.total_comments).unwrap_or(0),
            total_blanks: lang_stats.as_ref().map(|s| s.total_blanks).unwrap_or(0),
            languages: lang_stats.map(|s| s.languages).unwrap_or_default(),
            vcs: vcs_json,
        };
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    let no_color_env = env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let use_color = !opts.no_color && !no_color_env && std::io::stdout().is_terminal();

    let lang_override = opts.ascii.as_deref().or(override_cfg.language.as_deref());
    let logo = select_logo(&info.project_types, langs_slice, lang_override);
    let accent = logo.colors.first().copied().unwrap_or("\x1b[1;36m");
    let bold = if use_color { "\x1b[1m" } else { "" };
    let reset = if use_color { "\x1b[0m" } else { "" };
    let key_style = if use_color { accent } else { "" };

    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("{bold}{key_style}{project_name}{reset}"));
    lines.push("-".repeat(project_name.len().max(12)));
    lines.push(format!("{key_style}Root:{reset} {}", info.root.display()));

    let types_str = if info.project_types.is_empty() {
        "unknown".to_string()
    } else {
        info.project_types
            .iter()
            .map(|t| t.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    lines.push(format!("{key_style}Type(s):{reset} {types_str}"));

    if build_sys != BuildSystem::Unknown {
        lines.push(format!("{key_style}Build:{reset} {build_label}"));
    }

    if let Some(ref kind) = info.workspace_kind {
        let mut names: Vec<String> = info
            .subprojects
            .iter()
            .take(5)
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .collect();
        if info.subprojects.len() > 5 {
            names.push(format!("+{} more", info.subprojects.len() - 5));
        }
        if names.is_empty() {
            lines.push(format!("{key_style}Workspace:{reset} {}", kind.as_str()));
        } else {
            lines.push(format!(
                "{key_style}Workspace:{reset} {} ({} subprojects: {})",
                kind.as_str(),
                info.subprojects.len(),
                names.join(", ")
            ));
        }
    } else if let Ok(ws_root) = find_workspace_root(&info.root)
        && ws_root != info.root
        && let Some(ws_kind) = libpado::detect_workspace_kind(&ws_root)
    {
        let ws_name = ws_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace");
        lines.push(format!(
            "{key_style}Workspace:{reset} member of {ws_name} ({})",
            ws_kind.as_str()
        ));
    } else if override_cfg.workspace == Some(true) {
        lines.push(format!("{key_style}Workspace:{reset} custom"));
    }

    if !polyglot.is_empty() {
        lines.push(format!(
            "{key_style}Polyglot:{reset} {}",
            polyglot.join(" · ")
        ));
    }

    if let Some(ref meta) = vcs_metadata {
        let mut parts = Vec::new();
        if let Some(ref rev) = meta.revision {
            parts.push(rev.summary());
        }
        if let Some(ref status) = vcs_status {
            let label = match (status.tracked_dirty, status.has_untracked) {
                (true, Some(true)) => "dirty+untracked",
                (true, _) => "dirty",
                (false, Some(true)) => "untracked",
                (false, _) => "clean",
            };
            parts.push(format!("[{label}]"));
        }
        if let Some(ref hist) = vcs_history {
            parts.push(format!("{} commits", hist.total_commits));
        }
        if let Some(ts) = meta.head_timestamp {
            parts.push(format_time_ago(ts));
        }
        if parts.is_empty() {
            lines.push(format!(
                "{key_style}VCS:{reset} {}",
                meta.vcs.display_name()
            ));
        } else {
            lines.push(format!(
                "{key_style}{}:{reset} {}",
                meta.vcs.display_name(),
                parts.join(" · ")
            ));
        }

        if let Some(ref remote) = meta.remote_url {
            lines.push(format!("{key_style}Remote:{reset} {remote}"));
        }

        if let Some(ref hist) = vcs_history
            && !hist.contributors.is_empty()
        {
            let top: Vec<String> = hist
                .contributors
                .iter()
                .take(3)
                .map(|c| format!("{} ({})", c.name, c.commits))
                .collect();
            lines.push(format!("{key_style}Authors:{reset} {}", top.join(", ")));
        }
    }

    lines.push(format!("{key_style}Files:{reset} {}", info.file_count));

    if let Some(ref stats) = lang_stats {
        if stats.total_lines > 0 {
            lines.push(format!(
                "{key_style}Lines:{reset} {} ({} code / {} comments / {} blanks)",
                stats.total_lines, stats.total_code, stats.total_comments, stats.total_blanks
            ));
        }
        if !stats.languages.is_empty() {
            lines.push(format!("{key_style}Languages:{reset}"));
            for lang in stats.languages.iter().take(5) {
                let pct = if stats.total_lines > 0 {
                    (lang.lines as f64 / stats.total_lines as f64) * 100.0
                } else {
                    0.0
                };
                let bar = create_percentage_bar(pct, 12);
                lines.push(format!(
                    "  {:<11} {} {:>5.1}% ({} lines)",
                    lang.name, bar, pct, lang.lines
                ));
            }
        }
    }

    if use_color {
        lines.push(String::new());
        lines.push(color_palette_line());
    }

    println!();
    if opts.no_ascii {
        for line in &lines {
            println!("{line}");
        }
    } else {
        print!("{}", render_side_by_side(logo, &lines, use_color));
    }
    println!();

    Ok(())
}
