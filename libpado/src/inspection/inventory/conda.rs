//! Native Conda and Pixi dependency extractors.
//!
//! Both extractors share a common Conda package model (`EcosystemId::CONDA`) while
//! preserving their distinct environment and lockfile semantics:
//! - `CondaExtractor`: `environment.yml`, `environment.yaml`, `conda-lock.yml`, `conda-lock.yaml`
//! - `PixiExtractor`: `pixi.toml`, `pixi.lock` (both Conda and PyPI dependencies across environments)

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceId, EvidenceKind, EvidenceStore};
use crate::inspection::inventory::{
    ComponentId, DependencyDeclaration, DependencyEdge, DependencyInventory, DependencyScope,
    EcosystemCapabilities, ExtractionDiagnostic, ExtractorDescriptor, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, RegistryIdentity, ResolvedComponent,
    SupportLevel,
};

const CONDA_ENV_FILES: &[&str] = &["environment.yml", "environment.yaml"];
const CONDA_LOCK_FILES: &[&str] = &["conda-lock.yml", "conda-lock.yaml"];

fn classify_conda_channel_source(channel: Option<&str>) -> PackageSource {
    let Some(raw) = channel.map(str::trim).filter(|s| !s.is_empty()) else {
        return PackageSource::Unknown;
    };
    let lower = raw.to_ascii_lowercase();
    if lower == "conda-forge" || lower.contains("conda.anaconda.org/conda-forge") {
        return PackageSource::Registry(RegistryIdentity::public(
            "https://conda.anaconda.org/conda-forge",
        ));
    }
    if lower == "defaults"
        || lower == "main"
        || lower == "r"
        || lower.contains("repo.anaconda.com/pkgs/")
    {
        return PackageSource::Registry(RegistryIdentity::public("https://repo.anaconda.com"));
    }
    if lower == "bioconda" || lower.contains("conda.anaconda.org/bioconda") {
        return PackageSource::Registry(RegistryIdentity::public(
            "https://conda.anaconda.org/bioconda",
        ));
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        // Strip filename suffix if a full artifact URL was provided
        if let Ok(parsed) = url::Url::parse(raw)
            && let Some(host) = parsed.host_str()
        {
            if host == "conda.anaconda.org" || host == "repo.anaconda.com" {
                return PackageSource::Registry(RegistryIdentity::public(format!(
                    "{}://{host}",
                    parsed.scheme()
                )));
            }
            return PackageSource::Registry(RegistryIdentity::alternative(format!(
                "{}://{host}",
                parsed.scheme()
            )));
        }
        return PackageSource::Registry(RegistryIdentity::alternative(raw));
    }
    PackageSource::Unknown
}

fn classify_pypi_index_url(url_opt: Option<&str>) -> PackageSource {
    let Some(raw) = url_opt.map(str::trim).filter(|s| !s.is_empty()) else {
        return PackageSource::Unknown;
    };
    if let Ok(parsed) = url::Url::parse(raw)
        && let Some(host) = parsed.host_str()
    {
        let h = host.to_ascii_lowercase();
        if matches!(
            h.as_str(),
            "pypi.org" | "files.pythonhosted.org" | "pypi.python.org"
        ) {
            return PackageSource::Registry(RegistryIdentity::public("https://pypi.org"));
        }
        return PackageSource::Registry(RegistryIdentity::alternative(format!(
            "{}://{host}",
            parsed.scheme()
        )));
    }
    PackageSource::Unknown
}

/// Parses a Conda matchspec such as `numpy>=1.24`, `conda-forge::python=3.11`, or `scipy 1.11.*`.
fn parse_conda_spec(raw: &str) -> Option<(Option<String>, String, Option<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (channel, spec) = match trimmed.split_once("::") {
        Some((ch, rest)) => (Some(ch.trim().to_string()), rest.trim()),
        None => (None, trimmed),
    };
    let mut name_end = spec.len();
    for (idx, ch) in spec.char_indices() {
        if matches!(ch, '=' | '<' | '>' | '!' | '~' | ' ' | '\t') {
            name_end = idx;
            break;
        }
    }
    let name = spec[..name_end].trim();
    if name.is_empty() {
        return None;
    }
    let req = spec[name_end..].trim();
    let requirement = if req.is_empty() || req == "*" {
        None
    } else {
        Some(req.to_string())
    };
    Some((channel, name.to_string(), requirement))
}

