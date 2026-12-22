//! Ecosystem-aware version semantics and dependency update candidate evaluation.
//!
//! Distinguishes declared requirement, resolved version, registry default,
//! latest matching (compatible) candidate, and latest stable release.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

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
}

/// Evaluates available versions for `resolved` under `ecosystem`'s version semantics.
///
/// Only recommends stable versions unless `resolved` is itself a prerelease.
pub fn analyze_updates(
    ecosystem: &EcosystemId,
    package: &str,
    declared: Option<&str>,
    resolved: &str,
    available_versions: &[String],
    registry_default: Option<&str>,
) -> UpdateCandidate {
    let resolved_is_pre = is_prerelease(ecosystem, resolved);

    let mut eligible_stable: Vec<&String> = available_versions
        .iter()
        .filter(|v| resolved_is_pre || !is_prerelease(ecosystem, v))
        .collect();
    eligible_stable.sort_by(|a, b| compare_versions(ecosystem, a, b));

    let latest_stable = eligible_stable.last().map(|v| (*v).clone());

    let latest_matching = declared
        .and_then(|req| {
            eligible_stable
                .iter()
                .rev()
                .find(|v| satisfies_requirement(ecosystem, v, req))
                .map(|v| (*v).clone())
        })
        .or_else(|| {
            // If no explicit declared requirement, check same-major compatible candidates
            eligible_stable
                .iter()
                .rev()
                .find(|v| same_compatible_major(ecosystem, resolved, v))
                .map(|v| (*v).clone())
        });

    let has_compatible_update = latest_matching
        .as_deref()
        .is_some_and(|cand| compare_versions(ecosystem, cand, resolved) == Ordering::Greater);

    let has_major_update = latest_stable.as_deref().is_some_and(|stable| {
        compare_versions(ecosystem, stable, resolved) == Ordering::Greater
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
    }
}

/// Returns `true` if `version` represents a prerelease in `ecosystem`.
pub fn is_prerelease(ecosystem: &EcosystemId, version: &str) -> bool {
    let v = version.trim().trim_start_matches('v');
    if ecosystem.purl_type() == "pypi" {
        let lower = v.to_ascii_lowercase();
        return lower.contains("a")
            || lower.contains("b")
            || lower.contains("rc")
            || lower.contains("dev")
            || lower.contains("alpha")
            || lower.contains("beta");
    }
    if let Ok(sv) = semver::Version::parse(v) {
        return !sv.pre.is_empty();
    }
    v.contains('-')
}

/// Compares two version strings according to `ecosystem` ordering rules.
pub fn compare_versions(ecosystem: &EcosystemId, a: &str, b: &str) -> Ordering {
    if ecosystem.purl_type() == "pypi" {
        return parse_pep440_key(a).cmp(&parse_pep440_key(b));
    }

    let sa = semver::Version::parse(a.trim().trim_start_matches('v'));
    let sb = semver::Version::parse(b.trim().trim_start_matches('v'));
    match (sa, sb) {
        (Ok(va), Ok(vb)) => va.cmp(&vb),
        _ => parse_numeric_segments(a).cmp(&parse_numeric_segments(b)),
    }
}

/// Evaluates whether `version` satisfies a declared requirement string in `ecosystem`.
pub fn satisfies_requirement(ecosystem: &EcosystemId, version: &str, requirement: &str) -> bool {
    let req = requirement.trim();
    if req.is_empty() || req == "*" || req.eq_ignore_ascii_case("latest") {
        return true;
    }

    if ecosystem.purl_type() == "pypi" {
        return satisfies_pep440(version, req);
    }

    // SemVer / Cargo / npm range evaluation
    let normalized_ver = version.trim().trim_start_matches('v');
    let Ok(sv) = semver::Version::parse(normalized_ver) else {
        return false;
    };

    // Handle `||` union ranges (common in npm)
    for branch in req.split("||") {
        let b = branch.trim();
        if b.is_empty() {
            continue;
        }
        // Normalize space-separated npm comparators (`>=1.0.0 <2.0.0`) to comma-separated
        let comma_req = if !b.contains(',') && b.contains(' ') {
            b.split_whitespace().collect::<Vec<_>>().join(", ")
        } else {
            b.to_string()
        };
        if let Ok(parsed) = semver::VersionReq::parse(&comma_req)
            && parsed.matches(&sv)
        {
            return true;
        }
    }

    false
}

fn same_compatible_major(ecosystem: &EcosystemId, current: &str, candidate: &str) -> bool {
    let ca = semver::Version::parse(current.trim().trim_start_matches('v'));
    let cb = semver::Version::parse(candidate.trim().trim_start_matches('v'));
    match (ca, cb) {
        (Ok(a), Ok(b)) => {
            if a.major == 0 {
                b.major == 0 && b.minor == a.minor
            } else {
                b.major == a.major
            }
        }
        _ => {
            let ka = parse_pep440_key(current);
            let kb = parse_pep440_key(candidate);
            ka.0 == kb.0 && ka.1.first() == kb.1.first() && ecosystem.purl_type() == "pypi"
        }
    }
}

/// Simplified PEP 440 sort key: `(epoch, release_segments, pre_rank, pre_num, post_num)`.
fn parse_pep440_key(raw: &str) -> (u64, Vec<u64>, u8, u64, u64) {
    let s = raw.trim().trim_start_matches('v');
    let (epoch, rest) = match s.split_once('!') {
        Some((e, r)) => (e.parse::<u64>().unwrap_or(0), r),
        None => (0, s),
    };

    // Split numeric release prefix from prerelease/post suffix
    let mut release = Vec::new();
    let mut pre_rank: u8 = 4; // 0=dev, 1=a, 2=b, 3=rc, 4=final, 5=post
    let mut pre_num: u64 = 0;
    let mut post_num: u64 = 0;

    let lower = rest.to_ascii_lowercase();
    let mut num_prefix = lower.as_str();
    for (marker, rank) in [
        (".dev", 0u8),
        ("dev", 0u8),
        ("alpha", 1u8),
        ("a", 1u8),
        ("beta", 2u8),
        ("b", 2u8),
        ("rc", 3u8),
        (".post", 5u8),
        ("post", 5u8),
    ] {
        if let Some(idx) = lower.find(marker) {
            num_prefix = &lower[..idx];
            let suffix = &lower[idx + marker.len()..];
            let n = suffix
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0);
            if rank == 5 {
                post_num = n;
            } else {
                pre_rank = rank;
                pre_num = n;
            }
            break;
        }
    }

    for part in num_prefix.split('.') {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u64>() {
            release.push(n);
        }
    }

    (epoch, release, pre_rank, pre_num, post_num)
}

