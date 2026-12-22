//! Configurable health policies, exceptions, SPDX license evaluation, and custom check rules.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::inspection::inventory::custom::CustomExtractorConfig;
use crate::inspection::model::{Finding, NetworkMode, Severity};

/// Policy action for an individual rule ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Off,
    Info,
    Warning,
    Error,
}

impl RuleAction {
    pub fn to_severity(self) -> Option<Severity> {
        match self {
            RuleAction::Off => None,
            RuleAction::Info => Some(Severity::Info),
            RuleAction::Warning => Some(Severity::Warning),
            RuleAction::Error => Some(Severity::Error),
        }
    }
}

/// Cache configuration under `[health.cache]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheConfig {
    #[serde(default = "default_cache_max_size")]
    pub max_size: String,
    #[serde(default = "default_true")]
    pub stale_if_error: bool,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            max_size: default_cache_max_size(),
            stale_if_error: true,
        }
    }
}

/// Network timeout and concurrency bounds under `[health.network_limits]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkLimitsConfig {
    #[serde(default = "default_connect_timeout")]
    pub connect_timeout: String,
    #[serde(default = "default_request_timeout")]
    pub request_timeout: String,
    #[serde(default = "default_total_timeout")]
    pub total_timeout: String,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
}

impl Default for NetworkLimitsConfig {
    fn default() -> Self {
        Self {
            connect_timeout: default_connect_timeout(),
            request_timeout: default_request_timeout(),
            total_timeout: default_total_timeout(),
            max_concurrency: default_max_concurrency(),
            max_retries: default_max_retries(),
        }
    }
}

impl NetworkLimitsConfig {
    pub fn connect_timeout_secs(&self) -> u64 {
        parse_duration_secs(&self.connect_timeout).unwrap_or(3)
    }

    pub fn request_timeout_secs(&self) -> u64 {
        parse_duration_secs(&self.request_timeout).unwrap_or(10)
    }

    pub fn total_timeout_secs(&self) -> u64 {
        parse_duration_secs(&self.total_timeout).unwrap_or(30)
    }
}

/// Per-provider toggle, TTL, authentication mode, and explicitly trusted hosts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_provider_ttl")]
    pub ttl: String,
    #[serde(default)]
    pub authentication: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub trusted_hosts: Vec<String>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ttl: default_provider_ttl(),
            authentication: None,
            base_url: None,
            trusted_hosts: Vec::new(),
        }
    }
}

impl ProviderConfig {
    pub fn ttl_secs(&self) -> u64 {
        parse_duration_secs(&self.ttl).unwrap_or(24 * 3600)
    }
}

/// Scoped, justified, time-bounded exception for a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingException {
    pub rule: String,
    #[serde(default)]
    pub advisory: Option<String>,
    #[serde(default)]
    pub package: Option<String>,
    pub reason: String,
    #[serde(default)]
    pub expires: Option<String>,
}

impl FindingException {
    /// Returns `true` if this exception is expired as of `today`.
    pub fn is_expired(&self, today: NaiveDate) -> bool {
        let Some(ref raw) = self.expires else {
            return false;
        };
        match NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d") {
            Ok(exp) => today > exp,
            // Invalid expiry date does not silently grant permanent exemption
            Err(_) => true,
        }
    }

    /// Returns `true` when this exception matches the given finding.
    pub fn matches(&self, finding: &Finding) -> bool {
        if self.rule != finding.rule_id && self.rule != "*" {
            return false;
        }
        if let Some(ref adv) = self.advisory {
            let found_adv = finding
                .details
                .get("advisory_id")
                .and_then(|v| v.as_str())
                .is_some_and(|id| id == adv)
                || finding
                    .details
                    .get("aliases")
                    .and_then(|v| v.as_array())
                    .is_some_and(|arr| arr.iter().any(|a| a.as_str() == Some(adv.as_str())));
            if !found_adv {
                return false;
            }
        }
        if let Some(ref pkg) = self.package {
            let matches_pkg = match &finding.subject {
                crate::inspection::model::DiagnosticSubject::Package { name, purl, .. } => {
                    purl.as_deref()
                        .is_some_and(|p| p == pkg || p.starts_with(&format!("{pkg}@")))
                        || name == pkg
                }
                _ => false,
            };
            if !matches_pkg {
                return false;
            }
        }
        true
    }
}

/// SPDX-aware license policy configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicensePolicy {
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub unknown: Option<RuleAction>,
}