#[allow(clippy::too_many_arguments)]
fn push_conda_declaration(
    inventory: &mut DependencyInventory,
    owner: &ComponentId,
    eco: &EcosystemId,
    name: &str,
    requirement: Option<String>,
    channel: Option<&str>,
    scope: DependencyScope,
    platform: Option<String>,
    ev: &EvidenceId,
) {
    inventory.declarations.push(DependencyDeclaration {
        owner: owner.clone(),
        package: PackageIdentity::new(
            eco.clone(),
            name,
            None,
            classify_conda_channel_source(channel),
        ),
        requirement,
        scope,
        platform,
        features: Vec::new(),
        alias_of: None,
        evidence: ev.clone(),
    });
}

#[allow(clippy::too_many_arguments)]
fn push_conda_component(
    inventory: &mut DependencyInventory,
    owner: &ComponentId,
    eco: &EcosystemId,
    name: &str,
    version: &str,
    source: PackageSource,
    checksum: Option<String>,
    direct: bool,
    scope: DependencyScope,
    ev: &EvidenceId,
) {
    let comp_id = ComponentId::new(format!("{}:{name}@{version}", eco.as_str()));
    inventory.components.push(ResolvedComponent {
        id: comp_id.clone(),
        package: PackageIdentity::new(eco.clone(), name, Some(version.to_string()), source),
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
            scope,
        });
    }
}

/// Extracts a Conda/Pixi package name and version from a conda artifact URL
/// such as `https://conda.anaconda.org/conda-forge/linux-64/python-3.11.8-hab00c5b_0_cpython.conda`.
fn parse_conda_artifact_url(url: &str) -> Option<(String, String)> {
    let file = url.rsplit('/').next()?;
    let stem = file
        .strip_suffix(".conda")
        .or_else(|| file.strip_suffix(".tar.bz2"))?;
    let mut parts = stem.rsplitn(3, '-');
    let _build = parts.next()?;
    let version = parts.next()?;
    let name = parts.next()?;
    if name.is_empty() || version.is_empty() {
        return None;
    }
    Some((name.to_string(), version.to_string()))
}

/// Extracts a PyPI package name and version from a wheel/sdist URL or filename.
fn parse_pypi_artifact_url(url: &str) -> Option<(String, String)> {
    let file = url.rsplit('/').next()?.split('#').next()?;
    if let Some(stem) = file.strip_suffix(".whl") {
        let mut parts = stem.split('-');
        let name = parts.next()?;
        let version = parts.next()?;
        if !name.is_empty() && !version.is_empty() {
            return Some((name.replace('_', "-"), version.to_string()));
        }
    }
    let stem = file
        .strip_suffix(".tar.gz")
        .or_else(|| file.strip_suffix(".zip"))?;
    let (name, version) = stem.rsplit_once('-')?;
    if name.is_empty() || version.is_empty() {
        return None;
    }
    Some((name.replace('_', "-"), version.to_string()))
}

