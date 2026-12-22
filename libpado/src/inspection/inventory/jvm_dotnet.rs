//! Native extractors for .NET/NuGet, Java/Maven, and JVM/Gradle ecosystems.

use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractorDescriptor, InventoryCompleteness, InventoryExtractor,
    PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent, SupportLevel,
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
        {
            SupportLevel::Full
        } else if project.entries.contains("Directory.Packages.props") {
            SupportLevel::Partial
        } else {
            SupportLevel::None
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
                            PackageSource::Registry(RegistryIdentity::public(NUGET_API)),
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

        let props_path = project.root.join("Directory.Packages.props");
        if props_path.is_file() {
            let raw = fs::read_to_string(&props_path)
                .map_err(|e| format!("failed to read Directory.Packages.props: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Manifest { path: props_path },
                None,
            );
            for line in raw.lines() {
                if let Some(name) = extract_xml_attr(line, "Include") {
                    let ver = extract_xml_attr(line, "Version");
                    if line.contains("PackageVersion") || line.contains("PackageReference") {
                        let identity = PackageIdentity::new(
                            eco.clone(),
                            &name,
                            None,
                            PackageSource::Registry(RegistryIdentity::public(NUGET_API)),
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
        }

        Ok(inventory)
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
        let ev = evidence.add(EvidenceKind::Manifest { path: pom_path }, None);

        let mut in_dep = false;
        let mut group_id = None;
        let mut artifact_id = None;
        let mut version = None;
        let mut scope = DependencyScope::Runtime;

        for line in raw.lines() {
            let t = line.trim();
            if t.contains("<dependency>") {
                in_dep = true;
                group_id = None;
                artifact_id = None;
                version = None;
                scope = DependencyScope::Runtime;
                continue;
            }
            if t.contains("</dependency>") && in_dep {
                in_dep = false;
                if let (Some(g), Some(a)) = (group_id.take(), artifact_id.take()) {
                    let coord = format!("{g}:{a}");
                    let identity = PackageIdentity::new(
                        eco.clone(),
                        &coord,
                        None,
                        PackageSource::Registry(RegistryIdentity::public(MAVEN_CENTRAL)),
                    );
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: identity,
                        requirement: version.take(),
                        scope,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev.clone(),
                    });
                }
                continue;
            }
            if !in_dep {
                continue;
            }
            if let Some(v) = extract_xml_text(t, "groupId") {
                group_id = Some(v);
            } else if let Some(v) = extract_xml_text(t, "artifactId") {
                artifact_id = Some(v);
            } else if let Some(v) = extract_xml_text(t, "version") {
                version = Some(v);
            } else if let Some(v) = extract_xml_text(t, "scope") {
                scope = match v.as_str() {
                    "test" => DependencyScope::Dev,
                    "provided" => DependencyScope::Build,
                    _ => DependencyScope::Runtime,
                };
            }
        }

        Ok(inventory)
    }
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

    fn extract(
        &self,
        project: &ProjectContext,
        evidence: &mut EvidenceStore,
    ) -> Result<DependencyInventory, String> {
        let eco = EcosystemId::new(EcosystemId::GRADLE);
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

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
                    direct: false,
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

fn extract_xml_text(line: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let rest = line.strip_prefix(&open)?;
    let val = rest.strip_suffix(&close)?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_xml_attr(line: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = line.find(&needle)? + needle.len();
    let end = line[start..].find('"')?;
    Some(line[start..start + end].to_string())
}
