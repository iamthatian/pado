use anyhow::{Context, Result};
use chrono::Utc;
use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio, exit};

fn get_current_project_root() -> Option<PathBuf> {
    let config = pado::GlobalConfig::load().unwrap_or_default();
    env::current_dir().ok().and_then(|cwd| {
        libpado::find_project_root_with_markers(&cwd, &config.markers.additional).ok()
    })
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
            eprintln!("No starred projects. Use 'pd star' to star a project.");
        } else if let Some(ref ptype) = project_type {
            eprintln!("No tracked projects matching type '{}'.", ptype);
        } else {
            eprintln!("No projects tracked yet. Use 'pd add' or navigate to a project with 'pd'.");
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
        use comfy_table::Table;

        let current_root = get_current_project_root();

        let mut table = Table::new();
        if score {
            table.set_header(vec![
                "", "Name", "Type", "Path", "Accessed", "Count", "Score", "★",
            ]);
        } else {
            table.set_header(vec!["", "Name", "Type", "Path", "Accessed", "Count", "★"]);
        }

        for project in projects {
            let last_accessed = project.last_accessed.format("%Y-%m-%d %H:%M").to_string();
            let star = if project.starred { "★" } else { "" };
            let current_marker = if current_root.as_ref() == Some(&project.path) {
                "•"
            } else {
                ""
            };
            if score {
                table.add_row(vec![
                    current_marker.to_string(),
                    project.name.clone(),
                    project.project_type.clone(),
                    project.path.display().to_string(),
                    last_accessed,
                    project.access_count.to_string(),
                    format!("{:.1}", project.frecency_score(now)),
                    star.to_string(),
                ]);
            } else {
                table.add_row(vec![
                    current_marker.to_string(),
                    project.name.clone(),
                    project.project_type.clone(),
                    project.path.display().to_string(),
                    last_accessed,
                    project.access_count.to_string(),
                    star.to_string(),
                ]);
            }
        }

        println!("{}", table);
    } else {
        let current_root = get_current_project_root();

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

    use comfy_table::Table;

    let mut table = Table::new();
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
    let mut list = pado::load_project_list().context("failed to load project list")?;

    let projects = if starred {
        list.get_starred_projects()
    } else if recent {
        list.get_recent_projects(config.defaults.recent_limit)
    } else {
        list.get_projects_sorted_by(&config.defaults.sort_order)
    };

    if projects.is_empty() {
        if starred {
            eprintln!("No starred projects. Use 'pd star' to star a project.");
        } else if recent {
            eprintln!("No recent projects.");
        } else {
            eprintln!("No projects tracked yet. Use 'pd add' or navigate to a project with 'pd'.");
        }
        exit(1);
    }

    let current_root = get_current_project_root();

    let mut fzf = Command::new("fzf")
        .arg("--height=40%")
        .arg("--reverse")
        .arg("--delimiter=\t")
        .arg("--with-nth=1,2,3")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("failed to spawn fzf - is it installed?")?;

    if let Some(stdin) = fzf.stdin.as_mut() {
        for project in projects {
            let star = if project.starred { "★ " } else { "  " };
            let current_marker = if current_root.as_ref() == Some(&project.path) {
                "• "
            } else {
                "  "
            };
            writeln!(
                stdin,
                "{}{}{}\t{}\t{}",
                current_marker,
                star,
                project.name,
                project.project_type,
                project.path.display()
            )?;
        }
    }

    let output = fzf.wait_with_output()?;

    if output.status.success() && !output.stdout.is_empty() {
        let selection = String::from_utf8_lossy(&output.stdout);
        if let Some(path) = selection.split('\t').nth(2) {
            let path = path.trim();
            let selected_path = PathBuf::from(path);
            let _ = list.add_or_bump(selected_path, 1.0, config.effective_max_age());
            let _ = pado::save_project_list(&list);

            if print_only {
                println!("{}", path);
            } else {
                println!("cd '{}'", path.replace('\'', "'\\''"));
            }
        }
    } else {
        exit(output.status.code().unwrap_or(1));
    }
    Ok(())
}
