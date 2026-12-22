//! Forge-agnostic Git repository metadata, CI check, and release intelligence.
//!
//! Supports GitHub, GitLab, and Forgejo/Gitea/Codeberg without embedding GitHub
//! assumptions into core health logic. Never attributes passing remote CI to a
//! dirty local working tree.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inspection::cache::CacheKey;
use crate::inspection::evidence::Freshness;
use crate::inspection::model::ExecutionStatus;
use crate::inspection::providers::{ProviderCapability, ProviderRuntime, encode_path_segment};

/// Supported Git forge platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    GitHub,
    GitLab,
    Forgejo,
    Unknown,
}

impl ForgeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
            Self::Forgejo => "forgejo",
            Self::Unknown => "unknown",
        }
    }
}

/// Parsed remote repository reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRepoRef {
    pub kind: ForgeKind,
    pub host: String,
    pub owner: String,
    pub repo: String,
}

impl ForgeRepoRef {
    /// Parses common SSH (`git@host:owner/repo.git`) and HTTPS (`https://host/owner/repo.git`) remotes.
    ///
    /// Only canonical public forge hosts (`github.com`, `gitlab.com`, `codeberg.org`) are classified
    /// automatically; self-hosted forges must be matched via [`Self::parse_remote_url_with_trusted_hosts`]
    /// so credentials are never forwarded to untrusted hosts inferred from hostname substrings.
    pub fn parse_remote_url(raw: &str) -> Option<Self> {
        Self::parse_remote_url_with_trusted_hosts(raw, &BTreeMap::new())
    }

    /// Parses a Git remote URL and maps explicitly trusted hosts to their configured [`ForgeKind`].
    pub fn parse_remote_url_with_trusted_hosts(
        raw: &str,
        trusted_hosts_by_forge: &BTreeMap<ForgeKind, Vec<String>>,
    ) -> Option<Self> {
        let trimmed = raw.trim().trim_end_matches('/');
        let (host, path) = if let Some(rest) = trimmed.strip_prefix("git@") {
            rest.split_once(':')?
        } else {
            let rest = trimmed
                .strip_prefix("https://")
                .or_else(|| trimmed.strip_prefix("http://"))
                .or_else(|| trimmed.strip_prefix("ssh://"))?;
            let without_auth = rest.rsplit('@').next().unwrap_or(rest);
            without_auth.split_once('/')?
        };

        let host_clean = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
        let path_clean = path.trim_start_matches('/').trim_end_matches(".git");
        let (owner, repo) = path_clean.rsplit_once('/')?;
        if owner.is_empty() || repo.is_empty() {
            return None;
        }

        let kind = match host_clean.as_str() {
            "github.com" => ForgeKind::GitHub,
            "gitlab.com" => ForgeKind::GitLab,
            "codeberg.org" => ForgeKind::Forgejo,
            _ => trusted_hosts_by_forge
                .iter()
                .find_map(|(&k, hosts)| {
                    hosts
                        .iter()
                        .any(|h| h.trim().eq_ignore_ascii_case(&host_clean))
                        .then_some(k)
                })
                .unwrap_or(ForgeKind::Unknown),
        };

        Some(Self {
            kind,
            host: host_clean,
            owner: owner.to_string(),
            repo: repo.to_string(),
        })
    }
}

/// Normalized CI check state. Missing checks are never treated as passing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CiStatus {
    Queued,
    Running,
    Passed,
    Failed,
    Cancelled,
    Skipped,
    Neutral,
    Unknown,
    Unavailable,
}

/// Distinguishes what revision a CI result actually describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CiSubject {
    LocalCommit,
    RemoteBranchHead,
    DefaultBranchHead,
    UncommittedWorktree,
}

/// Normalized repository metadata from a Git forge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRepositoryInfo {
    pub archived: bool,
    pub default_branch: Option<String>,
    pub license_spdx: Option<String>,
    pub freshness: Freshness,
}

/// Normalized CI check report for a specific commit or worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCiReport {
    pub subject: CiSubject,
    pub commit: Option<String>,
    pub status: CiStatus,
    pub total_checks: usize,
    pub failed_checks: usize,
    pub summary: String,
    pub freshness: Freshness,
}

/// Normalized latest release record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeReleaseInfo {
    pub tag_name: String,
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub freshness: Freshness,
}

