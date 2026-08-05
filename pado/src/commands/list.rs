use anyhow::{Context, Result};
use chrono::Utc;
use std::path::PathBuf;

use super::common::{FzfOptions, FzfOutcome, SilentExit, run_fzf_capture, try_current_root};

fn new_table_for(is_tty: bool, width: Option<u16>) -> comfy_table::Table {
    use comfy_table::{ContentArrangement, Table, presets};

    let mut table = Table::new();
    table.load_style(presets::UTF8_HORIZONTAL_ONLY);
    if is_tty {
        table.set_content_arrangement(ContentArrangement::Dynamic);
        if let Some(w) = width {
            table.set_width(w);
        }
    }
    table
}

fn new_table() -> comfy_table::Table {
    use std::io::IsTerminal;

    new_table_for(std::io::stdout().is_terminal(), None)
}

pub fn run_list(
    json: bool,
    verbose: bool,
    path: bool,
    score: bool,
    sort_by: Option<String>,
    starred: bool,
    project_type: Option<String>,
) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let list = pado::load_project_list().context("failed to load project list")?;

    let sort_order = sort_by.as_ref().unwrap_or(&config.defaults.sort_order);

    let projects: Vec<_> = if starred {
        list.get_starred_projects()
    } else {
        list.get_projects_sorted_by(sort_order)
    }
    .into_iter()
    .filter(|project| match project_type {
        Some(ref ptype) => project.project_type.eq_ignore_ascii_case(ptype),
        None => true,
    })
    .collect();

    if projects.is_empty() {
        if starred {
            eprintln!("No starred projects. Use 'pado star' to star a project.");
        } else if let Some(ref ptype) = project_type {
            eprintln!("No tracked projects matching type '{}'.", ptype);
        } else {
            eprintln!(
                "No projects tracked yet. Use 'pado add' or navigate to a project with 'pado'."
            );
        }
        return Ok(());
    }

    let now = Utc::now();

    if json {
        if starred || project_type.is_some() {
            println!("{}", serde_json::to_string_pretty(&projects)?);
        } else {
            println!("{}", serde_json::to_string_pretty(&list)?);
        }
    } else if path {
        for project in projects {
            if score {
                println!(
                    "{:7.1} {}",
                    project.frecency_score(now),
                    project.path.display()
                );
            } else {
                println!("{}", project.path.display());
            }
        }
    } else if verbose {
        let current_root = try_current_root(&config);

        let mut headers = vec!["", "Name", "Type", "Path", "Accessed", "Count"];
        if score {
            headers.push("Score");
        }
        headers.push("★");

        let mut table = new_table();
        table.set_header(headers);

        for project in projects {
            let last_accessed = project.last_accessed.format("%Y-%m-%d %H:%M").to_string();
            let star = if project.starred { "★" } else { "" };
            let current_marker = if current_root.as_ref() == Some(&project.path) {
                "•"
            } else {
                ""
            };
            let mut row = vec![
                current_marker.to_string(),
                project.name.clone(),
                project.project_type.clone(),
                project.path.display().to_string(),
                last_accessed,
                project.access_count.to_string(),
            ];
            if score {
                row.push(format!("{:.1}", project.frecency_score(now)));
            }
            row.push(star.to_string());
            table.add_row(row);
        }

        println!("{}", table);
    } else {
        let current_root = try_current_root(&config);

        for project in projects {
            let current_marker = if current_root.as_ref() == Some(&project.path) {
                "• "
            } else {
                "  "
            };
            let star = if project.starred { "★ " } else { "" };
            if score {
                println!(
                    "{:7.1} {}{}{}\t{}\t{}",
                    project.frecency_score(now),
                    current_marker,
                    star,
                    project.name,
                    project.project_type,
                    project.path.display()
                );
            } else {
                println!(
                    "{}{}{}\t{}\t{}",
                    current_marker,
                    star,
                    project.name,
                    project.project_type,
                    project.path.display()
                );
            }
        }
    }
    Ok(())
}

pub fn run_recent(limit: Option<usize>) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let list = pado::load_project_list().context("failed to load project list")?;

    let limit = limit.unwrap_or(config.defaults.recent_limit);
    let projects = list.get_recent_projects(limit);

    if projects.is_empty() {
        eprintln!("No projects tracked yet.");
        return Ok(());
    }

    let mut table = new_table();
    table.set_header(vec!["Name", "Type", "Path", "Last Accessed"]);

    for project in projects {
        let last_accessed = pado::format_time_ago(project.last_accessed.timestamp());
        table.add_row(vec![
            &project.name,
            &project.project_type,
            &project.path.display().to_string(),
            &last_accessed,
        ]);
    }

    println!("{}", table);
    Ok(())
}

