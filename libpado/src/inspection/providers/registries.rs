//! Native package, OCI container, and Terraform registry metadata providers
//! (Packagist, pub.dev, Hex.pm, crates.io, PyPI, npm, JSR, OCI Distribution v2, Terraform Registry v1).
//!
//! All requests flow through [`ProviderRuntime`] so offline mode, caching, ETag revalidation,
//! rate-limit backoff, and SSRF protections apply uniformly.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inspection::cache::CacheKey;
use crate::inspection::context::EcosystemId;
use crate::inspection::evidence::Freshness;
use crate::inspection::model::ExecutionStatus;
use crate::inspection::providers::{ProviderRuntime, encode_path_segment};

const DEFAULT_REGISTRY_TTL_SECS: u64 = 3600;

/// Supported native metadata registries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NativeRegistry {
    CratesIo,
    Npm,
    PyPi,
    Packagist,
    PubDev,
    HexPm,
    Jsr,
}

impl NativeRegistry {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CratesIo => "crates.io",
            Self::Npm => "npm",
            Self::PyPi => "pypi",
            Self::Packagist => "packagist",
            Self::PubDev => "pub.dev",
            Self::HexPm => "hex.pm",
            Self::Jsr => "jsr",
        }
    }

    /// Canonical policy config key in `[health.providers.<key>]`.
    pub fn config_key(self) -> &'static str {
        match self {
            Self::CratesIo => "crates-io",
            Self::Npm => "npm",
            Self::PyPi => "pypi",
            Self::Packagist => "packagist",
            Self::PubDev => "pub-dev",
            Self::HexPm => "hex-pm",
            Self::Jsr => "jsr",
        }
    }

    /// Resolves the matching native public registry for an ecosystem and optional registry URL.
    pub fn for_ecosystem(ecosystem: &EcosystemId, registry_url: Option<&str>) -> Option<Self> {
        if let Some(url) = registry_url {
            let lower = url.to_ascii_lowercase();
            if lower.contains("jsr.io") {
                return Some(Self::Jsr);
            }
            if lower.contains("npmjs.org") || lower.contains("yarnpkg.com") {
                return Some(Self::Npm);
            }
        }
        match ecosystem.purl_type() {
            "cargo" => Some(Self::CratesIo),
            "npm" => Some(Self::Npm),
            "pypi" => Some(Self::PyPi),
            "composer" => Some(Self::Packagist),
            "pub" => Some(Self::PubDev),
            "hex" => Some(Self::HexPm),
            "deno" => Some(Self::Jsr),
            _ => None,
        }
    }

    /// Builds the canonical public metadata API URL for `package_name`.
    pub fn metadata_url(self, package_name: &str) -> String {
        match self {
            Self::CratesIo => format!(
                "https://crates.io/api/v1/crates/{}",
                encode_path_segment(package_name)
            ),
            Self::Npm => format!(
                "https://registry.npmjs.org/{}",
                encode_path_segment(package_name)
            ),
            Self::PyPi => format!(
                "https://pypi.org/pypi/{}/json",
                encode_path_segment(package_name)
            ),
            Self::Packagist => {
                // Packagist expects `vendor/package` path segments preserved
                let path = package_name
                    .split('/')
                    .map(encode_path_segment)
                    .collect::<Vec<_>>()
                    .join("/");
                format!("https://repo.packagist.org/p2/{path}.json")
            }
            Self::PubDev => format!(
                "https://pub.dev/api/packages/{}",
                encode_path_segment(package_name)
            ),
            Self::HexPm => format!(
                "https://hex.pm/api/packages/{}",
                encode_path_segment(package_name)
            ),
            Self::Jsr => {
                let path = package_name
                    .split('/')
                    .map(encode_path_segment)
                    .collect::<Vec<_>>()
                    .join("/");
                format!("https://jsr.io/{path}/meta.json")
            }
        }
    }
}

/// Normalized summary extracted from a native registry metadata response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryPackageMeta {
    pub registry: NativeRegistry,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default)]
    pub deprecated: bool,
    #[serde(default = "default_live_freshness")]
    pub freshness: Freshness,
}

fn default_live_freshness() -> Freshness {
    Freshness::Live
}

/// Fetches and normalizes metadata for a single package from a native public registry.
pub fn fetch_registry_metadata(
    runtime: &mut ProviderRuntime<'_>,
    registry: NativeRegistry,
    package_name: &str,
) -> Result<RegistryPackageMeta, (ExecutionStatus, String)> {
    fetch_registry_metadata_with_ttl(runtime, registry, package_name, DEFAULT_REGISTRY_TTL_SECS)
}

