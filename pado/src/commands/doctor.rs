use anyhow::Result;
use pado::{GlobalConfig, get_global_config_path, get_project_list_path, load_project_list};
use std::env;
use std::path::Path;

fn command_in_path(name: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return true;
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{name}.exe"));
            if is_executable(&exe) {
                return true;
            }
        }
    }
    false
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn run_doctor() -> Result<()> {
    println!("Pado Diagnostics\n");

    match get_global_config_path() {
        Ok(cfg_path) => {
            if cfg_path.exists() {
                match GlobalConfig::load() {
                    Ok(_) => println!("[OK]   Config valid: {}", cfg_path.display()),
                    Err(e) => println!("[WARN] Config parse error ({}): {}", cfg_path.display(), e),
                }
            } else {
                println!(
                    "[OK]   Config using defaults (no file at {})",
                    cfg_path.display()
                );
            }
        }
        Err(e) => println!("[WARN] Config path error: {}", e),
    }

    match get_project_list_path() {
        Ok(data_path) => match load_project_list() {
            Ok(list) => {
                let total = list.projects.len();
                let stale = list.projects.values().filter(|p| !p.path.exists()).count();
                if stale > 0 {
                    println!(
                        "[WARN] Data store {}: {} project(s), {} stale (run `pado cleanup`)",
                        data_path.display(),
                        total,
                        stale
                    );
                } else {
                    println!(
                        "[OK]   Data store {}: {} project(s), 0 stale",
                        data_path.display(),
                        total
                    );
                }
            }
            Err(e) => println!("[WARN] Data store error ({}): {}", data_path.display(), e),
        },
        Err(e) => println!("[WARN] Data store path error: {}", e),
    }

    match env::var("SHELL") {
        Ok(shell) if !shell.is_empty() => println!("[OK]   SHELL={}", shell),
        _ => println!("[WARN] $SHELL is not set"),
    }

    println!("\nOptional integrations:");
    for (tool, purpose) in [
        (
            "fzf",
            "interactive jumping (pi / pado switch / pado query -i)",
        ),
        ("rg", "project text search (pado search / padosearch)"),
        ("fd", "fast file finding (padoedit / padofind)"),
        ("bat", "syntax-highlighted previews in padosearch"),
        ("tree", "directory tree display (pado tree)"),
        ("padofetch", "project stats, health, deps, outdated"),
    ] {
        if command_in_path(tool) {
            println!("  [OK]   {:<10} {}", tool, purpose);
        } else {
            println!("  [WARN] {:<10} missing ({})", tool, purpose);
        }
    }

    Ok(())
}