fn satisfies_pep440(version: &str, requirement: &str) -> bool {
    let ver_key = parse_pep440_key(version);
    for clause in requirement.split(',') {
        let c = clause.trim();
        if c.is_empty() {
            continue;
        }
        let ok = if let Some(rhs) = c.strip_prefix(">=") {
            ver_key >= parse_pep440_key(rhs)
        } else if let Some(rhs) = c.strip_prefix("<=") {
            ver_key <= parse_pep440_key(rhs)
        } else if let Some(rhs) = c.strip_prefix("==") {
            let rhs_clean = rhs.trim();
            if let Some(prefix) = rhs_clean.strip_suffix(".*") {
                version.starts_with(prefix)
            } else {
                ver_key == parse_pep440_key(rhs_clean)
            }
        } else if let Some(rhs) = c.strip_prefix("!=") {
            ver_key != parse_pep440_key(rhs)
        } else if let Some(rhs) = c.strip_prefix("~=") {
            let rhs_key = parse_pep440_key(rhs);
            ver_key >= rhs_key
                && ver_key.0 == rhs_key.0
                && ver_key.1.first() == rhs_key.1.first()
        } else if let Some(rhs) = c.strip_prefix('>') {
            ver_key > parse_pep440_key(rhs)
        } else if let Some(rhs) = c.strip_prefix('<') {
            ver_key < parse_pep440_key(rhs)
        } else {
            true
        };
        if !ok {
            return false;
        }
    }
    true
}

fn parse_numeric_segments(s: &str) -> Vec<u64> {
    s.trim()
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u64>().ok())
        .collect()
}
