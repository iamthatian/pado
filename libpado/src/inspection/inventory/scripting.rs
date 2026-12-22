//! Native extractors for Ruby (Bundler), PHP (Composer), Dart/Flutter (Pub),
//! BEAM (Mix/Hex, Rebar, Gleam), CocoaPods, and Deno.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, InventoryCompleteness, InventoryExtractor,
    PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent, SupportLevel,
};

pub struct RubyExtractor;

impl InventoryExtractor for RubyExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "ruby-native",
            name: "Ruby / Bundler (Gemfile.lock)",
            ecosystems: &["rubygems"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("Gemfile.lock") {
            SupportLevel::Full
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: false,
            resolved_inventory: true,
            dependency_graph: false,
            version_comparison: false,
            update_candidates: true,
            advisories: true,
            licensing: true,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::RUBYGEMS);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let path = project.root.join("Gemfile.lock");
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read Gemfile.lock: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Lockfile {
                path,
                format_version: None,
            },
            None,
        );

        let mut in_specs = false;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed == "specs:" {
                in_specs = true;
                continue;
            }
            if !line.starts_with(' ') && !trimmed.is_empty() {
                in_specs = false;
                continue;
            }
            // Top-level resolved gems in Gemfile.lock are indented by exactly 4 spaces
            if in_specs
                && line.starts_with("    ")
                && !line.starts_with("      ")
                && let Some((name, rest)) = trimmed.split_once(" (")
            {
                let version = rest.trim_end_matches(')');
                let id = ComponentId::new(format!("gem:{name}@{version}"));
                inventory.components.push(ResolvedComponent {
                    id,
                    package: PackageIdentity::new(
                        eco.clone(),
                        name,
                        Some(version.to_string()),
                        PackageSource::Registry(RegistryIdentity::public("https://rubygems.org")),
                    ),
                    checksum: None,
                    licenses: Vec::new(),
                    direct: false,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
            }
        }
        Ok(inventory)
    }
}

pub struct PhpExtractor;

impl InventoryExtractor for PhpExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "php-native",
            name: "PHP / Composer (composer.lock, composer.json)",
            ecosystems: &["packagist"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("composer.lock") {
            SupportLevel::Full
        } else if project.entries.contains("composer.json") {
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
            dependency_graph: false,
            version_comparison: false,
            update_candidates: true,
            advisories: true,
            licensing: true,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::PACKAGIST);
        let owner = ComponentId::new(format!("composer:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let lock_path = project.root.join("composer.lock");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read composer.lock: {e}"))?;
            let doc: serde_json::Value =
                serde_json::from_str(&raw).map_err(|e| format!("invalid composer.lock: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: None,
                },
                None,
            );
            for (key, direct) in [("packages", true), ("packages-dev", true)] {
                if let Some(pkgs) = doc.get(key).and_then(|v| v.as_array()) {
                    for pkg in pkgs {
                        let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let version = pkg
                            .get("version")
                            .and_then(|v| v.as_str())
                            .map(|v| v.trim_start_matches('v').to_string());
                        let checksum = pkg
                            .get("dist")
                            .and_then(|d| d.get("shasum"))
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let id = ComponentId::new(format!(
                            "composer:{name}@{}",
                            version.as_deref().unwrap_or("unknown")
                        ));
                        inventory.components.push(ResolvedComponent {
                            id,
                            package: PackageIdentity::new(
                                eco.clone(),
                                name,
                                version,
                                PackageSource::Registry(RegistryIdentity::public(
                                    "https://packagist.org",
                                )),
                            ),
                            checksum,
                            licenses: Vec::new(),
                            direct,
                            workspace_member: None,
                            install_path: None,
                            evidence: vec![ev.clone()],
                        });
                    }
                }
            }
            inventory.completeness = InventoryCompleteness::Resolved;
            return Ok(inventory);
        }

        let manifest_path = project.root.join("composer.json");
        if manifest_path.is_file()
            && let Ok(raw) = fs::read_to_string(&manifest_path)
            && let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw)
        {
            let ev = evidence.add(
                EvidenceKind::Manifest {
                    path: manifest_path,
                },
                None,
            );
            for (key, scope) in [
                ("require", DependencyScope::Runtime),
                ("require-dev", DependencyScope::Dev),
            ] {
                if let Some(obj) = doc.get(key).and_then(|v| v.as_object()) {
                    for (name, ver) in obj {
                        if name == "php" || name.starts_with("ext-") {
                            continue;
                        }
                        inventory.declarations.push(DependencyDeclaration {
                            owner: owner.clone(),
                            package: PackageIdentity::new(
                                eco.clone(),
                                name,
                                None,
                                PackageSource::Registry(RegistryIdentity::public(
                                    "https://packagist.org",
                                )),
                            ),
                            requirement: ver.as_str().map(str::to_string),
                            scope,
                            platform: None,
                            features: Vec::new(),
                            alias_of: None,
                            evidence: ev.clone(),
                        });
                    }
                }
            }
        }

        Ok(inventory)
    }
}

