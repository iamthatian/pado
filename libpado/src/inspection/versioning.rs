//! Ecosystem-aware version semantics and dependency update candidate evaluation.
//!
//! Distinguishes declared requirement, resolved version, registry default,
//! latest matching (compatible) candidate, and latest stable release.
//! Uses ecosystem-specific parsers (`pep440_rs` for PyPI, `node-semver` for npm,
//! `semver` for Cargo/SemVer ecosystems) and refuses to guess compatibility for
//! ecosystems with distinct version semantics.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::str::FromStr;

use crate::inspection::context::EcosystemId;

/// Structured update analysis for a single dependency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCandidate {
    pub package: String,
    pub ecosystem: EcosystemId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared: Option<String>,
    pub resolved: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry_default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_matching: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_stable: Option<String>,
    pub has_compatible_update: bool,
    pub has_major_update: bool,
    #[serde(default = "default_true")]
    pub comparison_supported: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionScheme {
    /// Strict Cargo/SemVer 2.0.0 with Cargo caret/tilde requirement semantics.
    CargoSemver,
    /// npm/Yarn/pnpm/Bun/Deno SemVer using `node-semver`.
    NpmSemver,
    /// Python PEP 440 using `pep440_rs`.
    Pep440,
    /// Go module SemVer (`vMAJOR.MINOR.PATCH`).
    GoSemver,
    /// Ecosystems whose ordering/range semantics are not modeled natively yet
    /// (e.g. Maven, NuGet, RubyGems, Composer).
    Unsupported,
}

fn scheme_for(ecosystem: &EcosystemId) -> VersionScheme {
    match ecosystem.purl_type() {
        "pypi" => VersionScheme::Pep440,
        "npm" | "deno" => VersionScheme::NpmSemver,
        "golang" => VersionScheme::GoSemver,
        "cargo" | "hex" | "pub" | "swift" | "terraform" | "helm" => VersionScheme::CargoSemver,
        _ => VersionScheme::Unsupported,
    }
}

/// Returns `true` if Pado implements native version comparison and requirement matching
/// for `ecosystem`.
pub fn supports_version_comparison(ecosystem: &EcosystemId) -> bool {
    scheme_for(ecosystem) != VersionScheme::Unsupported
}

/// Evaluates available versions for `resolved` under `ecosystem`'s version semantics.
///
/// Only recommends stable versions unless `resolved` is itself a prerelease.
/// If `ecosystem` does not have a native version comparator, sets `comparison_supported = false`
/// and does not fabricate compatible/major update claims.
pub fn analyze_updates(
    ecosystem: &EcosystemId,
    package: &str,
    declared: Option<&str>,
    resolved: &str,
    available_versions: &[String],
    registry_default: Option<&str>,
) -> UpdateCandidate {
    if !supports_version_comparison(ecosystem) {
        return UpdateCandidate {
            package: package.to_string(),
            ecosystem: ecosystem.clone(),
            declared: declared.map(str::to_string),
            resolved: resolved.to_string(),
            registry_default: registry_default.map(str::to_string),
            latest_matching: None,
            latest_stable: registry_default.map(str::to_string),
            has_compatible_update: false,
            has_major_update: false,
            comparison_supported: false,
        };
    }

    let resolved_is_pre = is_prerelease(ecosystem, resolved);

    let mut eligible_stable: Vec<&String> = available_versions
        .iter()
        .filter(|v| compare_versions_checked(ecosystem, v, v).is_some())
        .filter(|v| resolved_is_pre || !is_prerelease(ecosystem, v))
        .collect();
    eligible_stable.sort_by(|a, b| compare_versions(ecosystem, a, b));

    let latest_stable = eligible_stable.last().map(|v| (*v).clone());

    let latest_matching = declared
        .and_then(|req| {
            eligible_stable
                .iter()
                .rev()
                .find(|v| satisfies_requirement_checked(ecosystem, v, req) == Some(true))
                .map(|v| (*v).clone())
        })
        .or_else(|| {
            // Only fall back to same-compatible-major when no explicit requirement was declared.
            if declared.is_none() {
                eligible_stable
                    .iter()
                    .rev()
                    .find(|v| same_compatible_major(ecosystem, resolved, v))
                    .map(|v| (*v).clone())
            } else {
                None
            }
        });

    let has_compatible_update = latest_matching.as_deref().is_some_and(|cand| {
        compare_versions_checked(ecosystem, cand, resolved) == Some(Ordering::Greater)
    });

    let has_major_update = latest_stable.as_deref().is_some_and(|stable| {
        compare_versions_checked(ecosystem, stable, resolved) == Some(Ordering::Greater)
            && latest_matching.as_deref() != Some(stable)
    });

    UpdateCandidate {
        package: package.to_string(),
        ecosystem: ecosystem.clone(),
        declared: declared.map(str::to_string),
        resolved: resolved.to_string(),
        registry_default: registry_default.map(str::to_string),
        latest_matching,
        latest_stable,
        has_compatible_update,
        has_major_update,
        comparison_supported: true,
    }
}