/// Fetches repository metadata (archived flag, default branch, license) for `repo_ref`.
pub fn fetch_repository_metadata(
    runtime: &mut ProviderRuntime<'_>,
    repo_ref: &ForgeRepoRef,
    base_url_override: Option<&str>,
    auth_token: Option<&str>,
    ttl_secs: u64,
) -> Result<ForgeRepositoryInfo, (ExecutionStatus, String)> {
    let (url, headers, auth_scope) = match repo_ref.kind {
        ForgeKind::GitHub => {
            let base = base_url_override
                .unwrap_or("https://api.github.com")
                .trim_end_matches('/');
            let url = format!("{base}/repos/{}/{}", repo_ref.owner, repo_ref.repo);
            let (h, scope) = github_headers(auth_token);
            (url, h, scope)
        }
        ForgeKind::GitLab => {
            let base = base_url_override
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://{}/api/v4", repo_ref.host));
            let proj_id = encode_path_segment(&format!("{}/{}", repo_ref.owner, repo_ref.repo));
            let url = format!("{}/projects/{proj_id}", base.trim_end_matches('/'));
            let (h, scope) = gitlab_headers(auth_token);
            (url, h, scope)
        }
        ForgeKind::Forgejo => {
            let base = base_url_override
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://{}/api/v1", repo_ref.host));
            let url = format!(
                "{}/repos/{}/{}",
                base.trim_end_matches('/'),
                repo_ref.owner,
                repo_ref.repo
            );
            let (h, scope) = forgejo_headers(auth_token);
            (url, h, scope)
        }
        ForgeKind::Unknown => {
            return Err((
                ExecutionStatus::Unsupported,
                format!("unsupported forge host '{}'", repo_ref.host),
            ));
        }
    };

    let key = CacheKey::authenticated(
        repo_ref.kind.as_str(),
        ProviderCapability::RepositoryMetadata.as_str(),
        format!("{}/{}/{}", repo_ref.host, repo_ref.owner, repo_ref.repo),
        auth_scope,
    );

    let outcome = runtime.get_cached(&key, &url, &headers, ttl_secs)?;
    let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("malformed forge JSON: {e}"),
        )
    })?;

    let archived = doc
        .get("archived")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let default_branch = doc
        .get("default_branch")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let license_spdx = doc
        .get("license")
        .and_then(|l| l.get("spdx_id"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Ok(ForgeRepositoryInfo {
        archived,
        default_branch,
        license_spdx,
        freshness: outcome.freshness,
    })
}

/// Evaluates CI status for a commit while strictly enforcing the dirty-worktree invariant:
/// uncommitted local changes NEVER inherit a passing remote CI status.
pub fn fetch_commit_ci(
    runtime: &mut ProviderRuntime<'_>,
    repo_ref: &ForgeRepoRef,
    commit_sha: &str,
    worktree_dirty: bool,
    base_url_override: Option<&str>,
    auth_token: Option<&str>,
    ttl_secs: u64,
) -> Result<ForgeCiReport, (ExecutionStatus, String)> {
    if worktree_dirty {
        return Ok(ForgeCiReport {
            subject: CiSubject::UncommittedWorktree,
            commit: Some(commit_sha.to_string()),
            status: CiStatus::Unavailable,
            total_checks: 0,
            failed_checks: 0,
            summary: "CI unavailable for uncommitted local changes".to_string(),
            freshness: Freshness::Offline,
        });
    }

    match repo_ref.kind {
        ForgeKind::GitHub => {
            let base = base_url_override
                .unwrap_or("https://api.github.com")
                .trim_end_matches('/');
            let (headers, auth_scope) = github_headers(auth_token);

            // 1. Check Runs API
            let runs_url = format!(
                "{base}/repos/{}/{}/commits/{commit_sha}/check-runs",
                repo_ref.owner, repo_ref.repo
            );
            let runs_key = CacheKey::authenticated(
                "github",
                ProviderCapability::ContinuousIntegration.as_str(),
                format!(
                    "{}/{}/{}/check-runs/{commit_sha}",
                    repo_ref.host, repo_ref.owner, repo_ref.repo
                ),
                auth_scope.clone(),
            );

            let mut statuses: Vec<CiStatus> = Vec::new();
            let mut freshness = Freshness::Cached;

            if let Ok(outcome) = runtime.get_cached(&runs_key, &runs_url, &headers, ttl_secs) {
                freshness = outcome.freshness;
                if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&outcome.payload)
                    && let Some(runs) = doc.get("check_runs").and_then(|v| v.as_array())
                {
                    for run in runs {
                        let st = run.get("status").and_then(|v| v.as_str()).unwrap_or("");
                        let concl = run.get("conclusion").and_then(|v| v.as_str()).unwrap_or("");
                        statuses.push(map_github_check_run(st, concl));
                    }
                }
            }

            // 2. Traditional Commit Status API
            let status_url = format!(
                "{base}/repos/{}/{}/commits/{commit_sha}/status",
                repo_ref.owner, repo_ref.repo
            );
            let status_key = CacheKey::authenticated(
                "github",
                ProviderCapability::ContinuousIntegration.as_str(),
                format!(
                    "{}/{}/{}/status/{commit_sha}",
                    repo_ref.host, repo_ref.owner, repo_ref.repo
                ),
                auth_scope,
            );
            if let Ok(outcome) = runtime.get_cached(&status_key, &status_url, &headers, ttl_secs) {
                freshness = outcome.freshness;
                if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&outcome.payload)
                    && let Some(arr) = doc.get("statuses").and_then(|v| v.as_array())
                {
                    for s in arr {
                        let state = s.get("state").and_then(|v| v.as_str()).unwrap_or("");
                        statuses.push(map_commit_status_state(state));
                    }
                }
            }

            Ok(aggregate_ci_statuses(commit_sha, &statuses, freshness))
        }
        ForgeKind::GitLab => {
            let base = base_url_override
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://{}/api/v4", repo_ref.host));
            let proj_id = encode_path_segment(&format!("{}/{}", repo_ref.owner, repo_ref.repo));
            let url = format!(
                "{}/projects/{proj_id}/repository/commits/{commit_sha}/statuses",
                base.trim_end_matches('/')
            );
            let (headers, auth_scope) = gitlab_headers(auth_token);
            let key = CacheKey::authenticated(
                "gitlab",
                ProviderCapability::ContinuousIntegration.as_str(),
                format!(
                    "{}/{}/{}/statuses/{commit_sha}",
                    repo_ref.host, repo_ref.owner, repo_ref.repo
                ),
                auth_scope,
            );
            let outcome = runtime.get_cached(&key, &url, &headers, ttl_secs)?;
            let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
                (
                    ExecutionStatus::Failed,
                    format!("malformed GitLab CI JSON: {e}"),
                )
            })?;
            let statuses: Vec<CiStatus> = doc
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|s| {
                            map_commit_status_state(
                                s.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(aggregate_ci_statuses(
                commit_sha,
                &statuses,
                outcome.freshness,
            ))
        }
        ForgeKind::Forgejo => {
            let base = base_url_override
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://{}/api/v1", repo_ref.host));
            let url = format!(
                "{}/repos/{}/{}/commits/{commit_sha}/status",
                base.trim_end_matches('/'),
                repo_ref.owner,
                repo_ref.repo
            );
            let (headers, auth_scope) = forgejo_headers(auth_token);
            let key = CacheKey::authenticated(
                "forgejo",
                ProviderCapability::ContinuousIntegration.as_str(),
                format!(
                    "{}/{}/{}/status/{commit_sha}",
                    repo_ref.host, repo_ref.owner, repo_ref.repo
                ),
                auth_scope,
            );
            let outcome = runtime.get_cached(&key, &url, &headers, ttl_secs)?;
            let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
                (
                    ExecutionStatus::Failed,
                    format!("malformed Forgejo CI JSON: {e}"),
                )
            })?;
            let statuses: Vec<CiStatus> = doc
                .get("statuses")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|s| {
                            map_commit_status_state(
                                s.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(aggregate_ci_statuses(
                commit_sha,
                &statuses,
                outcome.freshness,
            ))
        }
        ForgeKind::Unknown => Err((
            ExecutionStatus::Unsupported,
            format!("unsupported forge host '{}'", repo_ref.host),
        )),
    }
}