/// Result of evaluating an SPDX license expression against a [`LicensePolicy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseEvaluation {
    Allowed,
    Denied { matched: Vec<String> },
    NotAllowed { unmatched: Vec<String> },
    Unknown { reason: String },
}

impl LicensePolicy {
    pub fn is_configured(&self) -> bool {
        !self.allow.is_empty() || !self.deny.is_empty() || self.unknown.is_some()
    }

    /// Evaluates an SPDX license expression (`AND`, `OR`, `WITH`) against `allow` and `deny`.
    ///
    /// - For `A OR B`: allowed if EITHER branch is allowed; denied only if ALL branches are denied.
    /// - For `A AND B`: allowed only if BOTH branches are allowed; denied if EITHER branch is denied.
    pub fn evaluate(&self, expr_str: &str) -> LicenseEvaluation {
        let trimmed = expr_str.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("NONE")
            || trimmed.eq_ignore_ascii_case("NOASSERTION")
        {
            return LicenseEvaluation::Unknown {
                reason: "license is unspecified or NOASSERTION".to_string(),
            };
        }

        let expr = match spdx::Expression::parse(trimmed) {
            Ok(e) => e,
            Err(err) => {
                return LicenseEvaluation::Unknown {
                    reason: format!("invalid SPDX expression '{}': {}", trimmed, err),
                };
            }
        };

        let matches_list = |req: &spdx::LicenseReq, list: &[String]| -> bool {
            let req_str = req.to_string();
            let lic_str = req.license.to_string();
            let req_id = req.license.id();
            list.iter().any(|item| {
                if let Ok(item_expr) = spdx::Expression::parse(item)
                    && let Some(first) = item_expr.requirements().next()
                    && first.req.license.id().is_some()
                    && first.req.license.id() == req_id
                {
                    return true;
                }
                if let Ok(licensee) = spdx::Licensee::parse(item)
                    && licensee.satisfies(req)
                {
                    return true;
                }
                item.eq_ignore_ascii_case(&req_str) || item.eq_ignore_ascii_case(&lic_str)
            })
        };

        // Check if any satisfying choice avoids all denied licenses.
        if !self.deny.is_empty() {
            let can_avoid_deny = expr.evaluate(|req| !matches_list(req, &self.deny));
            if !can_avoid_deny {
                let matched: Vec<String> = expr
                    .requirements()
                    .filter(|r| matches_list(&r.req, &self.deny))
                    .map(|r| r.req.to_string())
                    .collect();
                return LicenseEvaluation::Denied { matched };
            }
        }

        // Check allowlist if configured.
        if !self.allow.is_empty() {
            let allowed = expr
                .evaluate(|req| matches_list(req, &self.allow) && !matches_list(req, &self.deny));
            if !allowed {
                let unmatched: Vec<String> = expr
                    .requirements()
                    .filter(|r| !matches_list(&r.req, &self.allow))
                    .map(|r| r.req.to_string())
                    .collect();
                return LicenseEvaluation::NotAllowed { unmatched };
            }
        }

        LicenseEvaluation::Allowed
    }
}

/// Output protocol for custom user-configured checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CustomCheckAdapter {
    #[default]
    ExitStatus,
    PadoJson,
}

/// Applicability predicate for a custom check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCheckWhen {
    #[serde(default)]
    pub ecosystem: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
}

/// User-configured external health check (`[[health.checks]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCheckConfig {
    pub id: String,
    #[serde(default)]
    pub when: Option<CustomCheckWhen>,
    pub command: Vec<String>,
    #[serde(default = "default_check_timeout")]
    pub timeout: String,
    #[serde(default)]
    pub adapter: CustomCheckAdapter,
    #[serde(default = "default_warning_severity")]
    pub severity: Severity,
}

impl CustomCheckConfig {
    pub fn timeout_secs(&self) -> u64 {
        parse_duration_secs(&self.timeout).unwrap_or(30)
    }
}

/// Global `[health]` configuration stored in Pado's global `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthConfig {
    #[serde(default)]
    pub network: NetworkMode,
    #[serde(default)]
    pub allow_external_tools: bool,
    #[serde(default)]
    pub allow_toolchain_probes: bool,
    #[serde(default)]
    pub allow_repo_checks: bool,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub network_limits: NetworkLimitsConfig,
    #[serde(default = "default_providers")]
    pub providers: BTreeMap<String, ProviderConfig>,
    #[serde(default = "default_rules")]
    pub rules: BTreeMap<String, RuleAction>,
    #[serde(default)]
    pub licenses: LicensePolicy,
    #[serde(default)]
    pub exceptions: Vec<FindingException>,
    #[serde(default)]
    pub checks: Vec<CustomCheckConfig>,
    #[serde(default)]
    pub extractors: Vec<CustomExtractorConfig>,
}

