use anyhow::{Context, Result};
use chrono::Utc;
use pado::{GlobalConfig, QueryOptions, load_project_list, query_projects};
use std::path::PathBuf;

use super::common::{FzfOptions, FzfOutcome, SilentExit, run_fzf_capture};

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
    let list = load_project_list().context("failed to load project list")?;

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
        let joined_query = args.keywords.join(" ");
        let lines: Vec<String> = matches
            .iter()
            .map(|m| {
                let star = if m.project.starred { "★ " } else { "  " };
                format!(
                    "{}{}\t{}\t{}",
                    star,
                    m.project.name,
                    m.project.project_type,
                    m.project.path.display()
                )
            })
            .collect();

        let fzf_opts = FzfOptions {
            use_env_opts: true,
            delimiter: Some("\t"),
            with_nth: Some("1,2,3"),
            query: (!joined_query.is_empty()).then_some(joined_query.as_str()),
            multi: false,
        };

        let selected = match run_fzf_capture(&fzf_opts, &lines)? {
            FzfOutcome::Selected(s) => s,
            FzfOutcome::Cancelled(code) => return Err(SilentExit(code).into()),
        };

        let selected_path = selected
            .first()
            .and_then(|line| line.split('\t').nth(2))
            .map(|s| PathBuf::from(s.trim()))
            .context("failed to parse fzf selection")?;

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
