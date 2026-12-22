//! OSV.dev v1 batched vulnerability query and advisory normalization provider.
//!
//! Enforces:
//! - Batched `POST /v1/querybatch` queries with pagination support.
//! - Separate caching of full advisory records from `GET /v1/vulns/{id}`.
//! - Deduplication by canonical advisory ID and documented aliases.
//! - Explicit distinction of withdrawn advisories and unknown severity (never mapped to low).

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::inspection::cache::CacheKey;
use crate::inspection::evidence::Freshness;
use crate::inspection::model::{ExecutionStatus, NetworkMode, PlannedOperation};
use crate::inspection::providers::{ProviderCapability, ProviderRuntime, encode_path_segment};
use crate::inspection::transport::{HttpRequest, TransportError};

pub const DEFAULT_OSV_BASE_URL: &str = "https://api.osv.dev";

/// Normalized advisory severity rating.
///
/// Unknown severity is preserved explicitly and never silently downgraded to `Low`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdvisorySeverity {
    Unknown,
    Low,
    Moderate,
    High,
    Critical,
}

/// Normalized vulnerability advisory record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalizedAdvisory {
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub summary: Option<String>,
    pub severity: AdvisorySeverity,
    #[serde(default)]
    pub severity_vectors: Vec<String>,
    #[serde(default)]
    pub fixed_versions: Vec<String>,
    pub published: Option<String>,
    pub modified: Option<String>,
    pub withdrawn: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    pub freshness: Freshness,
    /// Separate exploitation signal from CISA KEV (never conflated with `severity`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_exploited: Option<bool>,
    /// Separate exploitation probability from FIRST EPSS (never conflated with `severity`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epss_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epss_percentile: Option<f64>,
}

impl NormalizedAdvisory {
    pub fn is_withdrawn(&self) -> bool {
        self.withdrawn.is_some()
    }

    /// Returns all CVE identifiers associated with this advisory (`id` + `aliases`).
    pub fn cve_ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        for cand in std::iter::once(&self.id).chain(&self.aliases) {
            let up = cand.trim().to_ascii_uppercase();
            if up.starts_with("CVE-") && !out.contains(&up) {
                out.push(up);
            }
        }
        out
    }
}

/// Result of querying OSV for a set of resolved PURLs.
#[derive(Debug, Clone)]
pub struct OsvBatchResult {
    /// Map from input PURL -> deduplicated active advisories.
    pub advisories_by_purl: BTreeMap<String, Vec<NormalizedAdvisory>>,
    /// Input PURLs that could not be checked due to offline/cache miss/error.
    pub unchecked_purls: Vec<String>,
    pub status: ExecutionStatus,
    pub message: Option<String>,
}

