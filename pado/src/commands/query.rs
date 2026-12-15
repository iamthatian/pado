use anyhow::{Context, Result};
use chrono::Utc;
use pado::{GlobalConfig, QueryOptions, load_project_list, query_projects, save_project_list};
use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio, exit};

pub struct QueryCliArgs {
    pub keywords: Vec<String>,
    pub list: bool,
    pub score: bool,
    pub interactive: bool,
    pub exclude: Option<PathBuf>,
    pub project_type: Option<String>,
    pub starred: bool,
}

pub fn run_query(args: QueryCliArgs) -> Result<()> {
    let config = GlobalConfig::load().unwrap_or_default();
    let mut list = load_project_list().context("failed to load project list")?;

    let opts = QueryOptions {
        keywords: args.keywords.clone(),
        exclude: args.exclude,
        project_type: args.project_type,
        starred_only: args.starred,
    };

    let now = Utc::now();
    let matches = query_projects(&list, &opts, now);

    if matches.is_empty() {
        anyhow::bail!("no matching project found");
    }

    if args.interactive {
        let mut cmd = Command::new("fzf");
        if let Ok(extra) = env::var("PADO_FZF_OPTS") {
            for arg in extra.split_whitespace() {
                cmd.arg(arg);
            }
        } else {
            cmd.arg("--height=40%").arg("--reverse");
        }
        cmd.arg("--delimiter=\t").arg("--with-nth=1,2,3");

        let joined_query = args.keywords.join(" ");
        if !joined_query.is_empty() {
            cmd.arg("--query").arg(&joined_query);
        }

        let mut fzf = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("failed to spawn fzf - is it installed?")?;

        if let Some(stdin) = fzf.stdin.as_mut() {
            for m in &matches {
                let star = if m.project.starred { "★ " } else { "  " };
                writeln!(
                    stdin,
                    "{}{}\t{}\t{}",
                    star,
                    m.project.name,
                    m.project.project_type,
                    m.project.path.display()
                )?;
            }
        }

        let output = fzf.wait_with_output()?;
        if !output.status.success() || output.stdout.is_empty() {
            exit(output.status.code().unwrap_or(1));
        }

        let selection = String::from_utf8_lossy(&output.stdout);
        let selected_path = selection
            .lines()
            .next()
            .and_then(|line| line.split('\t').nth(2))
            .map(|s| PathBuf::from(s.trim()))
            .context("failed to parse fzf selection")?;

        let _ = list.add_or_bump(selected_path.clone(), 1.0, config.effective_max_age());
        let _ = save_project_list(&list);

        println!("{}", selected_path.display());
        return Ok(());
    }

    if args.list {
        for m in matches {
            if args.score {
                println!("{:7.1} {}", m.score, m.project.path.display());
            } else {
                println!("{}", m.project.path.display());
            }
        }
        return Ok(());
    }

    let best = &matches[0];
    if args.score {
        println!("{:7.1} {}", best.score, best.project.path.display());
    } else {
        println!("{}", best.project.path.display());
    }
    Ok(())
}
