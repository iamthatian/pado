//! Native Bazel / Bzlmod dependency extractor (`MODULE.bazel`, `MODULE.bazel.lock`).
//!
//! Extracts declared `bazel_dep` entries, overrides, and resolved versions/registry
//! metadata from Bzlmod lockfiles.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity,
    ResolvedComponent, SupportLevel,
};

pub struct BazelExtractor;

impl InventoryExtractor for BazelExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "bazel-native",
            name: "Bazel / Bzlmod (MODULE.bazel, MODULE.bazel.lock)",
            ecosystems: &["bazel"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("MODULE.bazel.lock") {
            SupportLevel::Full
        } else if project.entries.contains("MODULE.bazel") {
            SupportLevel::Partial
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: true,
            resolved_inventory: true,
            dependency_graph: true,
            version_comparison: false,
            update_candidates: false,
            advisories: false,
            licensing: false,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::BAZEL);
        let owner = ComponentId::new(format!("bazel:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let mut direct_names: BTreeSet<String> = BTreeSet::new();
        let mut overridden: std::collections::BTreeMap<String, PackageSource> =
            std::collections::BTreeMap::new();

        // 1. MODULE.bazel
        let manifest_path = project.root.join("MODULE.bazel");
        if manifest_path.is_file() {
            let raw = fs::read_to_string(&manifest_path)
                .map_err(|e| format!("failed to read MODULE.bazel: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Manifest {
                    path: manifest_path,
                },
                None,
            );

            for call in extract_starlark_calls(&raw, "git_override") {
                if let Some(name) = extract_kwarg_str(&call, "module_name")
                    && let Some(remote) = extract_kwarg_str(&call, "remote")
                {
                    overridden.insert(
                        name,
                        PackageSource::Git(GitSource {
                            url: remote,
                            reference: extract_kwarg_str(&call, "branch")
                                .or_else(|| extract_kwarg_str(&call, "tag")),
                            revision: extract_kwarg_str(&call, "commit"),
                        }),
                    );
                }
            }
            for call in extract_starlark_calls(&raw, "local_path_override") {
                if let Some(name) = extract_kwarg_str(&call, "module_name")
                    && let Some(path) = extract_kwarg_str(&call, "path")
                {
                    overridden.insert(
                        name,
                        PackageSource::LocalPath {
                            path: PathBuf::from(path),
                        },
                    );
                }
            }

            for call in extract_starlark_calls(&raw, "bazel_dep") {
                let Some(name) = extract_kwarg_str(&call, "name") else {
                    continue;
                };
                let version = extract_kwarg_str(&call, "version");
                let dev_dep = extract_kwarg_bool(&call, "dev_dependency").unwrap_or(false);
                let scope = if dev_dep {
                    DependencyScope::Dev
                } else {
                    DependencyScope::Runtime
                };
                let source = overridden.get(&name).cloned().unwrap_or_else(|| {
                    PackageSource::Registry(RegistryIdentity::public("https://bcr.bazel.build"))
                });
                direct_names.insert(name.clone());
                inventory.declarations.push(DependencyDeclaration {
                    owner: owner.clone(),
                    package: PackageIdentity::new(eco.clone(), &name, None, source),
                    requirement: version,
                    scope,
                    platform: None,
                    features: Vec::new(),
                    alias_of: extract_kwarg_str(&call, "repo_name"),
                    evidence: ev.clone(),
                });
            }
        }

        // 2. MODULE.bazel.lock (JSON)
        let lock_path = project.root.join("MODULE.bazel.lock");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read MODULE.bazel.lock: {e}"))?;
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(doc) => {
                    let ev = evidence.add(
                        EvidenceKind::Lockfile {
                            path: lock_path,
                            format_version: doc
                                .get("lockFileVersion")
                                .and_then(|v| v.as_u64())
                                .map(|v| v.to_string()),
                        },
                        None,
                    );
                    let mut count = 0usize;

                    // Lockfile v1-v6: `moduleDepGraph`
                    if let Some(graph) = doc.get("moduleDepGraph").and_then(|v| v.as_object()) {
                        for (key, node) in graph {
                            if key == "<root>" {
                                continue;
                            }
                            let (name, version) = match key.split_once('@') {
                                Some((n, v)) => (n, v),
                                None => continue,
                            };
                            let is_direct = direct_names.contains(name);
                            let comp_id = ComponentId::new(format!("bazel:{name}@{version}"));
                            let source = overridden.get(name).cloned().unwrap_or_else(|| {
                                PackageSource::Registry(RegistryIdentity::public(
                                    "https://bcr.bazel.build",
                                ))
                            });
                            inventory.components.push(ResolvedComponent {
                                id: comp_id.clone(),
                                package: PackageIdentity::new(
                                    eco.clone(),
                                    name,
                                    Some(version.to_string()),
                                    source,
                                ),
                                checksum: None,
                                licenses: Vec::new(),
                                direct: is_direct,
                                workspace_member: None,
                                install_path: None,
                                evidence: vec![ev.clone()],
                            });
                            count += 1;
                            if let Some(deps) = node.get("deps").and_then(|v| v.as_object()) {
                                for target in deps.values().filter_map(|v| v.as_str()) {
                                    if let Some((tn, tv)) = target.split_once('@') {
                                        inventory.edges.push(DependencyEdge {
                                            from: comp_id.clone(),
                                            to: ComponentId::new(format!("bazel:{tn}@{tv}")),
                                            scope: DependencyScope::Runtime,
                                        });
                                    }
                                }
                            }
                        }
                    }

                    // Lockfile v7+: `registryFileHashes` lists `<registry>/modules/<name>/<version>/...`
                    if count == 0
                        && let Some(hashes) =
                            doc.get("registryFileHashes").and_then(|v| v.as_object())
                    {
                        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
                        for (url, hash_val) in hashes {
                            if let Some((reg_base, name, version)) = parse_bcr_module_url(url)
                                && seen.insert((name.clone(), version.clone()))
                            {
                                let is_public = reg_base.contains("bcr.bazel.build");
                                let source = overridden.get(&name).cloned().unwrap_or_else(|| {
                                    if is_public {
                                        PackageSource::Registry(RegistryIdentity::public(reg_base))
                                    } else {
                                        PackageSource::Registry(RegistryIdentity::alternative(
                                            reg_base,
                                        ))
                                    }
                                });
                                let checksum = hash_val.as_str().map(|s| format!("sha256:{s}"));
                                let direct = direct_names.contains(&name);
                                let comp_id = ComponentId::new(format!("bazel:{name}@{version}"));
                                inventory.components.push(ResolvedComponent {
                                    id: comp_id.clone(),
                                    package: PackageIdentity::new(
                                        eco.clone(),
                                        &name,
                                        Some(version),
                                        source,
                                    ),
                                    checksum,
                                    licenses: Vec::new(),
                                    direct,
                                    workspace_member: None,
                                    install_path: None,
                                    evidence: vec![ev.clone()],
                                });
                                if direct {
                                    inventory.edges.push(DependencyEdge {
                                        from: owner.clone(),
                                        to: comp_id,
                                        scope: DependencyScope::Runtime,
                                    });
                                }
                                count += 1;
                            }
                        }
                    }

                    if count > 0 {
                        inventory.completeness = InventoryCompleteness::Resolved;
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(lock_path),
                        message: format!("invalid MODULE.bazel.lock: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        Ok(inventory)
    }
}

fn extract_starlark_calls(src: &str, fn_name: &str) -> Vec<String> {
    let mut calls = Vec::new();
    let mut search_from = 0;
    while let Some(rel) = src[search_from..].find(fn_name) {
        let idx = search_from + rel;
        // Ensure word boundary before fn_name
        let valid_prev = idx == 0
            || !src.as_bytes()[idx - 1].is_ascii_alphanumeric() && src.as_bytes()[idx - 1] != b'_';
        // Skip comments on the same line
        let line_start = src[..idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let in_comment = src[line_start..idx].contains('#');
        let after = &src[idx + fn_name.len()..];
        let after_ws = after.trim_start();
        if valid_prev
            && !in_comment
            && let Some(inner_start) = after_ws.strip_prefix('(')
            && let Some(end) = find_matching_paren(inner_start)
        {
            calls.push(inner_start[..end].to_string());
            search_from = idx + fn_name.len() + (after.len() - after_ws.len()) + 1 + end;
            continue;
        }
        search_from = idx + fn_name.len();
    }
    calls
}

fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for (i, ch) in s.char_indices() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_quote = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_kwarg_str(call_args: &str, key: &str) -> Option<String> {
    let mut search_from = 0;
    while let Some(rel) = call_args[search_from..].find(key) {
        let idx = search_from + rel;
        let valid_prev = idx == 0
            || !call_args.as_bytes()[idx - 1].is_ascii_alphanumeric()
                && call_args.as_bytes()[idx - 1] != b'_';
        if valid_prev {
            let after = call_args[idx + key.len()..].trim_start();
            if let Some(val) = after.strip_prefix('=') {
                let v = val.trim_start();
                if let Some(q) = v.chars().next().filter(|c| *c == '"' || *c == '\'') {
                    let rest = &v[q.len_utf8()..];
                    let end = rest.find(q)?;
                    return Some(rest[..end].to_string());
                }
            }
        }
        search_from = idx + key.len();
    }
    None
}

fn extract_kwarg_bool(call_args: &str, key: &str) -> Option<bool> {
    let mut search_from = 0;
    while let Some(rel) = call_args[search_from..].find(key) {
        let idx = search_from + rel;
        let after = call_args[idx + key.len()..].trim_start();
        if let Some(val) = after.strip_prefix('=') {
            let v = val.trim_start();
            if v.starts_with("True") {
                return Some(true);
            }
            if v.starts_with("False") {
                return Some(false);
            }
        }
        search_from = idx + key.len();
    }
    None
}

fn parse_bcr_module_url(url: &str) -> Option<(String, String, String)> {
    let (base, rest) = url.split_once("/modules/")?;
    let mut parts = rest.split('/');
    let name = parts.next()?.trim();
    let version = parts.next()?.trim();
    if name.is_empty() || version.is_empty() {
        return None;
    }
    Some((base.to_string(), name.to_string(), version.to_string()))
}
