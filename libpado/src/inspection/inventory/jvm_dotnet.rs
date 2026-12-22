//! Native extractors for .NET/NuGet, Java/Maven, and JVM/Gradle ecosystems.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent,
    SupportLevel,
};

const NUGET_API: &str = "https://api.nuget.org/v3/index.json";
const MAVEN_CENTRAL: &str = "https://repo.maven.apache.org/maven2";

pub struct NuGetExtractor;

impl InventoryExtractor for NuGetExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "nuget-native",
            name: ".NET / NuGet (packages.lock.json, project.assets.json, Directory.Packages.props)",
            ecosystems: &["nuget"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("packages.lock.json")
            || project.entries.contains("project.assets.json")
            || project.root.join("obj/project.assets.json").is_file()
        {
            SupportLevel::Full
        } else if project.entries.contains("Directory.Packages.props") {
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
        let eco = EcosystemId::new(EcosystemId::NUGET);
        let owner = ComponentId::new(format!("nuget:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let nuget_sources = read_nuget_config_sources(&project.root);

        // 1. packages.lock.json
        let lock_path = project.root.join("packages.lock.json");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read packages.lock.json: {e}"))?;
            let doc: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("invalid packages.lock.json: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: doc
                        .get("version")
                        .and_then(|v| v.as_u64())
                        .map(|v| v.to_string()),
                },
                None,
            );
            let pkg_source = classify_nuget_sources(&nuget_sources);
            if let Some(deps_by_tfm) = doc.get("dependencies").and_then(|v| v.as_object()) {
                for (_tfm, pkgs) in deps_by_tfm {
                    let Some(pkg_map) = pkgs.as_object() else {
                        continue;
                    };
                    for (name, meta) in pkg_map {
                        let resolved = meta
                            .get("resolved")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let dep_type = meta.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        let direct = dep_type.eq_ignore_ascii_case("Direct");
                        let checksum = meta
                            .get("contentHash")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let id = ComponentId::new(format!(
                            "nuget:{name}@{}",
                            resolved.as_deref().unwrap_or("unknown")
                        ));
                        let identity = PackageIdentity::new(
                            eco.clone(),
                            name,
                            resolved,
                            pkg_source.clone(),
                        );
                        inventory.components.push(ResolvedComponent {
                            id,
                            package: identity,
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

        // 2. project.assets.json (root or obj/project.assets.json)
        let assets_path = if project.root.join("project.assets.json").is_file() {
            Some(project.root.join("project.assets.json"))
        } else if project.root.join("obj/project.assets.json").is_file() {
            Some(project.root.join("obj/project.assets.json"))
        } else {
            None
        };
        if let Some(assets_path) = assets_path {
            let raw = fs::read_to_string(&assets_path)
                .map_err(|e| format!("failed to read project.assets.json: {e}"))?;
            let doc: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("invalid project.assets.json: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: assets_path,
                    format_version: doc
                        .get("version")
                        .and_then(|v| v.as_u64())
                        .map(|v| v.to_string()),
                },
                None,
            );

            // Extract restore sources directly from project.assets.json when available
            let mut effective_sources = nuget_sources;
            if let Some(restore_sources) = doc
                .get("project")
                .and_then(|p| p.get("restore"))
                .and_then(|r| r.get("sources"))
                .and_then(|s| s.as_object())
            {
                effective_sources = restore_sources.keys().cloned().collect();
            }
            let pkg_source = classify_nuget_sources(&effective_sources);

            // Collect direct dependency names from project.frameworks.*.dependencies
            let mut direct_names: BTreeSet<String> = BTreeSet::new();
            if let Some(frameworks) = doc
                .get("project")
                .and_then(|p| p.get("frameworks"))
                .and_then(|f| f.as_object())
            {
                for (_tfm, fw) in frameworks {
                    if let Some(deps) = fw.get("dependencies").and_then(|d| d.as_object()) {
                        for dep_name in deps.keys() {
                            direct_names.insert(dep_name.to_ascii_lowercase());
                        }
                    }
                }
            }

            if let Some(libraries) = doc.get("libraries").and_then(|v| v.as_object()) {
                for (key, meta) in libraries {
                    let lib_type = meta.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if !lib_type.eq_ignore_ascii_case("package") {
                        continue;
                    }
                    let Some((name, version)) = key.split_once('/') else {
                        continue;
                    };
                    let checksum = meta
                        .get("sha512")
                        .and_then(|v| v.as_str())
                        .map(|h| format!("sha512-{h}"));
                    let direct = direct_names.contains(&name.to_ascii_lowercase());
                    let id = ComponentId::new(format!("nuget:{name}@{version}"));
                    let identity = PackageIdentity::new(
                        eco.clone(),
                        name,
                        Some(version.to_string()),
                        pkg_source.clone(),
                    );
                    inventory.components.push(ResolvedComponent {
                        id,
                        package: identity,
                        checksum,
                        licenses: Vec::new(),
                        direct,
                        workspace_member: None,
                        install_path: None,
                        evidence: vec![ev.clone()],
                    });
                }
            }

            inventory.completeness = InventoryCompleteness::Resolved;
            return Ok(inventory);
        }

        // 3. Directory.Packages.props (structured XML via roxmltree)
        let props_path = project.root.join("Directory.Packages.props");
        if props_path.is_file() {
            let raw = fs::read_to_string(&props_path)
                .map_err(|e| format!("failed to read Directory.Packages.props: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Manifest {
                    path: props_path.clone(),
                },
                None,
            );
            let pkg_source = classify_nuget_sources(&nuget_sources);
            match roxmltree::Document::parse(&raw) {
                Ok(xml) => {
                    for node in xml.descendants().filter(|n| n.is_element()) {
                        let tag = node.tag_name().name();
                        if tag == "PackageVersion" || tag == "PackageReference" {
                            let Some(name) = node.attribute("Include") else {
                                continue;
                            };
                            let ver = node.attribute("Version").map(str::to_string).or_else(|| {
                                node.children()
                                    .find(|c| c.is_element() && c.tag_name().name() == "Version")
                                    .and_then(|c| c.text())
                                    .map(|s| s.trim().to_string())
                            });
                            let identity =
                                PackageIdentity::new(eco.clone(), name, None, pkg_source.clone());
                            inventory.declarations.push(DependencyDeclaration {
                                owner: owner.clone(),
                                package: identity,
                                requirement: ver,
                                scope: DependencyScope::Runtime,
                                platform: None,
                                features: Vec::new(),
                                alias_of: None,
                                evidence: ev.clone(),
                            });
                        }
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(props_path),
                        message: format!("invalid Directory.Packages.props XML: {e}"),
                        is_error: true,
                    });
                    inventory.completeness = InventoryCompleteness::Partial;
                }
            }
        }

        Ok(inventory)
    }
}

fn read_nuget_config_sources(root: &Path) -> Vec<String> {
    let mut sources = Vec::new();
    for fname in ["nuget.config", "NuGet.Config", "NuGet.config"] {
        let path = root.join(fname);
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(doc) = roxmltree::Document::parse(&raw) else {
            continue;
        };
        if let Some(pkg_sources) = doc
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("packageSources"))
        {
            for child in pkg_sources.children().filter(|n| n.is_element()) {
                let tag = child.tag_name().name();
                if tag.eq_ignore_ascii_case("clear") {
                    sources.clear();
                } else if tag.eq_ignore_ascii_case("add")
                    && let Some(val) = child.attribute("value")
                {
                    sources.push(val.trim().to_string());
                }
            }
        }
        break;
    }
    sources
}

/// Requires positive evidence of public NuGet origin when custom feeds are configured.
/// If a `nuget.config` or `project.assets.json` specifies ONLY `api.nuget.org`, marks public.
/// If any non-public feed is configured, marks `PackageSource::Unknown` so private packages
/// are never leaked to public providers.
fn classify_nuget_sources(sources: &[String]) -> PackageSource {
    if sources.is_empty() {
        // Without explicit restore/source evidence, treat as unknown to protect private feeds.
        return PackageSource::Unknown;
    }
    let all_public_nuget = sources.iter().all(|s| {
        let lower = s.trim().to_ascii_lowercase();
        lower.starts_with("https://api.nuget.org/")
            || lower == "https://api.nuget.org"
            || lower.starts_with("https://www.nuget.org/api/")
    });
    if all_public_nuget {
        PackageSource::Registry(RegistryIdentity::public(NUGET_API))
    } else if sources.len() == 1 {
        PackageSource::Registry(RegistryIdentity::alternative(sources[0].clone()))
    } else {
        PackageSource::Unknown
    }
}

pub struct MavenExtractor;

impl InventoryExtractor for MavenExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "maven-native",
            name: "Java / Maven (pom.xml declarations)",
            ecosystems: &["maven"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("pom.xml") {
            SupportLevel::Partial
        } else {
            SupportLevel::None
        }
    }

    fn capabilities(&self) -> EcosystemCapabilities {
        EcosystemCapabilities {
            recognition: true,
            declarations: true,
            resolved_inventory: false,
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
        let eco = EcosystemId::new(EcosystemId::MAVEN);
        let owner = ComponentId::new(format!("maven:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let pom_path = project.root.join("pom.xml");
        if !pom_path.is_file() {
            return Ok(inventory);
        }
        let raw = fs::read_to_string(&pom_path)
            .map_err(|e| format!("failed to read pom.xml: {e}"))?;
        let ev = evidence.add(
            EvidenceKind::Manifest {
                path: pom_path.clone(),
            },
            None,
        );

        let xml = match roxmltree::Document::parse(&raw) {
            Ok(doc) => doc,
            Err(e) => {
                inventory.diagnostics.push(ExtractionDiagnostic {
                    rule_id: "manifest.invalid".to_string(),
                    path: Some(pom_path),
                    message: format!("invalid pom.xml XML: {e}"),
                    is_error: true,
                });
                inventory.completeness = InventoryCompleteness::Partial;
                return Ok(inventory);
            }
        };

        let root = xml.root_element();

        // Collect `<properties>` for `${prop}` interpolation
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        if let Some(proj_ver) = child_text(root, "version") {
            props.insert("project.version".to_string(), proj_ver);
        }
        if let Some(props_node) = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "properties")
        {
            for child in props_node.children().filter(|n| n.is_element()) {
                if let Some(val) = child.text().map(str::trim).filter(|s| !s.is_empty()) {
                    props.insert(child.tag_name().name().to_string(), val.to_string());
                }
            }
        }

        // Check whether custom `<repositories>` are declared (provenance protection)
        let has_custom_repos = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "repositories")
            .is_some_and(|repos| {
                repos
                    .children()
                    .any(|r| r.is_element() && r.tag_name().name() == "repository")
            });
        let pkg_source = if has_custom_repos {
            PackageSource::Unknown
        } else {
            PackageSource::Registry(RegistryIdentity::public(MAVEN_CENTRAL))
        };

        // Extract direct `<dependencies><dependency>...</dependency></dependencies>`
        if let Some(deps_node) = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "dependencies")
        {
            for dep in deps_node
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "dependency")
            {
                let Some(group_id) = child_text(dep, "groupId") else {
                    continue;
                };
                let Some(artifact_id) = child_text(dep, "artifactId") else {
                    continue;
                };
                let version = child_text(dep, "version").map(|v| interpolate_maven_props(&v, &props));
                let scope = match child_text(dep, "scope").as_deref() {
                    Some("test") => DependencyScope::Dev,
                    Some("provided") => DependencyScope::Build,
                    _ => DependencyScope::Runtime,
                };
                let coord = format!("{group_id}:{artifact_id}");
                let identity = PackageIdentity::new(eco.clone(), &coord, None, pkg_source.clone());
                inventory.declarations.push(DependencyDeclaration {
                    owner: owner.clone(),
                    package: identity,
                    requirement: version,
                    scope,
                    platform: None,
                    features: Vec::new(),
                    alias_of: None,
                    evidence: ev.clone(),
                });
            }
        }

        Ok(inventory)
    }
}

fn child_text(parent: roxmltree::Node<'_, '_>, tag: &str) -> Option<String> {
    parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == tag)
        .and_then(|n| n.text())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn interpolate_maven_props(raw: &str, props: &BTreeMap<String, String>) -> String {
    let mut out = raw.to_string();
    if let Some(inner) = raw.strip_prefix("${").and_then(|s| s.strip_suffix('}'))
        && let Some(val) = props.get(inner)
    {
        out = val.clone();
    }
    out
}

pub struct GradleExtractor;

impl InventoryExtractor for GradleExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "gradle-native",
            name: "JVM / Gradle (gradle.lockfile, libs.versions.toml)",
            ecosystems: &["gradle"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("gradle.lockfile") {
            SupportLevel::Full
        } else if project.entries.contains("libs.versions.toml")
            || project.root.join("gradle/libs.versions.toml").is_file()
        {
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
        let eco = EcosystemId::new(EcosystemId::GRADLE);
        let owner = ComponentId::new(format!("gradle:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        // 1. Version catalog (`gradle/libs.versions.toml` or `libs.versions.toml`)
        let catalog_path = if project.root.join("gradle/libs.versions.toml").is_file() {
            Some(project.root.join("gradle/libs.versions.toml"))
        } else if project.root.join("libs.versions.toml").is_file() {
            Some(project.root.join("libs.versions.toml"))
        } else {
            None
        };
        let mut direct_coords: BTreeSet<String> = BTreeSet::new();
        if let Some(cat_path) = catalog_path
            && let Ok(raw) = fs::read_to_string(&cat_path)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
        {
            let ev = evidence.add(EvidenceKind::Manifest { path: cat_path }, None);
            let versions: BTreeMap<String, String> = doc
                .get("versions")
                .and_then(|v| v.as_table())
                .map(|t| {
                    t.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default();

            if let Some(libs) = doc.get("libraries").and_then(|v| v.as_table()) {
                for (_alias, spec) in libs {
                    let (coord, ver) = if let Some(s) = spec.as_str() {
                        let mut parts = s.split(':');
                        let (Some(g), Some(a)) = (parts.next(), parts.next()) else {
                            continue;
                        };
                        (format!("{g}:{a}"), parts.next().map(str::to_string))
                    } else if let Some(tbl) = spec.as_table() {
                        let coord = if let Some(m) = tbl.get("module").and_then(|v| v.as_str()) {
                            m.to_string()
                        } else if let (Some(g), Some(a)) = (
                            tbl.get("group").and_then(|v| v.as_str()),
                            tbl.get("name").and_then(|v| v.as_str()),
                        ) {
                            format!("{g}:{a}")
                        } else {
                            continue;
                        };
                        let ver = tbl.get("version").and_then(|v| {
                            v.as_str().map(str::to_string).or_else(|| {
                                v.get("ref")
                                    .and_then(|r| r.as_str())
                                    .and_then(|r| versions.get(r).cloned())
                            })
                        });
                        (coord, ver)
                    } else {
                        continue;
                    };
                    direct_coords.insert(coord.clone());
                    let identity = PackageIdentity::new(
                        eco.clone(),
                        &coord,
                        None,
                        PackageSource::Unknown,
                    );
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: identity,
                        requirement: ver,
                        scope: DependencyScope::Runtime,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev.clone(),
                    });
                }
            }
        }

        // 2. gradle.lockfile
        let lock_path = project.root.join("gradle.lockfile");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read gradle.lockfile: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: None,
                },
                None,
            );
            for line in raw.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with("empty=") {
                    continue;
                }
                let coord = t.split('=').next().unwrap_or(t);
                let mut parts = coord.split(':');
                let (Some(group), Some(artifact), Some(version)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let name = format!("{group}:{artifact}");
                let id = ComponentId::new(format!("gradle:{name}@{version}"));
                let identity = PackageIdentity::new(
                    eco.clone(),
                    &name,
                    Some(version.to_string()),
                    PackageSource::Registry(RegistryIdentity::public(MAVEN_CENTRAL)),
                );
                inventory.components.push(ResolvedComponent {
                    id,
                    package: identity,
                    checksum: None,
                    licenses: Vec::new(),
                    direct: direct_coords.contains(&name),
                    workspace_member: None,
                    install_path: None,
                    evidence: vec![ev.clone()],
                });
            }
            inventory.completeness = InventoryCompleteness::Resolved;
        }

        Ok(inventory)
    }
}
