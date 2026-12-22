//! deps.dev v3 package metadata and version intelligence provider.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inspection::cache::CacheKey;
use crate::inspection::context::EcosystemId;
use crate::inspection::evidence::Freshness;
use crate::inspection::model::ExecutionStatus;
use crate::inspection::providers::{ProviderCapability, ProviderRuntime, encode_path_segment};

pub const DEFAULT_DEPS_DEV_BASE_URL: &str = "https://api.deps.dev";

/// Normalized package versions summary from deps.dev v3.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepsDevPackageInfo {
    pub versions: Vec<String>,
    pub default_version: Option<String>,
    pub freshness: Freshness,
}

/// Normalized version-specific metadata from deps.dev v3.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepsDevVersionInfo {
    pub licenses: Vec<String>,
    pub is_deprecated: bool,
    pub advisory_ids: Vec<String>,
    pub published_at: Option<String>,
    pub freshness: Freshness,
}

/// Fetches available versions for `(ecosystem, name)` from deps.dev v3.
pub fn fetch_package_versions(
    runtime: &mut ProviderRuntime<'_>,
    base_url: Option<&str>,
    ecosystem: &EcosystemId,
    name: &str,
    ttl_secs: u64,
) -> Result<DepsDevPackageInfo, (ExecutionStatus, String)> {
    let Some(system) = ecosystem.deps_dev_system() else {
        return Err((
            ExecutionStatus::Unsupported,
            format!("deps.dev does not support ecosystem '{ecosystem}'"),
        ));
    };

    let base = base_url
        .unwrap_or(DEFAULT_DEPS_DEV_BASE_URL)
        .trim_end_matches('/');
    let encoded_name = encode_path_segment(name);
    let url = format!("{base}/v3/systems/{system}/packages/{encoded_name}");
    let key = CacheKey::public(
        "deps-dev",
        ProviderCapability::PackageVersions.as_str(),
        format!("{system}:{name}"),
    );

    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs)?;
    let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("malformed deps.dev JSON: {e}"),
        )
    })?;

    let mut versions = Vec::new();
    let mut default_version = None;
    if let Some(arr) = doc.get("versions").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(ver) = item
                .get("versionKey")
                .and_then(|k| k.get("version"))
                .and_then(|v| v.as_str())
            {
                versions.push(ver.to_string());
                if item.get("isDefault").and_then(|v| v.as_bool()) == Some(true) {
                    default_version = Some(ver.to_string());
                }
            }
        }
    }

    Ok(DepsDevPackageInfo {
        versions,
        default_version,
        freshness: outcome.freshness,
    })
}

/// Fetches version-specific metadata (licenses, deprecation, advisory refs) from deps.dev v3.
pub fn fetch_version_metadata(
    runtime: &mut ProviderRuntime<'_>,
    base_url: Option<&str>,
    ecosystem: &EcosystemId,
    name: &str,
    version: &str,
    ttl_secs: u64,
) -> Result<DepsDevVersionInfo, (ExecutionStatus, String)> {
    let Some(system) = ecosystem.deps_dev_system() else {
        return Err((
            ExecutionStatus::Unsupported,
            format!("deps.dev does not support ecosystem '{ecosystem}'"),
        ));
    };

    let base = base_url
        .unwrap_or(DEFAULT_DEPS_DEV_BASE_URL)
        .trim_end_matches('/');
    let encoded_name = encode_path_segment(name);
    let encoded_ver = encode_path_segment(version);
    let url = format!("{base}/v3/systems/{system}/packages/{encoded_name}/versions/{encoded_ver}");
    let key = CacheKey::public(
        "deps-dev",
        ProviderCapability::PackageMetadata.as_str(),
        format!("{system}:{name}@{version}"),
    );

    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs)?;
    let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("malformed deps.dev JSON: {e}"),
        )
    })?;

    let licenses: Vec<String> = doc
        .get("licenses")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let is_deprecated = doc
        .get("isDeprecated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let advisory_ids: Vec<String> = doc
        .get("advisoryKeys")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|k| k.get("id").and_then(|id| id.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let published_at = doc
        .get("publishedAt")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Ok(DepsDevVersionInfo {
        licenses,
        is_deprecated,
        advisory_ids,
        published_at,
        freshness: outcome.freshness,
    })
}