impl Default for HealthConfig {
    fn default() -> Self {
        Self {
            network: NetworkMode::Offline,
            allow_external_tools: false,
            allow_toolchain_probes: false,
            allow_repo_checks: false,
            cache: CacheConfig::default(),
            network_limits: NetworkLimitsConfig::default(),
            providers: default_providers(),
            rules: default_rules(),
            licenses: LicensePolicy::default(),
            exceptions: Vec::new(),
            checks: Vec::new(),
            extractors: Vec::new(),
        }
    }
}

/// Per-project `[health]` configuration stored in `.pado.toml`.
///
/// Note: Repository-controlled configuration cannot silently expand network
/// permissions or authorize subprocess execution.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectHealthConfig {
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub rules: BTreeMap<String, RuleAction>,
    #[serde(default)]
    pub exceptions: Vec<FindingException>,
    #[serde(default)]
    pub licenses: Option<LicensePolicy>,
    #[serde(default)]
    pub checks: Vec<CustomCheckConfig>,
    #[serde(default)]
    pub extractors: Vec<CustomExtractorConfig>,
}

/// Effective policy engine combining global defaults with per-project overrides.
#[derive(Debug, Clone)]
pub struct PolicyEngine {
    pub global: HealthConfig,
    pub project: Option<ProjectHealthConfig>,
    pub today: NaiveDate,
}

impl PolicyEngine {
    pub fn new(global: HealthConfig, project: Option<ProjectHealthConfig>) -> Self {
        Self {
            global,
            project,
            today: chrono::Utc::now().date_naive(),
        }
    }

    pub fn with_date(mut self, today: NaiveDate) -> Self {
        self.today = today;
        self
    }

    /// Resolves the effective [`RuleAction`] for a rule ID.
    pub fn rule_action(&self, rule_id: &str, default_action: RuleAction) -> RuleAction {
        if let Some(ref proj) = self.project {
            if let Some(&action) = proj.rules.get(rule_id) {
                return action;
            }
            if proj.profile.as_deref() == Some("production") {
                match rule_id {
                    "security.vulnerability" => return RuleAction::Error,
                    "reproducibility.lockfile_missing" => return RuleAction::Warning,
                    _ => {}
                }
            }
        }
        if let Some(&action) = self.global.rules.get(rule_id) {
            return action;
        }
        default_action
    }

    /// Returns the effective [`LicensePolicy`], preferring project policy when configured.
    pub fn license_policy(&self) -> &LicensePolicy {
        if let Some(ref proj) = self.project
            && let Some(ref lic) = proj.licenses
            && lic.is_configured()
        {
            return lic;
        }
        &self.global.licenses
    }

    /// Evaluates a candidate finding against rule severity overrides and active exceptions.
    /// Returns `None` if the rule is turned `Off`.
    pub fn evaluate_finding(
        &self,
        mut finding: Finding,
        default_action: RuleAction,
    ) -> Option<Finding> {
        let action = self.rule_action(&finding.rule_id, default_action);
        let severity = action.to_severity()?;
        finding.severity = severity;

        // Apply active (non-expired) exceptions from project and global config.
        let all_exceptions = self
            .project
            .iter()
            .flat_map(|p| p.exceptions.iter())
            .chain(self.global.exceptions.iter());

        for exc in all_exceptions {
            if exc.matches(&finding) && !exc.is_expired(self.today) {
                finding.suppressed = true;
                finding.suppression_reason = Some(exc.reason.clone());
                finding.exception_expires = exc.expires.clone();
                break;
            }
        }

        Some(finding)
    }

    /// Returns whether a named provider is enabled in global config.
    pub fn provider_enabled(&self, name: &str) -> bool {
        self.global
            .providers
            .get(name)
            .map(|p| p.enabled)
            .unwrap_or(false)
    }

    /// Returns the configured TTL in seconds for a named provider.
    pub fn provider_ttl_secs(&self, name: &str) -> u64 {
        self.global
            .providers
            .get(name)
            .map(|p| p.ttl_secs())
            .unwrap_or(24 * 3600)
    }
}

/// Parses human-readable duration strings like `"3s"`, `"5m"`, `"6h"`, `"7d"`.
pub fn parse_duration_secs(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<u64>() {
        return Some(n);
    }
    let (num, unit) = s.split_at(s.len().saturating_sub(1));
    let value: u64 = num.trim().parse().ok()?;
    match unit {
        "s" => Some(value),
        "m" => Some(value * 60),
        "h" => Some(value * 3600),
        "d" => Some(value * 86400),
        _ => None,
    }
}

