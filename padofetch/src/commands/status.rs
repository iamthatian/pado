use anyhow::{Context, Result};
use chrono::Utc;
use libpado::{
    CheckState, JsonProjectStore, ProjectFilter, SortOrder, VcsStatusOptions, inspect_vcs_status,
};
use serde::Serialize;
use std::env;
use std::path::PathBuf;

pub struct StatusCliOptions {
    pub all: bool,
    pub tags: Vec<String>,
    pub project_type: Option<String>,
    pub starred: bool,
    pub checkouts: bool,
    pub untracked: bool,
    pub upstream: bool,
    pub json: bool,
    pub workspace: bool,
}

#[derive(Debug, Serialize)]
struct ProjectStatusRow {
    schema_version: u32,
    project: String,
    path: String,
    vcs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    checkout_role: Option<String>,
    revision: Option<String>,
    status: String,
    tracked_dirty: CheckState<bool>,
    has_untracked: CheckState<bool>,
    has_conflicts: CheckState<bool>,
    upstream: CheckState<libpado::UpstreamDivergence>,
}

fn default_registry_path() -> Result<PathBuf> {
    if let Some(override_dir) = env::var_os("PADO_DATA_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(override_dir).join("projects.json"));
    }
    let data_dir = dirs::data_dir().context("could not determine data directory")?;
    Ok(data_dir.join("pado").join("projects.json"))
}

pub fn run_status(opts: StatusCliOptions) -> Result<()> {
    let multi = opts.all || !opts.tags.is_empty() || opts.project_type.is_some() || opts.starred;

    let targets: Vec<(String, PathBuf)> = if multi {
        let store = JsonProjectStore::new(default_registry_path()?);
        let registry = store
            .load_readonly()
            .context("failed to load project registry")?;
        let filter = ProjectFilter {
            exclude: None,
            project_type: opts.project_type.clone(),
            tags: opts.tags.clone(),
            starred_only: opts.starred,
        };
        let now = Utc::now();
        if opts.checkouts {
            registry
                .filter(&filter, SortOrder::Name, now)
                .into_iter()
                .map(|p| (p.name.clone(), p.path.clone()))
                .collect()
        } else {
            registry
                .logical_projects(&filter, SortOrder::Name, now)
                .into_iter()
                .map(|v| (v.name, v.preferred.path.clone()))
                .collect()
        }
    } else {
        let cwd = env::current_dir().context("failed to get current directory")?;
        let root = if opts.workspace {
            libpado::find_workspace_root(&cwd).unwrap_or(cwd)
        } else {
            libpado::find_project_root(&cwd).unwrap_or(cwd)
        };
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project")
            .to_string();
        vec![(name, root)]
    };

    // For `padofetch status`, dirty check is enabled by default unless explicitly skipped,
    // while untracked and upstream remain opt-in for speed.
    let vcs_opts = VcsStatusOptions {
        include_dirty: true,
        include_untracked: opts.untracked,
        include_upstream: opts.upstream,
    };

    let mut rows = Vec::with_capacity(targets.len());
    for (name, path) in targets {
        if !path.exists() {
            rows.push(ProjectStatusRow {
                schema_version: 1,
                project: name,
                path: path.to_string_lossy().into_owned(),
                vcs: None,
                checkout_role: None,
                revision: None,
                status: "Missing".to_string(),
                tracked_dirty: CheckState::Unknown,
                has_untracked: CheckState::Unknown,
                has_conflicts: CheckState::Unknown,
                upstream: CheckState::Unknown,
            });
            continue;
        }

        match inspect_vcs_status(&path, vcs_opts) {
            Ok(Some(report)) => {
                let status_label = match (
                    report.has_conflicts,
                    report.tracked_dirty,
                    report.has_untracked,
                ) {
                    (CheckState::Known(true), _, _) => "Conflict",
                    (_, CheckState::Known(true), _) => "Modified",
                    (_, _, CheckState::Known(true)) => "Untracked",
                    (_, CheckState::Known(false), _) => "Clean",
                    _ => "Unknown",
                };
                rows.push(ProjectStatusRow {
                    schema_version: 1,
                    project: name,
                    path: path.to_string_lossy().into_owned(),
                    vcs: Some(report.vcs.display_name().to_string()),
                    checkout_role: report.checkout_role.map(|r| r.as_str().to_string()),
                    revision: report.revision.map(|r| r.summary()),
                    status: status_label.to_string(),
                    tracked_dirty: report.tracked_dirty,
                    has_untracked: report.has_untracked,
                    has_conflicts: report.has_conflicts,
                    upstream: report.upstream,
                });
            }
            _ => {
                rows.push(ProjectStatusRow {
                    schema_version: 1,
                    project: name,
                    path: path.to_string_lossy().into_owned(),
                    vcs: None,
                    checkout_role: None,
                    revision: None,
                    status: "None".to_string(),
                    tracked_dirty: CheckState::Unsupported,
                    has_untracked: CheckState::Unsupported,
                    has_conflicts: CheckState::Unsupported,
                    upstream: CheckState::Unsupported,
                });
            }
        }
    }

    if opts.json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    if rows.is_empty() {
        eprintln!("No matching projects found.");
        return Ok(());
    }

    println!(
        "{:<20} {:<12} {:<24} {:<10} {}",
        "Project",
        "VCS",
        "Revision",
        "Status",
        if opts.upstream { "Upstream" } else { "" }
    );
    for row in rows {
        let up = match row.upstream {
            CheckState::Known(d) => format!("+{} -{}", d.ahead, d.behind),
            _ => String::new(),
        };
        println!(
            "{:<20} {:<12} {:<24} {:<10} {}",
            row.project,
            row.vcs.as_deref().unwrap_or("-"),
            row.revision.as_deref().unwrap_or("-"),
            row.status,
            up
        );
    }

    Ok(())
}