/// Queries OSV.dev for a deduplicated list of exact resolved PURLs.
pub fn query_batch_purls(
    runtime: &mut ProviderRuntime<'_>,
    base_url: Option<&str>,
    purls: &[String],
    ttl_secs: u64,
) -> OsvBatchResult {
    let mut advisories_by_purl: BTreeMap<String, Vec<NormalizedAdvisory>> = BTreeMap::new();
    let mut unchecked_purls: Vec<String> = Vec::new();

    if purls.is_empty() {
        return OsvBatchResult {
            advisories_by_purl,
            unchecked_purls,
            status: ExecutionStatus::Complete,
            message: None,
        };
    }

    if runtime.mode == NetworkMode::Local {
        return OsvBatchResult {
            advisories_by_purl,
            unchecked_purls: purls.to_vec(),
            status: ExecutionStatus::Disabled,
            message: Some("skipped in --local mode".to_string()),
        };
    }

    let now = Utc::now();
    let mut pending_purls: Vec<String> = Vec::new();
    let mut purl_to_vuln_ids: BTreeMap<String, Vec<String>> = BTreeMap::new();

    // 1. Check cache per PURL first
    for purl in purls {
        let key = CacheKey::public("osv", "purl-advisories", purl);
        if runtime.mode.allows_cache_read()
            && runtime.mode != NetworkMode::Refresh
            && let Some(entry) = runtime.cache.get(&key)
            && (!entry.is_expired(now)
                || (runtime.mode == NetworkMode::Offline && runtime.stale_if_error))
            && let Ok(ids) = serde_json::from_str::<Vec<String>>(&entry.payload)
        {
            runtime.cache_hits += 1;
            purl_to_vuln_ids.insert(purl.clone(), ids);
            continue;
        }
        pending_purls.push(purl.clone());
    }

    let mut overall_status = ExecutionStatus::Complete;
    let mut overall_message: Option<String> = None;

    // 2. Query remote /v1/querybatch for uncached PURLs if online
    if !pending_purls.is_empty() {
        if runtime.mode == NetworkMode::Offline {
            unchecked_purls.extend(pending_purls);
            overall_status = ExecutionStatus::Partial;
            overall_message = Some("some packages not in OSV cache (--offline)".to_string());
        } else if runtime.mode.is_dry_run() {
            let base = base_url
                .unwrap_or(DEFAULT_OSV_BASE_URL)
                .trim_end_matches('/');
            runtime.planned.push(PlannedOperation {
                provider: "osv".to_string(),
                action: "POST".to_string(),
                target: format!("{base}/v1/querybatch"),
                reason: format!("query {} resolved package identities", pending_purls.len()),
            });
            unchecked_purls.extend(pending_purls);
            overall_status = ExecutionStatus::Disabled;
            overall_message = Some("dry-run: batch query planned only".to_string());
        } else {
            let base = base_url
                .unwrap_or(DEFAULT_OSV_BASE_URL)
                .trim_end_matches('/');
            let url = format!("{base}/v1/querybatch");

            for chunk in pending_purls.chunks(100) {
                let queries: Vec<serde_json::Value> = chunk
                    .iter()
                    .map(|p| serde_json::json!({ "package": { "purl": p } }))
                    .collect();
                let body = serde_json::json!({ "queries": queries }).to_string();
                let req =
                    HttpRequest::post_json(&url, body).with_timeout(runtime.request_timeout_secs);

                runtime.requests_made += 1;
                match runtime.transport.send(&req) {
                    Ok(resp) => {
                        match serde_json::from_str::<serde_json::Value>(&resp.body) {
                            Ok(doc) => {
                                let results = doc
                                    .get("results")
                                    .and_then(|v| v.as_array())
                                    .cloned()
                                    .unwrap_or_default();
                                for (idx, purl) in chunk.iter().enumerate() {
                                    let entry = results.get(idx);
                                    let mut ids: Vec<String> = entry
                                        .and_then(|r| r.get("vulns"))
                                        .and_then(|v| v.as_array())
                                        .map(|arr| {
                                            arr.iter()
                                                .filter_map(|v| {
                                                    v.get("id")
                                                        .and_then(|s| s.as_str())
                                                        .map(str::to_string)
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();

                                    // Handle pagination if `next_page_token` is present
                                    let mut next_token = entry
                                        .and_then(|r| r.get("next_page_token"))
                                        .and_then(|t| t.as_str())
                                        .map(str::to_string);
                                    while let Some(token) = next_token.take() {
                                        let page_body = serde_json::json!({
                                            "package": { "purl": purl },
                                            "page_token": token,
                                        })
                                        .to_string();
                                        let page_req = HttpRequest::post_json(
                                            format!("{base}/v1/query"),
                                            page_body,
                                        )
                                        .with_timeout(runtime.request_timeout_secs);
                                        runtime.requests_made += 1;
                                        if let Ok(page_resp) = runtime.transport.send(&page_req)
                                            && let Ok(page_doc) =
                                                serde_json::from_str::<serde_json::Value>(
                                                    &page_resp.body,
                                                )
                                        {
                                            if let Some(vulns) =
                                                page_doc.get("vulns").and_then(|v| v.as_array())
                                            {
                                                for v in vulns {
                                                    if let Some(id) =
                                                        v.get("id").and_then(|s| s.as_str())
                                                    {
                                                        ids.push(id.to_string());
                                                    }
                                                }
                                            }
                                            next_token = page_doc
                                                .get("next_page_token")
                                                .and_then(|t| t.as_str())
                                                .map(str::to_string);
                                        }
                                    }

                                    let key = CacheKey::public("osv", "purl-advisories", purl);
                                    if let Ok(serialized) = serde_json::to_string(&ids) {
                                        runtime.cache.put(&key, &serialized, None, ttl_secs);
                                    }
                                    purl_to_vuln_ids.insert(purl.clone(), ids);
                                }
                            }
                            Err(e) => {
                                unchecked_purls.extend(chunk.iter().cloned());
                                overall_status = ExecutionStatus::Failed;
                                overall_message = Some(format!("malformed OSV batch JSON: {e}"));
                            }
                        }
                    }
                    Err(err) => {
                        if let TransportError::RateLimited {
                            retry_after_secs, ..
                        } = &err
                        {
                            let secs = retry_after_secs.unwrap_or(60) as i64;
                            runtime.cache.set_backoff(
                                "osv",
                                ProviderCapability::Advisories.as_str(),
                                now + Duration::seconds(secs),
                            );
                        }
                        unchecked_purls.extend(chunk.iter().cloned());
                        overall_status = match err {
                            TransportError::RateLimited { .. }
                            | TransportError::Timeout(_)
                            | TransportError::Unavailable(_) => ExecutionStatus::Unavailable,
                            _ => ExecutionStatus::Failed,
                        };
                        overall_message = Some(err.to_string());
                    }
                }
            }
        }
    }

    // 3. Fetch full advisory records (cached individually by advisory ID) and deduplicate aliases
    let mut fetched_vulns: BTreeMap<String, NormalizedAdvisory> = BTreeMap::new();
    let unique_ids: BTreeSet<String> = purl_to_vuln_ids
        .values()
        .flat_map(|v| v.iter().cloned())
        .collect();

    let base = base_url
        .unwrap_or(DEFAULT_OSV_BASE_URL)
        .trim_end_matches('/');
    for adv_id in unique_ids {
        let url = format!("{base}/v1/vulns/{}", encode_path_segment(&adv_id));
        let key = CacheKey::public("osv", "advisory", &adv_id);
        match runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs) {
            Ok(outcome) => {
                if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&outcome.payload) {
                    let parsed = parse_osv_advisory(&doc, &adv_id, outcome.freshness);
                    fetched_vulns.insert(adv_id, parsed);
                }
            }
            Err((st, msg)) => {
                if overall_status == ExecutionStatus::Complete {
                    overall_status = st;
                    overall_message = Some(msg);
                }
            }
        }
    }

    for (purl, ids) in purl_to_vuln_ids {
        let mut raw_list: Vec<NormalizedAdvisory> = ids
            .into_iter()
            .filter_map(|id| fetched_vulns.get(&id).cloned())
            .filter(|adv| !adv.is_withdrawn())
            .collect();
        deduplicate_advisories(&mut raw_list);
        advisories_by_purl.insert(purl, raw_list);
    }

    if !unchecked_purls.is_empty() && overall_status == ExecutionStatus::Complete {
        overall_status = ExecutionStatus::Partial;
    }

    OsvBatchResult {
        advisories_by_purl,
        unchecked_purls,
        status: overall_status,
        message: overall_message,
    }
}

/// Deduplicates advisories sharing canonical IDs or documented aliases.
pub fn deduplicate_advisories(advisories: &mut Vec<NormalizedAdvisory>) {
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();
    let mut deduped: Vec<NormalizedAdvisory> = Vec::with_capacity(advisories.len());

    for adv in advisories.drain(..) {
        let already_seen =
            seen_ids.contains(&adv.id) || adv.aliases.iter().any(|a| seen_ids.contains(a));
        if already_seen {
            continue;
        }
        seen_ids.insert(adv.id.clone());
        for alias in &adv.aliases {
            seen_ids.insert(alias.clone());
        }
        deduped.push(adv);
    }

    *advisories = deduped;
}

fn parse_osv_advisory(
    doc: &serde_json::Value,
    fallback_id: &str,
    freshness: Freshness,
) -> NormalizedAdvisory {
    let id = doc
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_id)
        .to_string();

    let aliases: Vec<String> = doc
        .get("aliases")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let summary = doc
        .get("summary")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let published = doc
        .get("published")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let modified = doc
        .get("modified")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let withdrawn = doc
        .get("withdrawn")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let mut severity_vectors = Vec::new();
    let mut severity = AdvisorySeverity::Unknown;

    if let Some(sev_str) = doc
        .get("database_specific")
        .and_then(|d| d.get("severity"))
        .and_then(|v| v.as_str())
    {
        severity = parse_severity_label(sev_str);
    }

    if let Some(arr) = doc.get("severity").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(score) = item.get("score").and_then(|v| v.as_str()) {
                severity_vectors.push(score.to_string());
                if severity == AdvisorySeverity::Unknown {
                    // Check for plain numeric CVSS score if provided
                    if let Ok(num) = score.parse::<f32>() {
                        severity = cvss_score_to_severity(num);
                    }
                }
            }
        }
    }

    let mut fixed_versions = Vec::new();
    if let Some(affected) = doc.get("affected").and_then(|v| v.as_array()) {
        for aff in affected {
            if let Some(ranges) = aff.get("ranges").and_then(|v| v.as_array()) {
                for r in ranges {
                    if let Some(events) = r.get("events").and_then(|v| v.as_array()) {
                        for ev in events {
                            if let Some(fixed) = ev.get("fixed").and_then(|v| v.as_str())
                                && !fixed_versions.iter().any(|f| f == fixed)
                            {
                                fixed_versions.push(fixed.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    let references: Vec<String> = doc
        .get("references")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("url").and_then(|u| u.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    NormalizedAdvisory {
        id,
        aliases,
        summary,
        severity,
        severity_vectors,
        fixed_versions,
        published,
        modified,
        withdrawn,
        references,
        freshness,
        known_exploited: None,
        epss_score: None,
        epss_percentile: None,
    }
}

fn parse_severity_label(label: &str) -> AdvisorySeverity {
    match label.trim().to_ascii_uppercase().as_str() {
        "CRITICAL" => AdvisorySeverity::Critical,
        "HIGH" => AdvisorySeverity::High,
        "MODERATE" | "MEDIUM" => AdvisorySeverity::Moderate,
        "LOW" => AdvisorySeverity::Low,
        _ => AdvisorySeverity::Unknown,
    }
}

fn cvss_score_to_severity(score: f32) -> AdvisorySeverity {
    if score >= 9.0 {
        AdvisorySeverity::Critical
    } else if score >= 7.0 {
        AdvisorySeverity::High
    } else if score >= 4.0 {
        AdvisorySeverity::Moderate
    } else if score > 0.0 {
        AdvisorySeverity::Low
    } else {
        AdvisorySeverity::Unknown
    }
}