pub struct DartExtractor;

impl InventoryExtractor for DartExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "dart-native",
            name: "Dart / Flutter (pubspec.lock)",
            ecosystems: &["pub"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("pubspec.lock") {
            SupportLevel::Full
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: false,
            resolved_inventory: true,
            dependency_graph: false,
            version_comparison: true,
            update_candidates: true,
            advisories: true,
            licensing: false,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::PUB);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let path = project.root.join("pubspec.lock");
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read pubspec.lock: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Lockfile {
                path,
                format_version: None,
            },
            None,
        );

        let mut in_packages = false;
        let mut current_name: Option<String> = None;
        let mut current_ver: Option<String> = None;
        let mut current_direct = false;

        let flush = |inv: &mut DependencyInventory,
                     name: &mut Option<String>,
                     ver: &mut Option<String>,
                     direct: &mut bool| {
            if let (Some(n), Some(v)) = (name.take(), ver.take()) {
                let id = ComponentId::new(format!("pub:{n}@{v}"));
                inv.components.push(ResolvedComponent {
                    id,
                    package: PackageIdentity::new(
                        eco.clone(),
                        &n,
                        Some(v),
                        PackageSource::Registry(RegistryIdentity::public("https://pub.dev")),
                    ),
                    checksum: None,
                    licenses: Vec::new(),
                    direct: *direct,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
                *direct = false;
            }
        };

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed == "packages:" {
                in_packages = true;
                continue;
            }
            if !in_packages {
                continue;
            }
            if line.starts_with("  ") && !line.starts_with("    ") && trimmed.ends_with(':') {
                flush(
                    &mut inventory,
                    &mut current_name,
                    &mut current_ver,
                    &mut current_direct,
                );
                current_name = Some(trimmed.trim_end_matches(':').to_string());
            } else if let Some(rest) = trimmed.strip_prefix("version:") {
                current_ver = Some(rest.trim().trim_matches('"').to_string());
            } else if let Some(rest) = trimmed.strip_prefix("dependency:") {
                current_direct = rest.contains("direct");
            }
        }
        flush(
            &mut inventory,
            &mut current_name,
            &mut current_ver,
            &mut current_direct,
        );

        Ok(inventory)
    }
}

pub struct BeamExtractor;

