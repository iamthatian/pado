//! Optional external scanner adapters (Syft, OSV-Scanner) and custom health checks.
//!
//! Enforces strict execution boundaries:
//! - External tools only run when explicitly authorized (`allow_external_tools = true`).
//! - Repository-defined `.pado.toml` checks NEVER run unless `allow_repo_checks = true`.
//! - All subprocess invocations have bounded output size and timeout handling.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::inspection::context::ProjectContext;
use crate::inspection::evidence::{EvidenceKind, EvidenceStore, Freshness};
use crate::inspection::inventory::{DependencyInventory, sbom};
use crate::inspection::model::{
    CheckCategory, DiagnosticSubject, Finding, NetworkMode, Observation, Severity,
};
use crate::inspection::policy::{CustomCheckAdapter, CustomCheckConfig};
use crate::inspection::providers::osv::{AdvisorySeverity, NormalizedAdvisory};

const MAX_TOOL_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// Drains a reader into a Vec capped at `limit` bytes, discarding excess output so
/// the child process never deadlocks on a full OS pipe buffer while bounding memory.
fn drain_bounded<R: Read>(mut reader: R, limit: usize) -> Vec<u8> {
    let mut collected = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if collected.len() < limit {
                    let remaining = limit - collected.len();
                    let take = n.min(remaining);
                    collected.extend_from_slice(&buf[..take]);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    collected
}

/// Terminates a timed-out child and its entire process group on Unix so descendant processes
/// cannot continue running or hold stdout/stderr pipes open.
fn terminate_process_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let pid = child.id();
        // Best-effort SIGKILL to the dedicated process group created via `process_group(0)`.
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Joins a reader thread with a bounded grace period so a leaked pipe descriptor in an
/// unkillable descendant cannot hang the caller indefinitely.
fn join_bounded(handle: std::thread::JoinHandle<Vec<u8>>, grace: Duration) -> Vec<u8> {
    let deadline = Instant::now() + grace;
    while !handle.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    if handle.is_finished() {
        handle.join().unwrap_or_default()
    } else {
        Vec::new()
    }
}

/// Runs a subprocess with a wall-clock timeout and concurrent, memory-bounded stdout/stderr capture.
pub(crate) fn run_bounded_command(
    program: &str,
    args: &[String],
    cwd: &Path,
    timeout_secs: u64,
) -> Result<(i32, String, String), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch '{program}': {e}"))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_handle = std::thread::spawn(move || {
        stdout_pipe
            .map(|p| drain_bounded(p, MAX_TOOL_OUTPUT_BYTES))
            .unwrap_or_default()
    });
    let stderr_handle = std::thread::spawn(move || {
        stderr_pipe
            .map(|p| drain_bounded(p, MAX_TOOL_OUTPUT_BYTES))
            .unwrap_or_default()
    });

    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
    let mut timed_out = false;
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.code().unwrap_or(1)),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    terminate_process_tree(&mut child);
                    break Err(format!("'{program}' timed out after {timeout_secs}s"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                terminate_process_tree(&mut child);
                break Err(format!("error waiting for '{program}': {e}"));
            }
        }
    };

    let grace = if timed_out {
        Duration::from_millis(250)
    } else {
        Duration::from_secs(2)
    };
    let stdout_bytes = join_bounded(stdout_handle, grace);
    let stderr_bytes = join_bounded(stderr_handle, grace);

    let code = exit_code?;
    let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    Ok((code, stdout, stderr))
}

/// Runs `syft` to generate a CycloneDX JSON SBOM and imports it into a [`DependencyInventory`].
pub fn extract_with_syft(
    project: &ProjectContext,
    evidence: &mut EvidenceStore,
    timeout_secs: u64,
) -> Result<DependencyInventory, String> {
    let args = vec![
        format!("dir:{}", project.root.display()),
        "-o".to_string(),
        "cyclonedx-json".to_string(),
    ];
    let (code, stdout, stderr) = run_bounded_command("syft", &args, &project.root, timeout_secs)?;
    if code != 0 {
        return Err(format!("syft exited with status {code}: {}", stderr.trim()));
    }
    let _ev = evidence.add(
        EvidenceKind::ExternalTool {
            tool: "syft".to_string(),
            version: None,
        },
        None,
    );
    sbom::import_sbom_str(&stdout, &project.root.join("syft.cdx.json"), evidence)
}

