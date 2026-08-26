use anyhow::{Context, Result, bail};
use chrono::Utc;
use pado::{GlobalConfig, QueryOptions};
use std::path::PathBuf;

use super::common::{FzfOptions, FzfOutcome, SilentExit, run_fzf_capture};
use super::output::{
    OutputFormat, ProjectRecord, resolve_output_format, write_json, write_jsonl, write_paths,
    write_tsv_rows,
};

pub struct QueryCliArgs {
    pub keywords: Vec<String>,
    pub list: bool,
    pub score: bool,
    pub interactive: bool,
    pub exclude: Option<PathBuf>,
    pub project_type: Option<String>,
    pub tags: Vec<String>,
    pub starred: bool,
    pub format: Option<OutputFormat>,
    pub json: bool,
    pub null: bool,
}

pub fn run_query(args: QueryCliArgs) -> Result<()> {
    let fmt = resolve_output_format(args.format, args.json, false, args.null)?;
    if args.interactive && fmt.is_machine_readable() {
        bail!("--interactive cannot be combined with machine-readable output formats");
    }

    let config = GlobalConfig::load().unwrap_or_default();
    let store = pado::default_project_store().context("failed to resolve project store")?;
    let registry = store
        .load_readonly()
        .context("failed to load project list")?;

    let exclude = args
        .exclude
        .map(|p| p.canonicalize().unwrap_or(p));

    let opts = QueryOptions {
        keywords: args.keywords.clone(),
        exclude,
        project_type: args.project_type,
        tags: args.tags,
        starred_only: args.starred,
    };

    let now = Utc::now();
    let matches = registry.query(&opts, now);

    if matches.is_empty() {
        match fmt {
            OutputFormat::Json => {
                let empty: [ProjectRecord; 0] = [];
                write_json(&empty)?;
                return Err(SilentExit(1).into());
            }
            OutputFormat::Jsonl | OutputFormat::Tsv | OutputFormat::Path => {
                return Err(SilentExit(1).into());
            }
            OutputFormat::Text => {
                anyhow::bail!("no matching project found");
            }
        }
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

    let selected: &[libpado::QueryMatch<'_>] = if args.list { &matches } else { &matches[..1] };

    match fmt {
        OutputFormat::Json => {
            let records: Vec<ProjectRecord> = selected
                .iter()
                .map(|m| ProjectRecord::from_tracked(m.project, m.score))
                .collect();
            return write_json(&records);
        }
        OutputFormat::Jsonl => {
            let records = selected
                .iter()
                .map(|m| ProjectRecord::from_tracked(m.project, m.score));
            return write_jsonl(records);
        }
        OutputFormat::Tsv => {
            let rows = selected.iter().map(|m| {
                vec![
                    m.project.name.clone(),
                    m.project.project_type.clone(),
                    m.project.path.to_string_lossy().into_owned(),
                    format!("{:.1}", m.score),
                    m.project.starred.to_string(),
                    m.project.tags.join(","),
                ]
            });
            return write_tsv_rows(rows);
        }
        OutputFormat::Path => {
            if args.score && !args.null {
                for m in selected {
                    println!("{:7.1} {}", m.score, m.project.path.display());
                }
                return Ok(());
            }
            return write_paths(selected.iter().map(|m| m.project.path.as_path()), args.null);
        }
        OutputFormat::Text => {}
    }

    for m in selected {
        if args.score {
            println!("{:7.1} {}", m.score, m.project.path.display());
        } else {
            println!("{}", m.project.path.display());
        }
    }
    Ok(())
}
