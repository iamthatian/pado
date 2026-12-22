//! Native Zig dependency extractor (`build.zig.zon`).
//!
//! Extracts package URLs, integrity hashes, and local path dependencies from
//! the `.dependencies = .{ ... }` block of Zig Object Notation manifests.

use std::fs;
use std::path::PathBuf;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, GitSource, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, ResolvedComponent, SupportLevel,
};

pub struct ZigExtractor;

impl InventoryExtractor for ZigExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "zig-native",
            name: "Zig (build.zig.zon)",
            ecosystems: &["zig"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("build.zig.zon") {
            SupportLevel::Full
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: true,
            resolved_inventory: true,
            dependency_graph: false,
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
        let eco = EcosystemId::new(EcosystemId::ZIG);
        let owner = ComponentId::new(format!("zig:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let path = project.root.join("build.zig.zon");
        if !path.is_file() {
            return Ok(inventory);
        }
        let raw =
            fs::read_to_string(&path).map_err(|e| format!("failed to read build.zig.zon: {e}"))?;
        let ev = evidence.add(EvidenceKind::Manifest { path }, None);

        let cleaned = strip_zon_comments(&raw);
        let Some(deps_block) = find_named_block(&cleaned, ".dependencies") else {
            return Ok(inventory);
        };

        let mut all_pinned = true;
        let mut any_dep = false;
        for (dep_name, body) in parse_zon_entries(deps_block) {
            any_dep = true;
            let url_val = extract_zon_string_field(body, ".url");
            let hash_val = extract_zon_string_field(body, ".hash");
            let path_val = extract_zon_string_field(body, ".path");

            let (source, version) = if let Some(ref local) = path_val {
                (
                    PackageSource::LocalPath {
                        path: PathBuf::from(local),
                    },
                    None,
                )
            } else if let Some(ref url) = url_val {
                let ver = infer_zig_version_from_url(url);
                let src = if url.starts_with("git+")
                    || url.contains("github.com")
                    || url.contains("gitlab.com")
                    || url.contains("codeberg.org")
                {
                    let rev = url
                        .split_once('#')
                        .map(|(_, r)| r.trim().to_string())
                        .filter(|r| !r.is_empty());
                    PackageSource::Git(GitSource {
                        url: url.clone(),
                        reference: ver.clone(),
                        revision: rev,
                    })
                } else {
                    PackageSource::Unknown
                };
                (src, ver)
            } else {
                (PackageSource::Unknown, None)
            };

            let req = url_val
                .clone()
                .or_else(|| path_val.clone())
                .or_else(|| version.clone());
            let identity = PackageIdentity::new(eco.clone(), &dep_name, version.clone(), source);
            inventory.declarations.push(DependencyDeclaration {
                owner: owner.clone(),
                package: identity.clone(),
                requirement: req,
                scope: DependencyScope::Runtime,
                platform: None,
                features: Vec::new(),
                alias_of: None,
                evidence: ev.clone(),
            });

            if hash_val.is_some() || path_val.is_some() {
                let id_ver = hash_val
                    .as_deref()
                    .or(version.as_deref())
                    .or(path_val.as_deref())
                    .unwrap_or("local");
                let comp_id = ComponentId::new(format!("zig:{dep_name}@{id_ver}"));
                inventory.components.push(ResolvedComponent {
                    id: comp_id.clone(),
                    package: identity,
                    checksum: hash_val,
                    licenses: Vec::new(),
                    direct: true,
                    workspace_member: None,
                    install_path: path_val.map(PathBuf::from),
                    evidence: vec![ev.clone()],
                });
                inventory.edges.push(DependencyEdge {
                    from: owner.clone(),
                    to: comp_id,
                    scope: DependencyScope::Runtime,
                });
            } else {
                all_pinned = false;
            }
        }

        if any_dep && all_pinned {
            inventory.completeness = InventoryCompleteness::Resolved;
        }
        Ok(inventory)
    }
}

fn strip_zon_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
            out.push(ch);
        } else if ch == '/' && chars.peek() == Some(&'/') {
            for c in chars.by_ref() {
                if c == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn find_named_block<'a>(src: &'a str, key: &str) -> Option<&'a str> {
    let mut search_from = 0;
    while let Some(rel) = src[search_from..].find(key) {
        let idx = search_from + rel;
        let after = src[idx + key.len()..].trim_start();
        if let Some(after_eq) = after.strip_prefix('=') {
            let after_dot = after_eq.trim_start().strip_prefix(".{")?;
            let block_start = src.len() - after_dot.len();
            return slice_matching_braces(&src[block_start..]);
        }
        search_from = idx + key.len();
    }
    None
}

fn slice_matching_braces(after_open: &str) -> Option<&str> {
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in after_open.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&after_open[..idx]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses `.name = .{ ... }` and `.@"quoted-name" = .{ ... }` entries at depth 0.
fn parse_zon_entries(block: &str) -> Vec<(String, &str)> {
    let mut entries = Vec::new();
    let bytes = block.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'.' {
            i += 1;
            continue;
        }
        i += 1;
        let name = if block[i..].starts_with("@\"") {
            i += 2;
            let start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let n = block[start..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            n
        } else {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            block[start..i].to_string()
        };
        if name.is_empty() {
            continue;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if !block[i..].starts_with(".{") {
            continue;
        }
        i += 2;
        let Some(body) = slice_matching_braces(&block[i..]) else {
            break;
        };
        entries.push((name, body));
        i += body.len() + 1;
    }
    entries
}

fn extract_zon_string_field(body: &str, field: &str) -> Option<String> {
    let mut search_from = 0;
    while let Some(rel) = body[search_from..].find(field) {
        let idx = search_from + rel;
        let after = body[idx + field.len()..].trim_start();
        if let Some(after_eq) = after.strip_prefix('=') {
            let trimmed = after_eq.trim_start();
            if let Some(rest) = trimmed.strip_prefix('"') {
                let end = rest.find('"')?;
                return Some(rest[..end].to_string());
            }
        }
        search_from = idx + field.len();
    }
    None
}

fn infer_zig_version_from_url(url: &str) -> Option<String> {
    if let Some((_, frag)) = url.split_once('#') {
        let f = frag.trim();
        if !f.is_empty() {
            return Some(f.to_string());
        }
    }
    let path = url.split('?').next().unwrap_or(url);
    let file = path.rsplit('/').next()?;
    let stem = file
        .strip_suffix(".tar.gz")
        .or_else(|| file.strip_suffix(".tgz"))
        .or_else(|| file.strip_suffix(".tar.xz"))
        .or_else(|| file.strip_suffix(".zip"))?;
    let v = stem.trim_start_matches('v');
    if !v.is_empty() && v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Some(v.to_string());
    }
    None
}
