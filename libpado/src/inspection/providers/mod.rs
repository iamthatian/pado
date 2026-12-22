//! Capability-oriented remote intelligence providers with caching, deduplication, and privacy controls.

pub mod deps_dev;
pub mod endoflife;
pub mod forge;
pub mod osv;
pub mod registries;
pub mod security_enrichment;

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inspection::cache::{CacheKey, IntelligenceCache};
use crate::inspection::evidence::Freshness;
use crate::inspection::inventory::ResolvedComponent;
use crate::inspection::model::{ExecutionStatus, NetworkMode, PlannedOperation};
use crate::inspection::transport::{HttpRequest, HttpTransport, TransportError};

/// Discrete intelligence capabilities offered by providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderCapability {
    PackageVersions,
    PackageMetadata,
    DependencyGraph,
    Advisories,
    Licenses,
    ReleaseLifecycle,
    RepositoryMetadata,
    ContinuousIntegration,
    Releases,
    SecurityPractices,
}

impl ProviderCapability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PackageVersions => "package-versions",
            Self::PackageMetadata => "package-metadata",
            Self::DependencyGraph => "dependency-graph",
            Self::Advisories => "advisories",
            Self::Licenses => "licenses",
            Self::ReleaseLifecycle => "release-lifecycle",
            Self::RepositoryMetadata => "repository-metadata",
            Self::ContinuousIntegration => "continuous-integration",
            Self::Releases => "releases",
            Self::SecurityPractices => "security-practices",
        }
    }
}

/// Selected metadata/update provider route for a resolved component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataProviderRoute {
    DepsDev,
    NativeRegistry(registries::NativeRegistry),
    TerraformRegistry {
        namespace: String,
        provider_type: String,
    },
    OciRegistry {
        registry_host: String,
        repository: String,
    },
    Unsupported,
}

/// Resolves which metadata/update provider should serve `component` according to
/// component kind, ecosystem, package source, and active policy.
pub fn route_metadata_provider(
    component: &ResolvedComponent,
    policy: &crate::inspection::policy::PolicyEngine,
) -> MetadataProviderRoute {
    use crate::inspection::inventory::{ComponentKind, PackageSource};

    let registry_url = match &component.package.source {
        PackageSource::Registry(r) if r.is_default_public => Some(r.url.as_str()),
        _ => return MetadataProviderRoute::Unsupported,
    };

    match &component.package.kind {
        ComponentKind::InfrastructureProvider => {
            if !policy.provider_enabled("terraform-registry") {
                return MetadataProviderRoute::Unsupported;
            }
            // Terraform provider names in `.terraform.lock.hcl` look like
            // `registry.terraform.io/hashicorp/aws` or `hashicorp/aws`.
            let parts: Vec<&str> = component.package.name.split('/').collect();
            if parts.len() == 3 && parts[0].eq_ignore_ascii_case("registry.terraform.io") {
                return MetadataProviderRoute::TerraformRegistry {
                    namespace: parts[1].to_string(),
                    provider_type: parts[2].to_string(),
                };
            }
            if parts.len() == 2 {
                return MetadataProviderRoute::TerraformRegistry {
                    namespace: parts[0].to_string(),
                    provider_type: parts[1].to_string(),
                };
            }
            MetadataProviderRoute::Unsupported
        }
        ComponentKind::ContainerImage => {
            if !policy.provider_enabled("oci-registry") {
                return MetadataProviderRoute::Unsupported;
            }
            let Some(reg_url) = registry_url else {
                return MetadataProviderRoute::Unsupported;
            };
            let host = url::Url::parse(reg_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| "registry-1.docker.io".to_string());
            let repo = component
                .package
                .name
                .strip_prefix(&format!("{host}/"))
                .unwrap_or(&component.package.name)
                .to_string();
            MetadataProviderRoute::OciRegistry {
                registry_host: host,
                repository: repo,
            }
        }
        ComponentKind::Package => {
            // Prefer deps.dev when enabled and the ecosystem is supported by deps.dev
            // (except JSR packages in Deno which must route to jsr.io).
            let is_jsr = registry_url.is_some_and(|u| u.contains("jsr.io"));
            if !is_jsr
                && policy.provider_enabled("deps-dev")
                && component.package.ecosystem.deps_dev_system().is_some()
            {
                return MetadataProviderRoute::DepsDev;
            }
            if let Some(native) = registries::NativeRegistry::for_ecosystem(
                &component.package.ecosystem,
                registry_url,
            ) && policy.provider_enabled(native.config_key())
            {
                return MetadataProviderRoute::NativeRegistry(native);
            }
            MetadataProviderRoute::Unsupported
        }
        _ => MetadataProviderRoute::Unsupported,
    }
}

/// Privacy boundary check: returns `true` only if this component is safe to query
/// against a public metadata or vulnerability provider.
pub fn is_public_lookup_allowed(component: &ResolvedComponent) -> bool {
    component.package.source.is_public_registry()
        && component
            .package
            .version
            .as_deref()
            .is_some_and(|v| !v.is_empty())
}

/// Outcome of a single cached/remote lookup.
#[derive(Debug, Clone)]
pub struct LookupOutcome {
    pub payload: String,
    pub freshness: Freshness,
}

