//! Native C/C++ and build-system extractors: vcpkg, Conan, CMake, and Meson.
//!
//! For programmable build systems (CMake, Meson), only static declarations are
//! extracted and the build system is never executed.

use std::fs;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, GitSource,
    InventoryCompleteness, InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity,
    ResolvedComponent, SupportLevel,
};

pub struct VcpkgExtractor;

impl InventoryExtractor for VcpkgExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "vcpkg-native",
            name: "C/C++ vcpkg (vcpkg.json, vcpkg-configuration.json)",
            ecosystems: &["vcpkg"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("vcpkg.json") {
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
        let eco = EcosystemId::new(EcosystemId::VCPKG);
        let owner = ComponentId::new(format!("vcpkg:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let path = project.root.join("vcpkg.json");
        if !path.is_file() {
            return Ok(inventory);
        }
        let raw =
            fs::read_to_string(&path).map_err(|e| format!("failed to read vcpkg.json: {e}"))?;
        let doc: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| format!("invalid vcpkg.json: {e}"))?;
        let ev = evidence.add(EvidenceKind::Manifest { path }, None);

        if let Some(deps) = doc.get("dependencies").and_then(|v| v.as_array()) {
            for dep in deps {
                let (name, version) = if let Some(s) = dep.as_str() {
                    (s, None)
                } else if let Some(obj) = dep.as_object() {
                    let Some(n) = obj.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let v = obj
                        .get("version>=")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    (n, v)
                } else {
                    continue;
                };
                let identity = PackageIdentity::new(
                    eco.clone(),
                    name,
                    None,
                    PackageSource::Registry(RegistryIdentity::public(
                        "https://github.com/microsoft/vcpkg",
                    )),
                );
                inventory.declarations.push(DependencyDeclaration {
                    owner: owner.clone(),
                    package: identity,
                    requirement: version,
                    scope: DependencyScope::Runtime,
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

pub struct ConanExtractor;

impl InventoryExtractor for ConanExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "conan-native",
            name: "C/C++ Conan (conan.lock, conanfile.txt)",
            ecosystems: &["conan"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("conan.lock") {
            SupportLevel::Full
        } else if project.entries.contains("conanfile.txt") {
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
        let eco = EcosystemId::new(EcosystemId::CONAN);
        let owner = ComponentId::new(format!("conan:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let lock_path = project.root.join("conan.lock");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read conan.lock: {e}"))?;
            let doc: serde_json::Value =
                serde_json::from_str(&raw).map_err(|e| format!("invalid conan.lock: {e}"))?;
            let ev = evidence.add(
                EvidenceKind::Lockfile {
                    path: lock_path,
                    format_version: doc
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                },
                None,
            );
            for section in ["requires", "build_requires", "python_requires"] {
                if let Some(arr) = doc.get(section).and_then(|v| v.as_array()) {
                    for item in arr.iter().filter_map(|v| v.as_str()) {
                        let ref_part = item.split('#').next().unwrap_or(item);
                        let (name, version) = match ref_part.split_once('/') {
                            Some((n, v)) => (n, Some(v.split('@').next().unwrap_or(v).to_string())),
                            None => (ref_part, None),
                        };
                        let id = ComponentId::new(format!("conan:{ref_part}"));
                        inventory.components.push(ResolvedComponent {
                            id,
                            package: PackageIdentity::new(
                                eco.clone(),
                                name,
                                version,
                                PackageSource::Registry(RegistryIdentity::public(
                                    "https://center2.conan.io",
                                )),
                            ),
                            checksum: item.split_once('#').map(|(_, rev)| rev.to_string()),
                            licenses: Vec::new(),
                            direct: section == "requires",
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

        let txt_path = project.root.join("conanfile.txt");
        if txt_path.is_file()
            && let Ok(raw) = fs::read_to_string(&txt_path)
        {
            let ev = evidence.add(EvidenceKind::Manifest { path: txt_path }, None);
            let mut in_requires = false;
            for line in raw.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if t.starts_with('[') && t.ends_with(']') {
                    in_requires = t == "[requires]" || t == "[tool_requires]";
                    continue;
                }
                if in_requires {
                    let (name, version) = match t.split_once('/') {
                        Some((n, v)) => (n, Some(v.to_string())),
                        None => (t, None),
                    };
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: PackageIdentity::new(
                            eco.clone(),
                            name,
                            None,
                            PackageSource::Registry(RegistryIdentity::public(
                                "https://center2.conan.io",
                            )),
                        ),
                        requirement: version,
                        scope: DependencyScope::Runtime,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev.clone(),
                    });
                }
            }
        }
        Ok(inventory)
    }
}

pub struct CMakeExtractor;

impl InventoryExtractor for CMakeExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "cmake-static",
            name: "CMake static declarations (CMakeLists.txt)",
            ecosystems: &["cmake"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("CMakeLists.txt") {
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
        let eco = EcosystemId::new("cmake");
        let owner = ComponentId::new(format!("cmake:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Partial,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let path = project.root.join("CMakeLists.txt");
        if !path.is_file() {
            return Ok(inventory);
        }
        let raw =
            fs::read_to_string(&path).map_err(|e| format!("failed to read CMakeLists.txt: {e}"))?;
        let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);

        for line in raw.lines() {
            let t = line.trim();
            if t.starts_with('#') {
                continue;
            }
            if let Some(args) = extract_cmake_call(t, "find_package") {
                let mut toks = args.split_whitespace();
                if let Some(pkg) = toks.next() {
                    let version = toks
                        .next()
                        .filter(|v| v.bytes().next().is_some_and(|b| b.is_ascii_digit()))
                        .map(str::to_string);
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: PackageIdentity::with_kind(
                            ComponentKind::SystemPackage,
                            eco.clone(),
                            pkg,
                            None,
                            PackageSource::Unknown,
                        ),
                        requirement: version,
                        scope: DependencyScope::Build,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev.clone(),
                    });
                }
            }
        }

        inventory.diagnostics.push(ExtractionDiagnostic {
            rule_id: "build_system.static_only".to_string(),
            path: Some(path),
            message: "CMake is programmable; only static find_package() declarations were extracted without executing CMake.".to_string(),
            is_error: false,
        });

        Ok(inventory)
    }
}

pub struct MesonExtractor;

impl InventoryExtractor for MesonExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "meson-static",
            name: "Meson static declarations (meson.build, subprojects/*.wrap)",
            ecosystems: &["meson"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("meson.build") {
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
        let eco = EcosystemId::new("meson");
        let owner = ComponentId::new(format!("meson:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Partial,
            ecosystems: vec![eco.clone()],
            ..Default::default()
        };

        let meson_path = project.root.join("meson.build");
        if meson_path.is_file()
            && let Ok(raw) = fs::read_to_string(&meson_path)
        {
            let ev = evidence.add(EvidenceKind::Manifest { path: meson_path }, None);
            for line in raw.lines() {
                let t = line.trim();
                if t.starts_with('#') {
                    continue;
                }
                if let Some(pos) = t.find("dependency(") {
                    let after = &t[pos + "dependency(".len()..];
                    if let Some(name) = extract_single_quoted(after) {
                        inventory.declarations.push(DependencyDeclaration {
                            owner: owner.clone(),
                            package: PackageIdentity::with_kind(
                                ComponentKind::SystemPackage,
                                eco.clone(),
                                name,
                                None,
                                PackageSource::Unknown,
                            ),
                            requirement: None,
                            scope: DependencyScope::Build,
                            platform: None,
                            features: Vec::new(),
                            alias_of: None,
                            evidence: ev.clone(),
                        });
                    }
                }
            }
        }

        // subprojects/*.wrap
        let subprojects = project.root.join("subprojects");
        if subprojects.is_dir()
            && let Ok(entries) = fs::read_dir(&subprojects)
        {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("wrap") {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(&p) else {
                    continue;
                };
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("unknown")
                    .to_string();
                let mut url = None;
                let mut rev = None;
                for line in raw.lines() {
                    let t = line.trim();
                    if let Some((k, v)) = t.split_once('=') {
                        match k.trim() {
                            "url" => url = Some(v.trim().to_string()),
                            "revision" => rev = Some(v.trim().to_string()),
                            _ => {}
                        }
                    }
                }
                if let Some(u) = url {
                    let ev = evidence.add(EvidenceKind::Manifest { path: p }, None);
                    inventory.declarations.push(DependencyDeclaration {
                        owner: owner.clone(),
                        package: PackageIdentity::with_kind(
                            ComponentKind::GitRepository,
                            eco.clone(),
                            &name,
                            rev.clone(),
                            PackageSource::Git(GitSource {
                                url: u,
                                reference: rev,
                                revision: None,
                            }),
                        ),
                        requirement: None,
                        scope: DependencyScope::Build,
                        platform: None,
                        features: Vec::new(),
                        alias_of: None,
                        evidence: ev,
                    });
                }
            }
        }

        Ok(inventory)
    }
}

fn extract_cmake_call<'a>(line: &'a str, fn_name: &str) -> Option<&'a str> {
    let lower = line.to_ascii_lowercase();
    let needle = format!("{fn_name}(");
    let pos = lower.find(&needle)?;
    let start = pos + needle.len();
    let end = line[start..].find(')')?;
    Some(line[start..start + end].trim())
}

fn extract_single_quoted(s: &str) -> Option<&str> {
    let start = s.find('\'')? + 1;
    let end = s[start..].find('\'')?;
    Some(&s[start..start + end])
}
