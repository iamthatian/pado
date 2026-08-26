//! Shared machine-readable output formatting and Unix composability helpers.
//!
//! Enforces the Pado output contract:
//! - `stdout` carries requested data only; diagnostics go to `stderr`.
//! - No ANSI escape codes or interactive prompts in machine-readable modes.
//! - Empty results emit valid empty output (e.g. `[]` for JSON, 0 lines for JSONL/TSV/path).
//! - NUL-delimited path output (`--null`) for safe `xargs -0` pipelines.

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use clap::ValueEnum;
use libpado::TrackedProject;
use serde::Serialize;
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// Current schema version for structured JSON/JSONL records.
pub const OUTPUT_SCHEMA_VERSION: u32 = 1;

/// Standard output formats supported across query-oriented Pado commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
    Jsonl,
    Tsv,
    Path,
}

impl OutputFormat {
    /// Returns `true` when this format is intended for programmatic/pipeline consumption
    /// (must never prompt interactively or emit ANSI escape codes).
    pub fn is_machine_readable(self) -> bool {
        !matches!(self, OutputFormat::Text)
    }
}

/// Resolves the effective [`OutputFormat`] from `--format` and legacy `--json`/`--path`/`--null` aliases.
pub fn resolve_output_format(
    format: Option<OutputFormat>,
    json_alias: bool,
    path_alias: bool,
    null_delim: bool,
) -> Result<OutputFormat> {
    if json_alias && path_alias {
        bail!("--json and --path cannot be combined");
    }
    if let Some(explicit) = format {
        if json_alias && explicit != OutputFormat::Json {
            bail!("--json conflicts with --format {:?}", explicit);
        }
        if path_alias && explicit != OutputFormat::Path {
            bail!("--path conflicts with --format {:?}", explicit);
        }
        if null_delim && explicit != OutputFormat::Path {
            bail!("--null is only supported with path output (--format path or --path)");
        }
        return Ok(explicit);
    }

    if json_alias {
        if null_delim {
            bail!("--null cannot be combined with --json");
        }
        return Ok(OutputFormat::Json);
    }
    if path_alias || null_delim {
        return Ok(OutputFormat::Path);
    }
    Ok(OutputFormat::Text)
}

/// Consistent, documented JSON/JSONL representation of a tracked project or checkout.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectRecord {
    pub schema_version: u32,
    pub path: String,
    pub name: String,
    #[serde(rename = "type")]
    pub project_type: String,
    pub last_accessed: DateTime<Utc>,
    pub access_count: usize,
    pub starred: bool,
    pub rank: f64,
    pub score: f64,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout_role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout_count: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

impl ProjectRecord {
    pub fn from_tracked(project: &TrackedProject, score: f64) -> Self {
        Self {
            schema_version: OUTPUT_SCHEMA_VERSION,
            path: project.path.to_string_lossy().into_owned(),
            name: project.name.clone(),
            project_type: project.project_type.clone(),
            last_accessed: project.last_accessed,
            access_count: project.access_count,
            starred: project.starred,
            rank: project.rank,
            score,
            tags: project.tags.clone(),
            project_group: project.project_group.clone(),
            checkout_role: project.checkout_role.map(|r| r.as_str().to_string()),
            worktree_name: project.worktree_name.clone(),
            checkout_count: None,
            aliases: Vec::new(),
        }
    }

    pub fn from_logical(view: &libpado::LogicalProjectView<'_>) -> Self {
        let mut rec = Self::from_tracked(view.preferred, view.score);
        rec.starred = view.starred;
        rec.tags = view.tags.clone();
        rec.checkout_count = Some(view.checkouts.len());
        rec.aliases = view.aliases.clone();
        rec
    }
}

/// Writes a single value as pretty-printed JSON to stdout.
pub fn write_json<T: Serialize + ?Sized>(value: &T) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    serde_json::to_writer_pretty(&mut writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

/// Streams items as compact JSON Lines (one JSON object per line) to stdout.
pub fn write_jsonl<T: Serialize>(items: impl IntoIterator<Item = T>) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    for item in items {
        serde_json::to_writer(&mut writer, &item)?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(())
}

/// Writes paths to stdout separated by either `\n` or `\0` (when `null_delim` is `true`).
pub fn write_paths<P: AsRef<Path>>(
    paths: impl IntoIterator<Item = P>,
    null_delim: bool,
) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    for path in paths {
        let p = path.as_ref();
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            writer.write_all(p.as_os_str().as_bytes())?;
        }
        #[cfg(not(unix))]
        {
            writer.write_all(p.to_string_lossy().as_bytes())?;
        }
        if null_delim {
            writer.write_all(b"\0")?;
        } else {
            writer.write_all(b"\n")?;
        }
    }
    writer.flush()?;
    Ok(())
}

/// Escapes tabs and newlines so a TSV field never breaks column or row boundaries.
pub fn escape_tsv_field(value: &str) -> String {
    if !value.contains(['\t', '\n', '\r']) {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

/// Writes TSV rows to stdout with proper field escaping.
pub fn write_tsv_rows(rows: impl IntoIterator<Item = Vec<String>>) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    for row in rows {
        for (idx, field) in row.iter().enumerate() {
            if idx > 0 {
                writer.write_all(b"\t")?;
            }
            writer.write_all(escape_tsv_field(field).as_bytes())?;
        }
        writer.write_all(b"\n")?;
    }
    writer.flush()?;
    Ok(())
}