impl InventoryExtractor for BeamExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "beam-native",
            name: "BEAM / Hex (mix.lock, gleam manifest.toml, rebar.lock)",
            ecosystems: &["hex"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("mix.lock")
            || project.entries.contains("manifest.toml")
            || project.entries.contains("rebar.lock")
        {
            SupportLevel::Full
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: false,
            resolved_inventory: true,
            dependency_graph: false,
            version_comparison: true,
            update_candidates: true,
            advisories: true,
            licensing: true,
            lifecycle: false,
        }
    }

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::HEX);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        // Gleam manifest.toml (use gleam.toml to distinguish direct dependencies)
        let manifest_path = project.root.join("manifest.toml");
        if manifest_path.is_file()
            && let Ok(raw) = fs::read_to_string(&manifest_path)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
            && let Some(pkgs) = doc.get("packages").and_then(|v| v.as_array())
        {
            let direct_gleam = read_gleam_direct_deps(&project.root);
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: manifest_path,
                    format_version: None,
                },
                None,
            );
            for pkg in pkgs {
                let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let version = pkg
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let source = match pkg.get("source").and_then(|v| v.as_str()) {
                    Some("hex") => PackageSource::Registry(RegistryIdentity::public("https://hex.pm")),
                    Some("local") => PackageSource::LocalPath {
                        path: std::path::PathBuf::from(
                            pkg.get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or("."),
                        ),
                    },
                    _ => PackageSource::Unknown,
                };
                let id = ComponentId::new(format!(
                    "hex:{name}@{}",
                    version.as_deref().unwrap_or("unknown")
                ));
                inventory.components.push(ResolvedComponent {
                    id,
                    package: PackageIdentity::new(eco.clone(), name, version, source),
                    checksum: pkg
                        .get("outer_checksum")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    licenses: Vec::new(),
                    direct: direct_gleam.contains(name),
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
            }
            return Ok(inventory);
        }

        // Elixir mix.lock: `"name": {:hex, :name, "1.2.3", ...}`
        let mix_lock = project.root.join("mix.lock");
        if mix_lock.is_file()
            && let Ok(raw) = fs::read_to_string(&mix_lock)
        {
            let direct_mix = read_mix_direct_deps(&project.root);
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: mix_lock,
                    format_version: None,
                },
                None,
            );
            for line in raw.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix('"')
                    && let Some((name, after)) = rest.split_once("\": {:hex,")
                {
                    let mut quoted = after.split('"');
                    let _ = quoted.next();
                    if let Some(version) = quoted.next() {
                        let id = ComponentId::new(format!("hex:{name}@{version}"));
                        inventory.components.push(ResolvedComponent {
                            id,
                            package: PackageIdentity::new(
                                eco.clone(),
                                name,
                                Some(version.to_string()),
                                PackageSource::Registry(RegistryIdentity::public("https://hex.pm")),
                            ),
                            checksum: None,
                            licenses: Vec::new(),
                            direct: direct_mix.contains(name),
                            workspace_member: None,
                            install_path: None,
                            evidence: vec![ev.clone()],
                        });
                    }
                }
            }
            return Ok(inventory);
        }

        // Erlang rebar.lock: `{<<"name">>,{pkg,<<"hex_name">>,<<"1.2.3">>},0}`
        let rebar_lock = project.root.join("rebar.lock");
        if rebar_lock.is_file()
            && let Ok(raw) = fs::read_to_string(&rebar_lock)
        {
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: rebar_lock,
                    format_version: None,
                },
                None,
            );
            for (name, version, level) in parse_rebar_lock_entries(&raw) {
                let id = ComponentId::new(format!("hex:{name}@{version}"));
                inventory.components.push(ResolvedComponent {
                    id,
                    package: PackageIdentity::new(
                        eco.clone(),
                        &name,
                        Some(version),
                        PackageSource::Registry(RegistryIdentity::public("https://hex.pm")),
                    ),
                    checksum: None,
                    licenses: Vec::new(),
                    direct: level == 0,
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
            }
        }

        Ok(inventory)
    }
}

fn read_gleam_direct_deps(root: &Path) -> BTreeSet<String> {
    let mut direct = BTreeSet::new();
    let path = root.join("gleam.toml");
    let Ok(raw) = fs::read_to_string(path) else {
        return direct;
    };
    let Ok(doc) = toml::from_str::<toml::Value>(&raw) else {
        return direct;
    };
    for section in ["dependencies", "dev-dependencies"] {
        if let Some(tbl) = doc.get(section).and_then(|v| v.as_table()) {
            for name in tbl.keys() {
                direct.insert(name.clone());
            }
        }
    }
    direct
}

fn read_mix_direct_deps(root: &Path) -> BTreeSet<String> {
    let mut direct = BTreeSet::new();
    let path = root.join("mix.exs");
    let Ok(raw) = fs::read_to_string(path) else {
        return direct;
    };
    // Extract Elixir dep tuples `{:dep_name, ...}` inside `mix.exs`
    let mut in_deps_fn = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("defp deps") || t.starts_with("def deps") {
            in_deps_fn = true;
            continue;
        }
        if in_deps_fn && t == "end" {
            in_deps_fn = false;
            continue;
        }
        if in_deps_fn
            && let Some(after) = t.strip_prefix("{:")
            && let Some((name, _)) = after.split_once(',')
        {
            let clean = name.trim();
            if !clean.is_empty()
                && clean
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                direct.insert(clean.to_string());
            }
        }
    }
    direct
}

