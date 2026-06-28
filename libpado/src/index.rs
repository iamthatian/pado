//! Project file enumeration respecting `.gitignore` and ignore rules.

use crate::error::PadoError;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use std::{
    io,
    path::{Path, PathBuf},
};

/// Enumerates files under `root`, respecting `.gitignore` and optional filename glob `pattern`.
pub fn list_project_files(root: &Path, pattern: Option<&str>) -> Result<Vec<PathBuf>, PadoError> {
    let mut files = Vec::new();

    let matcher = if let Some(pat) = pattern {
        let mut builder = GlobSetBuilder::new();
        builder.add(Glob::new(pat)?);
        Some(builder.build()?)
    } else {
        None
    };

    for result in WalkBuilder::new(root)
        .hidden(false)
        .ignore(true)
        .git_ignore(true)
        .build()
    {
        let entry =
            result.map_err(|e| io::Error::other(format!("walking project files: {}", e)))?;

        if entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
            let path = entry.path().to_path_buf();
            if let Some(matcher) = &matcher {
                if let Some(name) = path.file_name().and_then(|n| n.to_str())
                    && matcher.is_match(name)
                {
                    files.push(path);
                }
            } else {
                files.push(path);
            }
        }
    }

    Ok(files)
}