fn aggregate_ci_statuses(
    commit_sha: &str,
    statuses: &[CiStatus],
    freshness: Freshness,
) -> ForgeCiReport {
    let total = statuses.len();
    let failed = statuses
        .iter()
        .filter(|s| matches!(s, CiStatus::Failed))
        .count();

    // Missing checks are NOT equivalent to passing checks
    let overall = if total == 0 {
        CiStatus::Unknown
    } else if failed > 0 {
        CiStatus::Failed
    } else if statuses.contains(&CiStatus::Running) {
        CiStatus::Running
    } else if statuses.contains(&CiStatus::Queued) {
        CiStatus::Queued
    } else if statuses.contains(&CiStatus::Cancelled) {
        CiStatus::Cancelled
    } else if statuses.contains(&CiStatus::Passed) {
        CiStatus::Passed
    } else if statuses.iter().all(|s| *s == CiStatus::Skipped) {
        CiStatus::Skipped
    } else {
        CiStatus::Neutral
    };

    let summary = match overall {
        CiStatus::Passed => format!(
            "all {total} CI check(s) passed for {}",
            &commit_sha[..commit_sha.len().min(8)]
        ),
        CiStatus::Failed => format!(
            "{failed}/{total} CI check(s) failed for {}",
            &commit_sha[..commit_sha.len().min(8)]
        ),
        CiStatus::Running | CiStatus::Queued => format!("CI checks in progress ({total} total)"),
        CiStatus::Unknown => "no CI checks reported for commit".to_string(),
        other => format!("CI status: {:?} ({total} checks)", other),
    };

    ForgeCiReport {
        subject: CiSubject::LocalCommit,
        commit: Some(commit_sha.to_string()),
        status: overall,
        total_checks: total,
        failed_checks: failed,
        summary,
        freshness,
    }
}