/// Returns `true` if `version` represents a prerelease in `ecosystem`.
pub fn is_prerelease(ecosystem: &EcosystemId, version: &str) -> bool {
    let v = version.trim();
    match scheme_for(ecosystem) {
        VersionScheme::Pep440 => pep440_rs::Version::from_str(v)
            .map(|pv| pv.is_pre() || pv.is_dev())
            .unwrap_or(false),
        VersionScheme::NpmSemver => node_semver::Version::parse(v.trim_start_matches('v'))
            .map(|nv| !nv.pre_release.is_empty())
            .unwrap_or(false),
        VersionScheme::CargoSemver | VersionScheme::GoSemver => {
            let clean = v.trim_start_matches('v').trim_end_matches("+incompatible");
            semver::Version::parse(clean)
                .map(|sv| !sv.pre.is_empty())
                .unwrap_or(false)
        }
        VersionScheme::Unsupported => v.contains('-'),
    }
}

/// Ecosystem-specific checked version comparison. Returns `None` if `ecosystem` is unsupported
/// or either version string fails to parse under that ecosystem's grammar.
pub fn compare_versions_checked(
    ecosystem: &EcosystemId,
    a: &str,
    b: &str,
) -> Option<Ordering> {
    let a = a.trim();
    let b = b.trim();
    match scheme_for(ecosystem) {
        VersionScheme::Pep440 => {
            let va = pep440_rs::Version::from_str(a).ok()?;
            let vb = pep440_rs::Version::from_str(b).ok()?;
            Some(va.cmp(&vb))
        }
        VersionScheme::NpmSemver => {
            let va = node_semver::Version::parse(a.trim_start_matches('v')).ok()?;
            let vb = node_semver::Version::parse(b.trim_start_matches('v')).ok()?;
            Some(va.cmp(&vb))
        }
        VersionScheme::CargoSemver | VersionScheme::GoSemver => {
            let va = semver::Version::parse(
                a.trim_start_matches('v').trim_end_matches("+incompatible"),
            )
            .ok()?;
            let vb = semver::Version::parse(
                b.trim_start_matches('v').trim_end_matches("+incompatible"),
            )
            .ok()?;
            Some(va.cmp(&vb))
        }
        VersionScheme::Unsupported => None,
    }
}

/// Compares two version strings according to `ecosystem` ordering rules.
pub fn compare_versions(ecosystem: &EcosystemId, a: &str, b: &str) -> Ordering {
    compare_versions_checked(ecosystem, a, b).unwrap_or_else(|| a.cmp(b))
}