/// Parses Erlang `rebar.lock` `{<<"app">>,{pkg,<<"pkg_name">>,<<"ver">>},level}` entries.
fn parse_rebar_lock_entries(raw: &str) -> Vec<(String, String, u32)> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(idx) = rest.find("{pkg,") {
        let after = &rest[idx + "{pkg,".len()..];
        let mut parts = after.split("<<\"");
        let _ = parts.next();
        let pkg_name = parts
            .next()
            .and_then(|s| s.split("\">>").next())
            .map(str::to_string);
        let version = parts
            .next()
            .and_then(|s| s.split("\">>").next())
            .map(str::to_string);
        if let (Some(name), Some(ver)) = (pkg_name, version) {
            let level = after
                .find("},")
                .and_then(|end| {
                    let after_brace = &after[end + 2..];
                    let digits: String = after_brace
                        .trim_start()
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    digits.parse::<u32>().ok()
                })
                .unwrap_or(1);
            out.push((name, ver, level));
        }
        rest = after;
    }
    out
}

pub struct CocoaPodsExtractor;

impl InventoryExtractor for CocoaPodsExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "cocoapods-native",
            name: "Apple / CocoaPods (Podfile.lock)",
            ecosystems: &["cocoapods"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("Podfile.lock") {
            SupportLevel::Full
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: false,
            resolved_inventory: true,
            dependency_graph: false,
            version_comparison: true,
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
        let eco = EcosystemId::new(EcosystemId::COCOAPODS);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let path = project.root.join("Podfile.lock");
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read Podfile.lock: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Lockfile {
                path,
                format_version: None,
            },
            None,
        );

        let mut in_pods = false;
        for line in raw.lines() {
            if line.trim() == "PODS:" {
                in_pods = true;
                continue;
            }
            if !line.starts_with(' ') && !line.trim().is_empty() {
                in_pods = false;
                continue;
            }
            if in_pods && line.starts_with("  - ") {
                let item = line.trim_start_matches("  - ").trim().trim_end_matches(':');
                if let Some((name, rest)) = item.split_once(" (") {
                    let version = rest.trim_end_matches(')');
                    let id = ComponentId::new(format!("cocoapods:{name}@{version}"));
                    inventory.components.push(ResolvedComponent {
                        id,
                        package: PackageIdentity::new(
                            eco.clone(),
                            name,
                            Some(version.to_string()),
                            PackageSource::Registry(RegistryIdentity::public(
                                "https://cdn.cocoapods.org",
                            )),
                        ),
                        checksum: None,
                        licenses: Vec::new(),
                        direct: false,
                        workspace_member: None,
                        install_path: None,
                        evidence: vec![ev.clone()],
                    });
                }
            }
        }
        Ok(inventory)
    }
}

pub struct DenoExtractor;

impl InventoryExtractor for DenoExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "deno-native",
            name: "Deno (deno.lock, deno.json)",
            ecosystems: &["deno"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("deno.lock") {
            SupportLevel::Full
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: false,
            resolved_inventory: true,
            dependency_graph: false,
            version_comparison: true,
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
        let eco = EcosystemId::new(EcosystemId::DENO);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Resolved,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };
        let path = project.root.join("deno.lock");
        let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read deno.lock: {e}"))?;
        let doc: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| format!("invalid deno.lock: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Lockfile {
                path,
                format_version: doc
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            },
            None,
        );

        for (section, reg_url) in [
            ("jsr", "https://jsr.io"),
            ("npm", "https://registry.npmjs.org"),
        ] {
            if let Some(obj) = doc.get(section).and_then(|v| v.as_object()) {
                for (spec, meta) in obj {
                    let (name, version) = match spec.rsplit_once('@') {
                        Some((n, v)) if !n.is_empty() => (n, Some(v.to_string())),
                        _ => (spec.as_str(), None),
                    };
                    let checksum = meta
                        .get("integrity")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let id = ComponentId::new(format!("deno:{section}:{spec}"));
                    inventory.components.push(ResolvedComponent {
                        id,
                        package: PackageIdentity::new(
                            eco.clone(),
                            name,
                            version,
                            PackageSource::Registry(RegistryIdentity::public(reg_url)),
                        ),
                        checksum,
                        licenses: Vec::new(),
                        direct: false,
                        workspace_member: None,
                        install_path: None,
                        evidence: vec![ev.clone()],
                    });
                }
            }
        }
        Ok(inventory)
    }
}
