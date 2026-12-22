//! Security enrichment providers: CISA KEV (Known Exploited Vulnerabilities)
//! and FIRST EPSS (Exploit Prediction Scoring System).
//!
//! Kept strictly separate from advisory severity so exploitation status,
//! probability, and severity are never conflated.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::inspection::cache::CacheKey;
use crate::inspection::model::ExecutionStatus;
use crate::inspection::providers::ProviderRuntime;

pub const CISA_KEV_URL: &str =
    "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json";
pub const FIRST_EPSS_API: &str = "https://api.first.org/data/v1/epss";

const ENRICHMENT_TTL_SECS: u64 = 24 * 3600;

/// Parsed CISA Known Exploited Vulnerabilities catalog (CVE IDs only).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CisaKevCatalog {
    pub cves: BTreeSet<String>,
}

impl CisaKevCatalog {
    pub fn parse(raw_json: &str) -> Result<Self, String> {
        let doc: serde_json::Value =
            serde_json::from_str(raw_json).map_err(|e| format!("invalid CISA KEV JSON: {e}"))?;
        let mut cves = BTreeSet::new();
        if let Some(list) = doc.get("vulnerabilities").and_then(|v| v.as_array()) {
            for item in list {
                if let Some(id) = item.get("cveID").and_then(|v| v.as_str()) {
                    cves.insert(id.to_ascii_uppercase());
                }
            }
        }
        Ok(Self { cves })
    }

    pub fn is_known_exploited(&self, cve_id: &str) -> bool {
        self.cves.contains(&cve_id.trim().to_ascii_uppercase())
    }
}

/// Fetches the CISA KEV catalog via [`ProviderRuntime`].
pub fn fetch_cisa_kev(
    runtime: &mut ProviderRuntime<'_>,
) -> Result<CisaKevCatalog, (ExecutionStatus, String)> {
    let key = CacheKey::public("cisa-kev", "advisories", "catalog");
    let outcome = runtime.get_cached(&key, CISA_KEV_URL, &BTreeMap::new(), ENRICHMENT_TTL_SECS)?;
    CisaKevCatalog::parse(&outcome.payload).map_err(|e| (ExecutionStatus::Failed, e))
}

/// Independent EPSS exploitation probability estimate for a CVE.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpssScore {
    pub cve: String,
    pub epss: f64,
    pub percentile: f64,
}

/// Parses a FIRST EPSS API response into a map of uppercase CVE ID -> [`EpssScore`].
pub fn parse_epss_response(raw_json: &str) -> Result<BTreeMap<String, EpssScore>, String> {
    let doc: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid EPSS JSON: {e}"))?;
    let mut out = BTreeMap::new();
    if let Some(data) = doc.get("data").and_then(|v| v.as_array()) {
        for item in data {
            let Some(cve) = item.get("cve").and_then(|v| v.as_str()) else {
                continue;
            };
            let epss = item
                .get("epss")
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse::<f64>().ok())
                        .or_else(|| v.as_f64())
                })
                .unwrap_or(0.0);
            let percentile = item
                .get("percentile")
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse::<f64>().ok())
                        .or_else(|| v.as_f64())
                })
                .unwrap_or(0.0);
            let key = cve.to_ascii_uppercase();
            out.insert(
                key.clone(),
                EpssScore {
                    cve: key,
                    epss,
                    percentile,
                },
            );
        }
    }
    Ok(out)
}

/// Fetches FIRST EPSS scores for the requested CVE IDs via [`ProviderRuntime`].
pub fn fetch_epss_scores(
    runtime: &mut ProviderRuntime<'_>,
    cve_ids: &[String],
) -> Result<BTreeMap<String, EpssScore>, (ExecutionStatus, String)> {
    let mut normalized: Vec<String> = cve_ids
        .iter()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.starts_with("CVE-"))
        .collect();
    normalized.sort();
    normalized.dedup();
    if normalized.is_empty() {
        return Ok(BTreeMap::new());
    }
    let query = normalized.join(",");
    let url = format!("{FIRST_EPSS_API}?cve={query}");
    let key = CacheKey::public("first-epss", "advisories", &query);
    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ENRICHMENT_TTL_SECS)?;
    parse_epss_response(&outcome.payload).map_err(|e| (ExecutionStatus::Failed, e))
}