/// Checked requirement evaluation returning `None` when `ecosystem` is unsupported
/// or the version/requirement cannot be parsed.
pub fn satisfies_requirement_checked(
    ecosystem: &EcosystemId,
    version: &str,
    requirement: &str,
) -> Option<bool> {
    let req = requirement.trim();
    if req.is_empty() || req == "*" || req.eq_ignore_ascii_case("latest") {
        return Some(true);
    }

    match scheme_for(ecosystem) {
        VersionScheme::Pep440 => {
            let v = pep440_rs::Version::from_str(version.trim()).ok()?;
            let specs = pep440_rs::VersionSpecifiers::from_str(req).ok()?;
            Some(specs.contains(&v))
        }
        VersionScheme::NpmSemver => {
            let v = node_semver::Version::parse(version.trim().trim_start_matches('v')).ok()?;
            let range = node_semver::Range::parse(req).ok()?;
            Some(range.satisfies(&v))
        }
        VersionScheme::CargoSemver => {
            let sv = semver::Version::parse(version.trim().trim_start_matches('v')).ok()?;
            let parsed = semver::VersionReq::parse(req).ok()?;
            Some(parsed.matches(&sv))
        }
        VersionScheme::GoSemver => {
            let sv = semver::Version::parse(
                version
                    .trim()
                    .trim_start_matches('v')
                    .trim_end_matches("+incompatible"),
            )
            .ok()?;
            // In Go, `go.mod` pins a minimum version (MVS) within the same major version.
            let clean_req = req.trim_start_matches(">=").trim();
            let req_ver = semver::Version::parse(
                clean_req
                    .trim_start_matches('v')
                    .trim_end_matches("+incompatible"),
            )
            .ok()?;
            if req.starts_with(">=") {
                Some(sv >= req_ver)
            } else if req_ver.major == 0 {
                Some(sv.major == 0 && sv.minor == req_ver.minor && sv >= req_ver)
            } else {
                Some(sv.major == req_ver.major && sv >= req_ver)
            }
        }
        VersionScheme::Unsupported => None,
    }
}

/// Evaluates whether `version` satisfies a declared requirement string in `ecosystem`.
/// Returns `false` if `ecosystem` does not have a supported requirement evaluator.
pub fn satisfies_requirement(ecosystem: &EcosystemId, version: &str, requirement: &str) -> bool {
    satisfies_requirement_checked(ecosystem, version, requirement).unwrap_or(false)
}

fn same_compatible_major(ecosystem: &EcosystemId, current: &str, candidate: &str) -> bool {
    match scheme_for(ecosystem) {
        VersionScheme::Pep440 => {
            let (Ok(a), Ok(b)) = (
                pep440_rs::Version::from_str(current.trim()),
                pep440_rs::Version::from_str(candidate.trim()),
            ) else {
                return false;
            };
            let ra = a.release();
            let rb = b.release();
            let a_maj = ra.first().copied().unwrap_or(0);
            let b_maj = rb.first().copied().unwrap_or(0);
            if a_maj == 0 {
                b_maj == 0 && ra.get(1) == rb.get(1)
            } else {
                a.epoch() == b.epoch() && a_maj == b_maj
            }
        }
        VersionScheme::NpmSemver => {
            let (Ok(a), Ok(b)) = (
                node_semver::Version::parse(current.trim().trim_start_matches('v')),
                node_semver::Version::parse(candidate.trim().trim_start_matches('v')),
            ) else {
                return false;
            };
            if a.major == 0 {
                b.major == 0 && b.minor == a.minor
            } else {
                b.major == a.major
            }
        }
        VersionScheme::CargoSemver | VersionScheme::GoSemver => {
            let (Ok(a), Ok(b)) = (
                semver::Version::parse(
                    current
                        .trim()
                        .trim_start_matches('v')
                        .trim_end_matches("+incompatible"),
                ),
                semver::Version::parse(
                    candidate
                        .trim()
                        .trim_start_matches('v')
                        .trim_end_matches("+incompatible"),
                ),
            ) else {
                return false;
            };
            if a.major == 0 {
                b.major == 0 && b.minor == a.minor
            } else {
                b.major == a.major
            }
        }
        VersionScheme::Unsupported => false,
    }
}