pub fn run_stats() -> Result<()> {
    let list = pado::load_project_list().context("failed to load project list")?;

    let projects: Vec<_> = list.projects.values().collect();

    if projects.is_empty() {
        eprintln!("No projects tracked yet.");
        return Ok(());
    }

    println!("\nProject Statistics:\n");
    println!("Total projects: {}", projects.len());
    println!(
        "Starred projects: {}",
        projects.iter().filter(|p| p.starred).count()
    );

    let mut sorted_by_access: Vec<_> = projects.clone();
    sorted_by_access.sort_by_key(|a| std::cmp::Reverse(a.access_count));

    println!("\nMost Accessed:");
    for project in sorted_by_access.iter().take(10) {
        let star = if project.starred { "★ " } else { "  " };
        println!(
            "  {}{:<30} {} accesses",
            star, project.name, project.access_count
        );
    }

    let mut sorted_by_time: Vec<_> = projects.clone();
    sorted_by_time.sort_by_key(|a| std::cmp::Reverse(a.last_accessed));

    println!("\nRecently Accessed:");
    for project in sorted_by_time.iter().take(10) {
        let star = if project.starred { "★ " } else { "  " };
        let time_ago = pado::format_time_ago(project.last_accessed.timestamp());
        println!("  {}{:<30} {}", star, project.name, time_ago);
    }

    let mut type_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for project in &projects {
        *type_counts.entry(project.project_type.clone()).or_insert(0) += 1;
    }

    println!("\nProject Types:");
    let mut types: Vec<_> = type_counts.iter().collect();
    types.sort_by(|a, b| b.1.cmp(a.1));
    for (ptype, count) in types {
        println!("  {:<15} {}", ptype, count);
    }

    println!();
    Ok(())
}

pub fn run_switch(recent: bool, starred: bool, print_only: bool) -> Result<()> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    let list = pado::load_project_list().context("failed to load project list")?;

    let projects = if starred {
        list.get_starred_projects()
    } else if recent {
        list.get_recent_projects(config.defaults.recent_limit)
    } else {
        list.get_projects_sorted_by(&config.defaults.sort_order)
    };

    if projects.is_empty() {
        if starred {
            eprintln!("No starred projects. Use 'pado star' to star a project.");
        } else if recent {
            eprintln!("No recent projects.");
        } else {
            eprintln!(
                "No projects tracked yet. Use 'pado add' or navigate to a project with 'pado'."
            );
        }
        return Err(SilentExit(1).into());
    }

    let current_root = try_current_root(&config);
    let lines: Vec<String> = projects
        .into_iter()
        .map(|project| {
            let star = if project.starred { "★ " } else { "  " };
            let current_marker = if current_root.as_ref() == Some(&project.path) {
                "• "
            } else {
                "  "
            };
            format!(
                "{}{}{}\t{}\t{}",
                current_marker,
                star,
                project.name,
                project.project_type,
                project.path.display()
            )
        })
        .collect();

    let opts = FzfOptions {
        delimiter: Some("\t"),
        with_nth: Some("1,2,3"),
        ..Default::default()
    };

    match run_fzf_capture(&opts, &lines)? {
        FzfOutcome::Selected(selected) => {
            if let Some(path) = selected.first().and_then(|s| s.split('\t').nth(2)) {
                let path = path.trim();
                let selected_path = PathBuf::from(path);
                if let Ok(canon) = selected_path.canonicalize()
                    && let Ok(store) = pado::default_project_store()
                {
                    let meta = libpado::ProjectMetadata::inspect(canon);
                    let max_age = config.effective_max_age();
                    let now = Utc::now();
                    let _ = libpado::ProjectStore::update(&store, |registry| {
                        registry.record_access(meta, 1.0, max_age, now);
                        Ok(())
                    });
                }

                if print_only {
                    println!("{}", path);
                } else {
                    println!("cd '{}'", path.replace('\'', "'\\''"));
                }
            }
            Ok(())
        }
        FzfOutcome::Cancelled(code) => Err(SilentExit(code).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_table_narrow_tty_wraps_while_redirected_preserves_full_path() {
        let long_path = format!("/workspace/{}/service-api", "segment-".repeat(12));

        let mut narrow_tty = new_table_for(true, Some(40));
        narrow_tty.set_header(vec!["Name", "Path"]);
        narrow_tty.add_row(vec!["service-api", long_path.as_str()]);
        let tty_rendered = narrow_tty.to_string();
        assert!(
            tty_rendered.lines().all(|l| l.chars().count() <= 40),
            "expected narrow TTY table lines <= 40 cols, got:\n{tty_rendered}"
        );
        assert!(
            !tty_rendered.contains(&long_path),
            "expected long path to wrap at 40 cols on TTY:\n{tty_rendered}"
        );

        let mut redirected = new_table_for(false, Some(40));
        redirected.set_header(vec!["Name", "Path"]);
        redirected.add_row(vec!["service-api", long_path.as_str()]);
        let pipe_rendered = redirected.to_string();
        assert!(
            pipe_rendered.contains(&long_path),
            "expected redirected output to keep full path intact, got:\n{pipe_rendered}"
        );
    }
}