/// Runs `osv-scanner --format json` and normalizes findings into [`NormalizedAdvisory`] records.
///
/// Propagates `network_mode` so offline/local runs pass `--offline` and never bypass Pado's
/// network policy.
pub fn scan_with_osv_scanner(
    project: &ProjectContext,
    evidence: &mut EvidenceStore,
    timeout_secs: u64,
    network_mode: NetworkMode,
) -> Result<Vec<(String, NormalizedAdvisory)>, String> {
    if network_mode.is_dry_run() {
        return Err("dry-run: osv-scanner execution skipped".to_string());
    }
    let mut args = vec![
        "scan".to_string(),
        "--format".to_string(),
        "json".to_string(),
    ];
    if !network_mode.allows_network() {
        args.push("--offline".to_string());
    }
    args.push(project.root.to_string_lossy().into_owned());
    let (code, stdout, stderr) =
        run_bounded_command("osv-scanner", &args, &project.root, timeout_secs)?;
    // osv-scanner exits 0 (no vulns) or 1 (vulns found); >1 indicates error
    if code > 1 {
        return Err(format!(
            "osv-scanner exited with status {code}: {}",
            stderr.trim()
        ));
    }
    let _ev = evidence.add(
        EvidenceKind::ExternalTool {
            tool: "osv-scanner".to_string(),
            version: None,
        },
        None,
    );

    let doc: serde_json::Value = serde_json::from_str(&stdout)
        .map_err(|e| format!("invalid osv-scanner JSON output: {e}"))?;
    let mut found = Vec::new();

    if let Some(results) = doc.get("results").and_then(|v| v.as_array()) {
        for res in results {
            if let Some(packages) = res.get("packages").and_then(|v| v.as_array()) {
                for pkg in packages {
                    let pkg_name = pkg
                        .get("package")
                        .and_then(|p| p.get("name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown");
                    if let Some(vulns) = pkg.get("vulnerabilities").and_then(|v| v.as_array()) {
                        for v in vulns {
                            let id = v
                                .get("id")
                                .and_then(|s| s.as_str())
                                .unwrap_or("UNKNOWN")
                                .to_string();
                            let aliases: Vec<String> = v
                                .get("aliases")
                                .and_then(|a| a.as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|x| x.as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default();
                            let summary = v
                                .get("summary")
                                .and_then(|s| s.as_str())
                                .map(str::to_string);
                            found.push((
                                pkg_name.to_string(),
                                NormalizedAdvisory {
                                    id,
                                    aliases,
                                    summary,
                                    severity: AdvisorySeverity::Unknown,
                                    severity_vectors: Vec::new(),
                                    fixed_versions: Vec::new(),
                                    published: None,
                                    modified: None,
                                    withdrawn: None,
                                    references: Vec::new(),
                                    freshness: Freshness::Live,
                                    known_exploited: None,
                                    epss_score: None,
                                    epss_percentile: None,
                                },
                            ));
                        }
                    }
                }
            }
        }
    }

    Ok(found)
}

/// Runs configured custom health checks (`[[health.checks]]`), respecting trust boundaries.
///
/// Repository-defined checks in `repo_checks` are skipped unless `allow_repo_checks` is `true`.
pub fn run_custom_checks(
    project: &ProjectContext,
    global_checks: &[CustomCheckConfig],
    repo_checks: &[CustomCheckConfig],
    allow_repo_checks: bool,
    evidence: &mut EvidenceStore,
) -> (Vec<Observation>, Vec<Finding>) {
    let mut observations = Vec::new();
    let mut findings = Vec::new();

    let mut active_checks: Vec<&CustomCheckConfig> = global_checks.iter().collect();
    if allow_repo_checks {
        active_checks.extend(repo_checks.iter());
    } else if !repo_checks.is_empty() {
        observations.push(Observation {
            id: "external.repo-checks-skipped".to_string(),
            category: CheckCategory::External,
            subject: DiagnosticSubject::Project {
                name: project.name.clone(),
                root: project.root.clone(),
            },
            summary: format!(
                "Skipped {} repository-defined custom check(s) (requires explicit authorization)",
                repo_checks.len()
            ),
            data: serde_json::json!({ "skipped_count": repo_checks.len() }),
            evidence: Vec::new(),
        });
    }

    for check in active_checks {
        if !check_applies(check, project) || check.command.is_empty() {
            continue;
        }
        let program = &check.command[0];
        let args: Vec<String> = check.command[1..].to_vec();
        let ev = evidence.add(
            EvidenceKind::ExternalTool {
                tool: check.id.clone(),
                version: None,
            },
            Some(check.command.join(" ")),
        );

        match run_bounded_command(program, &args, &project.root, check.timeout_secs()) {
            Ok((code, stdout, stderr)) => match check.adapter {
                CustomCheckAdapter::ExitStatus => {
                    if code == 0 {
                        observations.push(Observation {
                            id: format!("custom.{}", check.id),
                            category: CheckCategory::External,
                            subject: DiagnosticSubject::Custom {
                                label: check.id.clone(),
                            },
                            summary: format!("Custom check '{}' passed", check.id),
                            data: serde_json::json!({ "exit_code": 0 }),
                            evidence: vec![ev],
                        });
                    } else {
                        let snippet = if !stderr.trim().is_empty() {
                            stderr
                                .trim()
                                .lines()
                                .take(5)
                                .collect::<Vec<_>>()
                                .join(" | ")
                        } else {
                            stdout
                                .trim()
                                .lines()
                                .take(5)
                                .collect::<Vec<_>>()
                                .join(" | ")
                        };
                        findings.push(Finding {
                            rule_id: format!("custom.{}", check.id),
                            category: CheckCategory::External,
                            severity: check.severity,
                            subject: DiagnosticSubject::Custom {
                                label: check.id.clone(),
                            },
                            message: format!("Custom check '{}' failed (exit {})", check.id, code),
                            details: serde_json::json!({
                                "exit_code": code,
                                "output": snippet,
                            }),
                            evidence: vec![ev],
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        });
                    }
                }
                CustomCheckAdapter::PadoJson => {
                    if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&stdout) {
                        if let Some(arr) = doc.get("findings").and_then(|v| v.as_array()) {
                            for item in arr {
                                let msg = item
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("custom check finding")
                                    .to_string();
                                let sev = item
                                    .get("severity")
                                    .and_then(|v| v.as_str())
                                    .and_then(|s| match s {
                                        "error" => Some(Severity::Error),
                                        "warning" => Some(Severity::Warning),
                                        "info" => Some(Severity::Info),
                                        _ => None,
                                    })
                                    .unwrap_or(check.severity);
                                let rule_id = item
                                    .get("rule_id")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("custom.{}", check.id));
                                findings.push(Finding {
                                    rule_id,
                                    category: CheckCategory::External,
                                    severity: sev,
                                    subject: DiagnosticSubject::Custom {
                                        label: check.id.clone(),
                                    },
                                    message: msg,
                                    details: item
                                        .get("details")
                                        .cloned()
                                        .unwrap_or(serde_json::Value::Null),
                                    evidence: vec![ev.clone()],
                                    explanation: None,
                                    suppressed: false,
                                    suppression_reason: None,
                                    exception_expires: None,
                                });
                            }
                        }
                    } else if code != 0 {
                        findings.push(Finding {
                            rule_id: format!("custom.{}", check.id),
                            category: CheckCategory::External,
                            severity: check.severity,
                            subject: DiagnosticSubject::Custom {
                                label: check.id.clone(),
                            },
                            message: format!(
                                "Custom check '{}' exited with {} and non-JSON output",
                                check.id, code
                            ),
                            details: serde_json::Value::Null,
                            evidence: vec![ev],
                            explanation: None,
                            suppressed: false,
                            suppression_reason: None,
                            exception_expires: None,
                        });
                    }
                }
            },
            Err(err) => {
                findings.push(Finding {
                    rule_id: format!("custom.{}", check.id),
                    category: CheckCategory::External,
                    severity: Severity::Warning,
                    subject: DiagnosticSubject::Custom {
                        label: check.id.clone(),
                    },
                    message: format!("Custom check '{}' could not run: {}", check.id, err),
                    details: serde_json::Value::Null,
                    evidence: vec![ev],
                    explanation: None,
                    suppressed: false,
                    suppression_reason: None,
                    exception_expires: None,
                });
            }
        }
    }

    (observations, findings)
}

fn check_applies(check: &CustomCheckConfig, project: &ProjectContext) -> bool {
    let Some(ref when) = check.when else {
        return true;
    };
    if let Some(ref eco) = when.ecosystem
        && !project.has_ecosystem(eco)
    {
        return false;
    }
    if let Some(ref file) = when.file
        && !project.entries.contains(file)
        && !project.root.join(file).exists()
    {
        return false;
    }
    true
}