fn default_true() -> bool {
    true
}
fn default_cache_max_size() -> String {
    "256MiB".to_string()
}
fn default_connect_timeout() -> String {
    "3s".to_string()
}
fn default_request_timeout() -> String {
    "10s".to_string()
}
fn default_total_timeout() -> String {
    "30s".to_string()
}
fn default_max_concurrency() -> usize {
    6
}
fn default_max_retries() -> u32 {
    2
}
fn default_provider_ttl() -> String {
    "24h".to_string()
}
fn default_check_timeout() -> String {
    "30s".to_string()
}
fn default_warning_severity() -> Severity {
    Severity::Warning
}

fn default_providers() -> BTreeMap<String, ProviderConfig> {
    let mut map = BTreeMap::new();
    map.insert(
        "deps-dev".to_string(),
        ProviderConfig {
            enabled: true,
            ttl: "24h".to_string(),
            authentication: None,
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "osv".to_string(),
        ProviderConfig {
            enabled: true,
            ttl: "6h".to_string(),
            authentication: None,
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "endoflife".to_string(),
        ProviderConfig {
            enabled: true,
            ttl: "7d".to_string(),
            authentication: None,
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "github".to_string(),
        ProviderConfig {
            enabled: true,
            ttl: "5m".to_string(),
            authentication: Some("environment".to_string()),
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "gitlab".to_string(),
        ProviderConfig {
            enabled: true,
            ttl: "5m".to_string(),
            authentication: Some("environment".to_string()),
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "forgejo".to_string(),
        ProviderConfig {
            enabled: true,
            ttl: "5m".to_string(),
            authentication: Some("environment".to_string()),
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "ecosystems".to_string(),
        ProviderConfig {
            enabled: false,
            ttl: "24h".to_string(),
            authentication: None,
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    map.insert(
        "scorecard".to_string(),
        ProviderConfig {
            enabled: false,
            ttl: "7d".to_string(),
            authentication: None,
            base_url: None,
            trusted_hosts: Vec::new(),
        },
    );
    // Native public registries (used automatically when deps.dev doesn't support an ecosystem
    // or is disabled).
    for (name, ttl) in [
        ("crates-io", "6h"),
        ("npm", "6h"),
        ("pypi", "6h"),
        ("packagist", "6h"),
        ("pub-dev", "6h"),
        ("hex-pm", "6h"),
        ("jsr", "6h"),
        ("terraform-registry", "24h"),
        ("oci-registry", "6h"),
        ("cisa-kev", "24h"),
        ("first-epss", "24h"),
    ] {
        map.insert(
            name.to_string(),
            ProviderConfig {
                enabled: true,
                ttl: ttl.to_string(),
                authentication: None,
                base_url: None,
                trusted_hosts: Vec::new(),
            },
        );
    }
    map
}

fn default_rules() -> BTreeMap<String, RuleAction> {
    let mut map = BTreeMap::new();
    map.insert("dependency.outdated".to_string(), RuleAction::Info);
    map.insert("dependency.yanked".to_string(), RuleAction::Warning);
    map.insert("dependency.deprecated".to_string(), RuleAction::Warning);
    map.insert("dependency.unknown_source".to_string(), RuleAction::Warning);
    map.insert("toolchain.incompatible".to_string(), RuleAction::Warning);
    map.insert("toolchain.unsupported".to_string(), RuleAction::Warning);
    map.insert("toolchain.missing".to_string(), RuleAction::Warning);
    map.insert("security.vulnerability".to_string(), RuleAction::Warning);
    map.insert("license.denied".to_string(), RuleAction::Error);
    map.insert("license.unapproved".to_string(), RuleAction::Warning);
    map.insert("license.unknown".to_string(), RuleAction::Info);
    map.insert("manifest.invalid".to_string(), RuleAction::Error);
    map.insert("config.invalid".to_string(), RuleAction::Error);
    map.insert("integrity.lockfile_mismatch".to_string(), RuleAction::Error);
    map.insert("ci.failed".to_string(), RuleAction::Warning);
    map.insert("repository.dirty".to_string(), RuleAction::Info);
    map.insert("repository.archived".to_string(), RuleAction::Warning);
    map.insert("documentation.readme_missing".to_string(), RuleAction::Off);
    map.insert("license.missing".to_string(), RuleAction::Off);
    map
}