fn map_github_check_run(status: &str, conclusion: &str) -> CiStatus {
    match status {
        "queued" => CiStatus::Queued,
        "in_progress" => CiStatus::Running,
        "completed" => match conclusion {
            "success" => CiStatus::Passed,
            "failure" | "timed_out" | "action_required" => CiStatus::Failed,
            "cancelled" => CiStatus::Cancelled,
            "skipped" => CiStatus::Skipped,
            "neutral" => CiStatus::Neutral,
            _ => CiStatus::Unknown,
        },
        _ => CiStatus::Unknown,
    }
}

fn map_commit_status_state(state: &str) -> CiStatus {
    match state.trim().to_ascii_lowercase().as_str() {
        "success" | "passed" => CiStatus::Passed,
        "failure" | "failed" | "error" => CiStatus::Failed,
        "pending" | "running" => CiStatus::Running,
        "queued" | "created" => CiStatus::Queued,
        "canceled" | "cancelled" => CiStatus::Cancelled,
        "skipped" => CiStatus::Skipped,
        _ => CiStatus::Unknown,
    }
}

/// Returns `true` if `host` is an explicitly trusted host for `kind` (either its canonical
/// public host, the host of `base_url_override`, or an entry in `trusted_hosts`).
pub fn is_trusted_forge_host(
    kind: ForgeKind,
    host: &str,
    base_url_override: Option<&str>,
    trusted_hosts: &[String],
) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    let is_canonical = match kind {
        ForgeKind::GitHub => lower == "github.com",
        ForgeKind::GitLab => lower == "gitlab.com",
        ForgeKind::Forgejo => lower == "codeberg.org",
        ForgeKind::Unknown => false,
    };
    if is_canonical {
        return true;
    }
    if let Some(base) = base_url_override
        && let Ok(parsed) = url::Url::parse(base)
        && parsed
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case(&lower))
    {
        return true;
    }
    trusted_hosts
        .iter()
        .any(|h| h.trim().eq_ignore_ascii_case(&lower))
}

/// Resolves environment-scoped forge authentication tokens ONLY when `host` is explicitly trusted
/// for `kind`, ensuring tokens are never leaked to arbitrary hosts.
pub fn env_token_for_host(
    kind: ForgeKind,
    host: &str,
    base_url_override: Option<&str>,
    trusted_hosts: &[String],
) -> Option<String> {
    if !is_trusted_forge_host(kind, host, base_url_override, trusted_hosts) {
        return None;
    }
    env_token_for_forge(kind)
}

/// Resolves environment-scoped forge authentication tokens without ever forwarding
/// credentials across unrelated forge hosts.
pub fn env_token_for_forge(kind: ForgeKind) -> Option<String> {
    match kind {
        ForgeKind::GitHub => std::env::var("GITHUB_TOKEN")
            .or_else(|_| std::env::var("GH_TOKEN"))
            .ok()
            .filter(|s| !s.is_empty()),
        ForgeKind::GitLab => std::env::var("GITLAB_TOKEN").ok().filter(|s| !s.is_empty()),
        ForgeKind::Forgejo => std::env::var("FORGEJO_TOKEN")
            .or_else(|_| std::env::var("GITEA_TOKEN"))
            .ok()
            .filter(|s| !s.is_empty()),
        ForgeKind::Unknown => None,
    }
}

fn github_headers(token: Option<&str>) -> (BTreeMap<String, String>, String) {
    let mut h = BTreeMap::new();
    h.insert(
        "Accept".to_string(),
        "application/vnd.github+json".to_string(),
    );
    h.insert("X-GitHub-Api-Version".to_string(), "2022-11-28".to_string());
    if let Some(t) = token {
        h.insert("Authorization".to_string(), format!("Bearer {t}"));
        (h, "github-auth".to_string())
    } else {
        (h, "public".to_string())
    }
}

fn gitlab_headers(token: Option<&str>) -> (BTreeMap<String, String>, String) {
    let mut h = BTreeMap::new();
    if let Some(t) = token {
        h.insert("PRIVATE-TOKEN".to_string(), t.to_string());
        (h, "gitlab-auth".to_string())
    } else {
        (h, "public".to_string())
    }
}

fn forgejo_headers(token: Option<&str>) -> (BTreeMap<String, String>, String) {
    let mut h = BTreeMap::new();
    if let Some(t) = token {
        h.insert("Authorization".to_string(), format!("token {t}"));
        (h, "forgejo-auth".to_string())
    } else {
        (h, "public".to_string())
    }
}