/// Shared execution context for remote providers enforcing network mode, caching, and backoff.
pub struct ProviderRuntime<'a> {
    pub transport: &'a dyn HttpTransport,
    pub cache: &'a dyn IntelligenceCache,
    pub mode: NetworkMode,
    pub stale_if_error: bool,
    pub request_timeout_secs: u64,
    pub planned: Vec<PlannedOperation>,
    pub requests_made: usize,
    pub cache_hits: usize,
}

impl<'a> ProviderRuntime<'a> {
    pub fn new(
        transport: &'a dyn HttpTransport,
        cache: &'a dyn IntelligenceCache,
        mode: NetworkMode,
        stale_if_error: bool,
        request_timeout_secs: u64,
    ) -> Self {
        Self {
            transport,
            cache,
            mode,
            stale_if_error,
            request_timeout_secs,
            planned: Vec::new(),
            requests_made: 0,
            cache_hits: 0,
        }
    }

    /// Executes a GET lookup with full cache/ETag/backoff/mode semantics.
    pub fn get_cached(
        &mut self,
        key: &CacheKey,
        url: &str,
        extra_headers: &BTreeMap<String, String>,
        ttl_secs: u64,
    ) -> Result<LookupOutcome, (ExecutionStatus, String)> {
        let now = Utc::now();

        if self.mode == NetworkMode::Local {
            return Err((
                ExecutionStatus::Disabled,
                "skipped in --local mode".to_string(),
            ));
        }

        let cached = if self.mode.allows_cache_read() {
            self.cache.get(key)
        } else {
            None
        };

        if let Some(ref entry) = cached
            && !entry.is_expired(now)
            && self.mode != NetworkMode::Refresh
        {
            self.cache_hits += 1;
            return Ok(LookupOutcome {
                payload: entry.payload.clone(),
                freshness: Freshness::Cached,
            });
        }

        if self.mode == NetworkMode::Offline {
            if let Some(entry) = cached
                && self.stale_if_error
            {
                self.cache_hits += 1;
                return Ok(LookupOutcome {
                    payload: entry.payload,
                    freshness: Freshness::Stale,
                });
            }
            return Err((
                ExecutionStatus::Unavailable,
                "not in cache and network access is disabled (--offline)".to_string(),
            ));
        }

        if self.mode.is_dry_run() {
            self.planned.push(PlannedOperation {
                provider: key.provider.clone(),
                action: "GET".to_string(),
                target: crate::inspection::transport::redact_url(url),
                reason: format!("{} lookup for {}", key.capability, key.normalized_key),
            });
            return Err((
                ExecutionStatus::Disabled,
                "dry-run: request planned only".to_string(),
            ));
        }

        // Check active provider backoff
        if let Some(retry_after) = self.cache.get_backoff(&key.provider, &key.capability)
            && retry_after > now
        {
            if let Some(entry) = cached
                && self.stale_if_error
            {
                self.cache_hits += 1;
                return Ok(LookupOutcome {
                    payload: entry.payload,
                    freshness: Freshness::Stale,
                });
            }
            return Err((
                ExecutionStatus::Unavailable,
                format!(
                    "provider {} is in rate-limit backoff until {}",
                    key.provider, retry_after
                ),
            ));
        }

        // Build HTTP GET request, attaching ETag for conditional revalidation if available
        let mut req = HttpRequest::get(url).with_timeout(self.request_timeout_secs);
        for (k, v) in extra_headers {
            req = req.with_header(k, v);
        }
        if let Some(ref entry) = cached
            && let Some(ref etag) = entry.etag
        {
            req = req.with_header("If-None-Match", etag);
        }

        self.requests_made += 1;
        match self.transport.send(&req) {
            Ok(resp) if resp.status == 304 => {
                if let Some(entry) = cached {
                    let etag = resp.etag.as_deref().or(entry.etag.as_deref());
                    self.cache.put(key, &entry.payload, etag, ttl_secs);
                    return Ok(LookupOutcome {
                        payload: entry.payload,
                        freshness: Freshness::Cached,
                    });
                }
                Err((
                    ExecutionStatus::Failed,
                    "received 304 Not Modified without cached payload".to_string(),
                ))
            }
            Ok(resp) => {
                self.cache
                    .put(key, &resp.body, resp.etag.as_deref(), ttl_secs);
                Ok(LookupOutcome {
                    payload: resp.body,
                    freshness: Freshness::Live,
                })
            }
            Err(err) => {
                if let TransportError::RateLimited {
                    retry_after_secs, ..
                } = &err
                {
                    let secs = retry_after_secs.unwrap_or(60) as i64;
                    self.cache.set_backoff(
                        &key.provider,
                        &key.capability,
                        now + Duration::seconds(secs),
                    );
                }

                if let Some(entry) = cached
                    && self.stale_if_error
                {
                    self.cache_hits += 1;
                    return Ok(LookupOutcome {
                        payload: entry.payload,
                        freshness: Freshness::Stale,
                    });
                }

                let status = match err {
                    TransportError::Unauthorized(_) => ExecutionStatus::Unauthorized,
                    TransportError::RateLimited { .. }
                    | TransportError::Timeout(_)
                    | TransportError::Unavailable(_) => ExecutionStatus::Unavailable,
                    TransportError::BlockedUrl(_) | TransportError::HttpStatus { .. } => {
                        ExecutionStatus::Failed
                    }
                };
                Err((status, err.to_string()))
            }
        }
    }
}

/// Percent-encodes a single URL path segment (e.g. `@types/node` -> `%40types%2Fnode`).
pub fn encode_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            other => {
                out.push_str(&format!("%{:02X}", other));
            }
        }
    }
    out
}