/// Fetches and normalizes metadata for a single package with an explicit cache TTL.
pub fn fetch_registry_metadata_with_ttl(
    runtime: &mut ProviderRuntime<'_>,
    registry: NativeRegistry,
    package_name: &str,
    ttl_secs: u64,
) -> Result<RegistryPackageMeta, (ExecutionStatus, String)> {
    let url = registry.metadata_url(package_name);
    let key = CacheKey::public(
        registry.as_str(),
        "package-metadata",
        package_name.to_ascii_lowercase(),
    );
    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs)?;
    let json: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("invalid JSON from {}: {e}", registry.as_str()),
        )
    })?;
    let mut meta = parse_registry_payload(registry, package_name, &json);
    meta.freshness = outcome.freshness;
    Ok(meta)
}

/// Parses a registry JSON document into a normalized [`RegistryPackageMeta`].
pub fn parse_registry_payload(
    registry: NativeRegistry,
    package_name: &str,
    json: &serde_json::Value,
) -> RegistryPackageMeta {
    match registry {
        NativeRegistry::CratesIo => {
            let krate = json.get("crate");
            let latest_version = krate
                .and_then(|c| {
                    c.get("max_stable_version")
                        .or_else(|| c.get("newest_version"))
                })
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut versions: Vec<String> = json
                .get("versions")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter(|v| v.get("yanked").and_then(|y| y.as_bool()) != Some(true))
                        .filter_map(|v| v.get("num").and_then(|n| n.as_str()).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if versions.is_empty()
                && let Some(ref lv) = latest_version
            {
                versions.push(lv.clone());
            }
            let license = json
                .get("versions")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.get("license"))
                .and_then(|l| l.as_str())
                .map(str::to_string);
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version,
                versions,
                license,
                homepage: krate
                    .and_then(|c| c.get("homepage").or_else(|| c.get("repository")))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                deprecated: false,
                freshness: Freshness::Live,
            }
        }
        NativeRegistry::Npm => {
            let latest_version = json
                .get("dist-tags")
                .and_then(|d| d.get("latest"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut versions: Vec<String> = json
                .get("versions")
                .and_then(|v| v.as_object())
                .map(|obj| obj.keys().cloned().collect())
                .unwrap_or_default();
            if versions.is_empty()
                && let Some(ref lv) = latest_version
            {
                versions.push(lv.clone());
            }
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version,
                versions,
                license: json
                    .get("license")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                homepage: json
                    .get("homepage")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                deprecated: json.get("deprecated").is_some(),
                freshness: Freshness::Live,
            }
        }
        NativeRegistry::PyPi => {
            let info = json.get("info");
            let latest_version = info
                .and_then(|i| i.get("version"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut versions: Vec<String> = json
                .get("releases")
                .and_then(|r| r.as_object())
                .map(|obj| obj.keys().cloned().collect())
                .unwrap_or_default();
            if versions.is_empty()
                && let Some(ref lv) = latest_version
            {
                versions.push(lv.clone());
            }
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version,
                versions,
                license: info
                    .and_then(|i| i.get("license"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                homepage: info
                    .and_then(|i| i.get("home_page"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                deprecated: false,
                freshness: Freshness::Live,
            }
        }
        NativeRegistry::Packagist => {
            let entries = json
                .get("packages")
                .and_then(|p| p.get(package_name))
                .and_then(|v| v.as_array());
            let first = entries.and_then(|arr| arr.first());
            let versions: Vec<String> = entries
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| {
                            e.get("version")
                                .and_then(|v| v.as_str())
                                .map(|v| v.trim_start_matches('v').to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version: first
                    .and_then(|f| f.get("version"))
                    .and_then(|v| v.as_str())
                    .map(|v| v.trim_start_matches('v').to_string()),
                versions,
                license: first
                    .and_then(|f| f.get("license"))
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                homepage: first
                    .and_then(|f| f.get("homepage"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                deprecated: first.is_some_and(|f| {
                    f.get("abandoned")
                        .is_some_and(|v| v.as_bool() == Some(true) || v.is_string())
                }),
                freshness: Freshness::Live,
            }
        }
        NativeRegistry::PubDev => {
            let latest = json.get("latest");
            let latest_version = latest
                .and_then(|l| l.get("version"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut versions: Vec<String> = json
                .get("versions")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| {
                            e.get("version")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if versions.is_empty()
                && let Some(ref lv) = latest_version
            {
                versions.push(lv.clone());
            }
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version,
                versions,
                license: None,
                homepage: latest
                    .and_then(|l| l.get("pubspec"))
                    .and_then(|p| p.get("homepage"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                deprecated: json
                    .get("isDiscontinued")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                freshness: Freshness::Live,
            }
        }
        NativeRegistry::HexPm => {
            let latest_version = json
                .get("latest_stable_version")
                .or_else(|| json.get("latest_version"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut versions: Vec<String> = json
                .get("releases")
                .and_then(|r| r.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| {
                            e.get("version")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if versions.is_empty()
                && let Some(ref lv) = latest_version
            {
                versions.push(lv.clone());
            }
            let deprecated = json
                .get("retirements")
                .and_then(|r| r.as_object())
                .is_some_and(|m| !m.is_empty());
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version,
                versions,
                license: json
                    .get("meta")
                    .and_then(|m| m.get("licenses"))
                    .and_then(|l| l.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                homepage: json
                    .get("html_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                deprecated,
                freshness: Freshness::Live,
            }
        }
        NativeRegistry::Jsr => {
            let latest_version = json
                .get("latest")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut versions: Vec<String> = json
                .get("versions")
                .and_then(|v| v.as_object())
                .map(|obj| {
                    obj.iter()
                        .filter(|(_, meta)| {
                            meta.get("yanked").and_then(|y| y.as_bool()) != Some(true)
                        })
                        .map(|(ver, _)| ver.clone())
                        .collect()
                })
                .unwrap_or_default();
            if versions.is_empty()
                && let Some(ref lv) = latest_version
            {
                versions.push(lv.clone());
            }
            RegistryPackageMeta {
                registry,
                name: package_name.to_string(),
                latest_version,
                versions,
                license: None,
                homepage: Some(format!("https://jsr.io/{package_name}")),
                deprecated: false,
                freshness: Freshness::Live,
            }
        }
    }
}

/// Builds the OCI Distribution v2 tag-listing URL for a registry/repository pair.
pub fn oci_tags_url(registry_host: &str, repository: &str) -> String {
    let repo = if !repository.contains('/') && registry_host.contains("docker.io") {
        format!("library/{repository}")
    } else {
        repository.to_string()
    };
    format!("https://{registry_host}/v2/{repo}/tags/list")
}

/// Normalized OCI tag list metadata from an OCI Distribution v2 registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OciTagsMeta {
    pub registry_host: String,
    pub repository: String,
    pub tags: Vec<String>,
    pub freshness: Freshness,
}

/// Fetches available tags for an OCI container repository via Distribution v2 API.
pub fn fetch_oci_tags(
    runtime: &mut ProviderRuntime<'_>,
    registry_host: &str,
    repository: &str,
    ttl_secs: u64,
) -> Result<OciTagsMeta, (ExecutionStatus, String)> {
    let url = oci_tags_url(registry_host, repository);
    let key = CacheKey::public(
        "oci-registry",
        "package-versions",
        format!("{registry_host}/{repository}"),
    );
    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs)?;
    let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("invalid OCI tags JSON: {e}"),
        )
    })?;
    let tags: Vec<String> = doc
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Ok(OciTagsMeta {
        registry_host: registry_host.to_string(),
        repository: repository.to_string(),
        tags,
        freshness: outcome.freshness,
    })
}

/// Builds the Terraform Registry v1 provider versions URL.
pub fn terraform_provider_versions_url(namespace: &str, provider_type: &str) -> String {
    format!(
        "https://registry.terraform.io/v1/providers/{}/{}/versions",
        encode_path_segment(namespace),
        encode_path_segment(provider_type)
    )
}

/// Normalized Terraform Registry v1 provider versions summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerraformProviderMeta {
    pub namespace: String,
    pub provider_type: String,
    pub versions: Vec<String>,
    pub freshness: Freshness,
}

/// Fetches available versions for a Terraform provider from the Terraform Registry v1 API.
pub fn fetch_terraform_provider_versions(
    runtime: &mut ProviderRuntime<'_>,
    namespace: &str,
    provider_type: &str,
    ttl_secs: u64,
) -> Result<TerraformProviderMeta, (ExecutionStatus, String)> {
    let url = terraform_provider_versions_url(namespace, provider_type);
    let key = CacheKey::public(
        "terraform-registry",
        "package-versions",
        format!("{namespace}/{provider_type}"),
    );
    let outcome = runtime.get_cached(&key, &url, &BTreeMap::new(), ttl_secs)?;
    let doc: serde_json::Value = serde_json::from_str(&outcome.payload).map_err(|e| {
        (
            ExecutionStatus::Failed,
            format!("invalid Terraform Registry JSON: {e}"),
        )
    })?;
    let versions: Vec<String> = doc
        .get("versions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("version")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(TerraformProviderMeta {
        namespace: namespace.to_string(),
        provider_type: provider_type.to_string(),
        versions,
        freshness: outcome.freshness,
    })
}