fn extract_conda_lock_yaml(
    path: &Path,
    owner: &ComponentId,
    direct_names: &BTreeSet<String>,
    evidence: &mut EvidenceStore,
    inventory: &mut DependencyInventory,
) -> Result<bool, String> {
    let raw =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let doc: serde_yaml_ng::Value = match serde_yaml_ng::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            inventory.diagnostics.push(ExtractionDiagnostic {
                rule_id: "manifest.invalid".to_string(),
                path: Some(path.to_path_buf()),
                message: format!("invalid conda-lock file: {e}"),
                is_error: true,
            });
            return Ok(false);
        }
    };
    let Some(packages) = doc.get("package").and_then(|v| v.as_sequence()) else {
        return Ok(false);
    };
    let ev = evidence.add(
        EvidenceKind::Lockfile {
            path: path.to_path_buf(),
            format_version: doc
                .get("version")
                .and_then(|v| v.as_u64())
                .map(|v| v.to_string()),
        },
        None,
    );

    let conda_eco = EcosystemId::new(EcosystemId::CONDA);
    let pypi_eco = EcosystemId::new(EcosystemId::PYPI);
    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();

    for pkg in packages {
        let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(version) = pkg.get("version").and_then(|v| v.as_str()) else {
            continue;
        };
        let manager = pkg
            .get("manager")
            .and_then(|v| v.as_str())
            .unwrap_or("conda");
        let is_pypi = manager.eq_ignore_ascii_case("pip") || manager.eq_ignore_ascii_case("pypi");
        let eco = if is_pypi { &pypi_eco } else { &conda_eco };
        let key = (
            eco.as_str().to_string(),
            name.to_ascii_lowercase(),
            version.to_string(),
        );
        if !seen.insert(key) {
            continue;
        }
        let url_str = pkg.get("url").and_then(|v| v.as_str());
        let source = if is_pypi {
            classify_pypi_index_url(url_str)
        } else {
            classify_conda_channel_source(url_str)
        };
        let checksum = pkg.get("hash").and_then(|h| {
            h.get("sha256")
                .and_then(|v| v.as_str())
                .map(|s| format!("sha256:{s}"))
                .or_else(|| {
                    h.get("md5")
                        .and_then(|v| v.as_str())
                        .map(|s| format!("md5:{s}"))
                })
        });
        let scope = match pkg.get("category").and_then(|v| v.as_str()) {
            Some("dev") => DependencyScope::Dev,
            Some("optional") => DependencyScope::Optional,
            _ => DependencyScope::Runtime,
        };
        let direct = direct_names.contains(&name.to_ascii_lowercase())
            || pkg.get("optional").and_then(|v| v.as_bool()) == Some(false)
                && direct_names.is_empty();
        if is_pypi && !inventory.ecosystems.contains(&pypi_eco) {
            inventory.ecosystems.push(pypi_eco.clone());
        }
        push_conda_component(
            inventory, owner, eco, name, version, source, checksum, direct, scope, &ev,
        );
    }

    Ok(!seen.is_empty())
}

pub struct CondaExtractor;

