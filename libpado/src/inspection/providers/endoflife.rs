//! endoflife.date v1 runtime & platform support lifecycle provider.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inspection::cache::CacheKey;
use crate::inspection::evidence::Freshness;
use crate::inspection::model::ExecutionStatus;
use crate::inspection::providers::{ProviderCapability, ProviderRuntime, encode_path_segment};

pub const DEFAULT_ENDOFLIFE_BASE_URL: &str = "https://endoflife.date";

/// Normalized lifecycle status for a specific product release cycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCycleInfo {
    pub product: String,
    pub cycle: String,
    pub is_eol: bool,
    pub is_lts: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eol_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    pub freshness: Freshness,
}

/// Maps a detected tool name and version string to an `endoflife.date` `(product, cycle)` pair.
pub fn map_tool_to_eol_cycle(tool: &str, version: &str) -> Option<(String, String)> {
    let cleaned = version
        .trim()
        .trim_start_matches(['v', '^', '~', '>', '<', '='])
        .trim();
    let mut parts = cleaned.split('.');
    let major = parts
        .next()?
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>();
    if major.is_empty() {
        return None;
    }
    let minor = parts
        .next()
        .map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
        })
        .filter(|s| !s.is_empty());

    match tool.trim().to_ascii_lowercase().as_str() {
        "python" | "python3" => minor.map(|m| ("python".to_string(), format!("{major}.{m}"))),
        "node" | "nodejs" | "node.js" => Some(("nodejs".to_string(), major)),
        "go" | "golang" => minor.map(|m| ("go".to_string(), format!("{major}.{m}"))),
        "ruby" => minor.map(|m| ("ruby".to_string(), format!("{major}.{m}"))),
        "php" => minor.map(|m| ("php".to_string(), format!("{major}.{m}"))),
        "dotnet" | ".net" => Some((
            "dotnet".to_string(),
            format!("{major}.{}", minor.as_deref().unwrap_or("0")),
        )),
        "java" | "jdk" => Some(("eclipse-temurin".to_string(), major)),
        "postgresql" | "postgres" => Some(("postgresql".to_string(), major)),
        "redis" => minor.map(|m| ("redis".to_string(), format!("{major}.{m}"))),
        _ => None,
    }
}

/// Fetches lifecycle metadata for `(product, cycle)` from `endoflife.date` v1 API.
pub fn fetch_release_cycle(
    runtime: &mut ProviderRuntime<'_>,
    base_url: Option<&str>,
    product: &str,
    cycle: &str,
    today: NaiveDate,
    ttl_secs: u64,
) -> Result<Option<ReleaseCycleInfo>, (ExecutionStatus, String)> {
    let base = base_url
        .unwrap_or(DEFAULT_ENDOFLIFE_BASE_URL)
        .trim_end_matches('/');
    let url = format!("{base}/api/v1/products/{}", encode_path_segment(product));
    let key = CacheKey::public(
        "endoflife",
        ProviderCapability::ReleaseLifecycle.as_str(),
        product.to_ascii_lowercase(),
    );

    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs)?;
    let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("malformed endoflife.date JSON: {e}"),
        )
    })?;

    // v1 API returns `{ "result": { "releases": [...] } }`; also tolerate legacy top-level array
    let releases = doc
        .get("result")
        .and_then(|r| r.get("releases"))
        .and_then(|v| v.as_array())
        .or_else(|| doc.as_array());

    let Some(releases) = releases else {
        return Ok(None);
    };

    for rel in releases {
        let name = rel
            .get("name")
            .or_else(|| rel.get("cycle"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if name != cycle {
            continue;
        }

        let is_lts = rel
            .get("isLts")
            .or_else(|| rel.get("lts"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let eol_date = rel
            .get("eolFrom")
            .or_else(|| rel.get("eol"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let is_eol = if let Some(b) = rel
            .get("isEol")
            .or_else(|| rel.get("eol"))
            .and_then(|v| v.as_bool())
        {
            b
        } else if let Some(ref date_str) = eol_date {
            NaiveDate::parse_from_str(date_str, "%Y-%m-%d")
                .map(|d| today > d)
                .unwrap_or(false)
        } else {
            false
        };

        let latest = rel
            .get("latest")
            .and_then(|l| {
                l.get("name")
                    .and_then(|n| n.as_str())
                    .or_else(|| l.as_str())
            })
            .map(str::to_string);

        return Ok(Some(ReleaseCycleInfo {
            product: product.to_string(),
            cycle: cycle.to_string(),
            is_eol,
            is_lts,
            eol_date,
            latest,
            freshness: outcome.freshness,
        }));
    }

    Ok(None)
}