impl InventoryExtractor for CondaExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "conda-native",
            name: "Conda (environment.yml, conda-lock.yml)",
            ecosystems: &["conda"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if CONDA_LOCK_FILES.iter().any(|f| project.entries.contains(f)) {
            SupportLevel::Full
        } else if CONDA_ENV_FILES.iter().any(|f| project.entries.contains(f)) {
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
        let conda_eco = EcosystemId::new(EcosystemId::CONDA);
        let pypi_eco = EcosystemId::new(EcosystemId::PYPI);
        let owner = ComponentId::new(format!("conda:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![conda_eco.clone()],
            ..Default::default()
        };
        let mut direct_names: BTreeSet<String> = BTreeSet::new();

        for file in CONDA_ENV_FILES {
            let path = project.root.join(file);
            if !path.is_file() {
                continue;
            }
            let raw =
                fs::read_to_string(&path).map_err(|e| format!("failed to read {file}: {e}"))?;
            let doc: serde_yaml_ng::Value = match serde_yaml_ng::from_str(&raw) {
                Ok(v) => v,
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(path),
                        message: format!("invalid {file}: {e}"),
                        is_error: true,
                    });
                    continue;
                }
            };
            let ev = evidence.add(EvidenceKind::Manifest { path }, None);
            let default_channel = doc
                .get("channels")
                .and_then(|v| v.as_sequence())
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str());
            if let Some(deps) = doc.get("dependencies").and_then(|v| v.as_sequence()) {
                for entry in deps {
                    if let Some(spec) = entry.as_str() {
                        if let Some((ch, name, req)) = parse_conda_spec(spec) {
                            direct_names.insert(name.to_ascii_lowercase());
                            push_conda_declaration(
                                &mut inventory,
                                &owner,
                                &conda_eco,
                                &name,
                                req,
                                ch.as_deref().or(default_channel),
                                DependencyScope::Runtime,
                                None,
                                &ev,
                            );
                        }
                    } else if let Some(map) = entry.as_mapping()
                        && let Some(pip_list) = map
                            .get(serde_yaml_ng::Value::String("pip".to_string()))
                            .and_then(|v| v.as_sequence())
                    {
                        if !inventory.ecosystems.contains(&pypi_eco) {
                            inventory.ecosystems.push(pypi_eco.clone());
                        }
                        for pip_entry in pip_list.iter().filter_map(|v| v.as_str()) {
                            let trimmed = pip_entry.trim();
                            if trimmed.is_empty() || trimmed.starts_with('-') {
                                continue;
                            }
                            let mut end = trimmed.len();
                            for (i, ch) in trimmed.char_indices() {
                                if matches!(ch, '=' | '<' | '>' | '!' | '~' | '[' | ' ') {
                                    end = i;
                                    break;
                                }
                            }
                            let name = trimmed[..end].trim();
                            let req = trimmed[end..].trim();
                            if !name.is_empty() {
                                direct_names.insert(name.to_ascii_lowercase());
                                inventory.declarations.push(DependencyDeclaration {
                                    owner: owner.clone(),
                                    package: PackageIdentity::new(
                                        pypi_eco.clone(),
                                        name,
                                        None,
                                        PackageSource::Unknown,
                                    ),
                                    requirement: if req.is_empty() {
                                        None
                                    } else {
                                        Some(req.to_string())
                                    },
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
            }
        }

        for lock_file in CONDA_LOCK_FILES {
            let lock_path = project.root.join(lock_file);
            if lock_path.is_file()
                && extract_conda_lock_yaml(
                    &lock_path,
                    &owner,
                    &direct_names,
                    evidence,
                    &mut inventory,
                )?
            {
                inventory.completeness = InventoryCompleteness::Resolved;
                break;
            }
        }

        Ok(inventory)
    }
}

pub struct PixiExtractor;

impl InventoryExtractor for PixiExtractor {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: "pixi-native",
            name: "Pixi (pixi.toml, pixi.lock)",
            ecosystems: &["conda", "pypi"],
        }
    }

    fn supports(&self, project: &ProjectContext) -> SupportLevel {
        if project.entries.contains("pixi.lock") {
            SupportLevel::Full
        } else if project.entries.contains("pixi.toml") {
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
        let conda_eco = EcosystemId::new(EcosystemId::CONDA);
        let pypi_eco = EcosystemId::new(EcosystemId::PYPI);
        let owner = ComponentId::new(format!("pixi:workspace:{}", project.name));
        let mut inventory = DependencyInventory {
            completeness: InventoryCompleteness::Declared,
            ecosystems: vec![conda_eco.clone()],
            ..Default::default()
        };
        let mut direct_conda: BTreeSet<String> = BTreeSet::new();
        let mut direct_pypi: BTreeSet<String> = BTreeSet::new();

        // 1. pixi.toml
        let manifest_path = project.root.join("pixi.toml");
        if manifest_path.is_file() {
            let raw = fs::read_to_string(&manifest_path)
                .map_err(|e| format!("failed to read pixi.toml: {e}"))?;
            match toml::from_str::<toml::Value>(&raw) {
                Ok(doc) => {
                    let ev = evidence.add(
                        EvidenceKind::Manifest {
                            path: manifest_path.clone(),
                        },
                        None,
                    );
                    let default_channel = doc
                        .get("project")
                        .or_else(|| doc.get("workspace"))
                        .and_then(|p| p.get("channels"))
                        .and_then(|v| v.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|v| v.as_str());

                    extract_pixi_dep_table(
                        doc.get("dependencies").and_then(|v| v.as_table()),
                        &owner,
                        &conda_eco,
                        default_channel,
                        DependencyScope::Runtime,
                        None,
                        &ev,
                        &mut direct_conda,
                        &mut inventory,
                    );
                    extract_pixi_pypi_table(
                        doc.get("pypi-dependencies").and_then(|v| v.as_table()),
                        &owner,
                        &pypi_eco,
                        DependencyScope::Runtime,
                        None,
                        &ev,
                        &mut direct_pypi,
                        &mut inventory,
                    );

                    // Target-specific and feature-specific dependencies
                    if let Some(targets) = doc.get("target").and_then(|v| v.as_table()) {
                        for (plat, tbl) in targets {
                            extract_pixi_dep_table(
                                tbl.get("dependencies").and_then(|v| v.as_table()),
                                &owner,
                                &conda_eco,
                                default_channel,
                                DependencyScope::Runtime,
                                Some(plat.clone()),
                                &ev,
                                &mut direct_conda,
                                &mut inventory,
                            );
                            extract_pixi_pypi_table(
                                tbl.get("pypi-dependencies").and_then(|v| v.as_table()),
                                &owner,
                                &pypi_eco,
                                DependencyScope::Runtime,
                                Some(plat.clone()),
                                &ev,
                                &mut direct_pypi,
                                &mut inventory,
                            );
                        }
                    }
                    if let Some(features) = doc.get("feature").and_then(|v| v.as_table()) {
                        for (_feat, tbl) in features {
                            extract_pixi_dep_table(
                                tbl.get("dependencies").and_then(|v| v.as_table()),
                                &owner,
                                &conda_eco,
                                default_channel,
                                DependencyScope::Optional,
                                None,
                                &ev,
                                &mut direct_conda,
                                &mut inventory,
                            );
                            extract_pixi_pypi_table(
                                tbl.get("pypi-dependencies").and_then(|v| v.as_table()),
                                &owner,
                                &pypi_eco,
                                DependencyScope::Optional,
                                None,
                                &ev,
                                &mut direct_pypi,
                                &mut inventory,
                            );
                        }
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(manifest_path),
                        message: format!("invalid pixi.toml: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        // 2. pixi.lock (v5/v6 YAML format with `packages:` list of conda/pypi URLs)
        let lock_path = project.root.join("pixi.lock");
        if lock_path.is_file() {
            let raw = fs::read_to_string(&lock_path)
                .map_err(|e| format!("failed to read pixi.lock: {e}"))?;
            match serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&raw) {
                Ok(doc) => {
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
                    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();

                    // pixi.lock v6+: `packages: [{ conda: url, sha256: ... } | { pypi: url, ... }]`
                    if let Some(packages) = doc.get("packages").and_then(|v| v.as_sequence()) {
                        for pkg in packages {
                            let checksum = pkg
                                .get("sha256")
                                .and_then(|v| v.as_str())
                                .map(|s| format!("sha256:{s}"))
                                .or_else(|| {
                                    pkg.get("md5")
                                        .and_then(|v| v.as_str())
                                        .map(|s| format!("md5:{s}"))
                                });
                            if let Some(conda_url) = pkg.get("conda").and_then(|v| v.as_str())
                                && let Some((name, ver)) = parse_conda_artifact_url(conda_url)
                            {
                                let key =
                                    ("conda".to_string(), name.to_ascii_lowercase(), ver.clone());
                                if seen.insert(key) {
                                    let direct = direct_conda.contains(&name.to_ascii_lowercase());
                                    push_conda_component(
                                        &mut inventory,
                                        &owner,
                                        &conda_eco,
                                        &name,
                                        &ver,
                                        classify_conda_channel_source(Some(conda_url)),
                                        checksum,
                                        direct,
                                        DependencyScope::Runtime,
                                        &ev,
                                    );
                                }
                            } else if let Some(pypi_url) = pkg.get("pypi").and_then(|v| v.as_str())
                                && let Some((name, ver)) = parse_pypi_artifact_url(pypi_url)
                            {
                                if !inventory.ecosystems.contains(&pypi_eco) {
                                    inventory.ecosystems.push(pypi_eco.clone());
                                }
                                let key =
                                    ("pypi".to_string(), name.to_ascii_lowercase(), ver.clone());
                                if seen.insert(key) {
                                    let direct = direct_pypi.contains(&name.to_ascii_lowercase());
                                    push_conda_component(
                                        &mut inventory,
                                        &owner,
                                        &pypi_eco,
                                        &name,
                                        &ver,
                                        classify_pypi_index_url(Some(pypi_url)),
                                        checksum,
                                        direct,
                                        DependencyScope::Runtime,
                                        &ev,
                                    );
                                }
                            }
                        }
                    }

                    // Legacy conda-lock-style `package:` sequence fallback
                    if seen.is_empty() && doc.get("package").and_then(|v| v.as_sequence()).is_some()
                    {
                        let mut merged_direct = direct_conda.clone();
                        merged_direct.extend(direct_pypi.iter().cloned());
                        if extract_conda_lock_yaml(
                            &project.root.join("pixi.lock"),
                            &owner,
                            &merged_direct,
                            evidence,
                            &mut inventory,
                        )? {
                            inventory.completeness = InventoryCompleteness::Resolved;
                        }
                    } else if !seen.is_empty() {
                        inventory.completeness = InventoryCompleteness::Resolved;
                    }
                }
                Err(e) => {
                    inventory.diagnostics.push(ExtractionDiagnostic {
                        rule_id: "manifest.invalid".to_string(),
                        path: Some(lock_path),
                        message: format!("invalid pixi.lock: {e}"),
                        is_error: true,
                    });
                }
            }
        }

        Ok(inventory)
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_pixi_dep_table(
    table: Option<&toml::map::Map<String, toml::Value>>,
    owner: &ComponentId,
    eco: &EcosystemId,
    default_channel: Option<&str>,
    scope: DependencyScope,
    platform: Option<String>,
    ev: &EvidenceId,
    direct_names: &mut BTreeSet<String>,
    inventory: &mut DependencyInventory,
) {
    let Some(table) = table else {
        return;
    };
    for (name, val) in table {
        let (req, channel) = match val {
            toml::Value::String(s) => (Some(s.clone()), default_channel),
            toml::Value::Table(t) => (
                t.get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                t.get("channel")
                    .and_then(|v| v.as_str())
                    .or(default_channel),
            ),
            _ => (None, default_channel),
        };
        direct_names.insert(name.to_ascii_lowercase());
        push_conda_declaration(
            inventory,
            owner,
            eco,
            name,
            req.filter(|s| s != "*"),
            channel,
            scope,
            platform.clone(),
            ev,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_pixi_pypi_table(
    table: Option<&toml::map::Map<String, toml::Value>>,
    owner: &ComponentId,
    pypi_eco: &EcosystemId,
    scope: DependencyScope,
    platform: Option<String>,
    ev: &EvidenceId,
    direct_names: &mut BTreeSet<String>,
    inventory: &mut DependencyInventory,
) {
    let Some(table) = table else {
        return;
    };
    if !table.is_empty() && !inventory.ecosystems.contains(pypi_eco) {
        inventory.ecosystems.push(pypi_eco.clone());
    }
    for (name, val) in table {
        let (req, source) = match val {
            toml::Value::String(s) => (Some(s.clone()), PackageSource::Unknown),
            toml::Value::Table(t) => {
                let req = t
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let src = if let Some(git) = t.get("git").and_then(|v| v.as_str()) {
                    PackageSource::Git(crate::inspection::inventory::GitSource {
                        url: git.to_string(),
                        reference: t
                            .get("tag")
                            .or_else(|| t.get("branch"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        revision: t.get("rev").and_then(|v| v.as_str()).map(str::to_string),
                    })
                } else if let Some(p) = t.get("path").and_then(|v| v.as_str()) {
                    PackageSource::LocalPath {
                        path: std::path::PathBuf::from(p),
                    }
                } else if let Some(idx) = t.get("index").and_then(|v| v.as_str()) {
                    classify_pypi_index_url(Some(idx))
                } else {
                    PackageSource::Unknown
                };
                (req, src)
            }
            _ => (None, PackageSource::Unknown),
        };
        direct_names.insert(name.to_ascii_lowercase().replace(['_', '.'], "-"));
        inventory.declarations.push(DependencyDeclaration {
            owner: owner.clone(),
            package: PackageIdentity::new(pypi_eco.clone(), name, None, source),
            requirement: req.filter(|s| s != "*"),
            scope,
            platform: platform.clone(),
            features: Vec::new(),
            alias_of: None,
            evidence: ev.clone(),
        });
    }
}
