//! Toolchain declaration extraction, opt-in host probing, and compatibility checking.
//!
//! Static extraction never invokes external binaries or version manager shims.
//! Probing (`<tool> --version`) is strictly opt-in (`allow_probes = true`).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crate::inspection::context::{EcosystemId, ProjectContext};
use crate::inspection::evidence::{EvidenceId, EvidenceKind, EvidenceStore};
use crate::inspection::versioning::satisfies_requirement;

/// Compatibility status of a required toolchain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolchainStatus {
    Compatible,
    Mismatch,
    Missing,
    Unprobed,
    Unknown,
}

/// A declared toolchain requirement and optional host probe / lifecycle result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolchainEntry {
    pub tool: String,
    pub required: String,
    pub source_file: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    pub status: ToolchainStatus,
    #[serde(default)]
    pub is_eol: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eol_date: Option<String>,
    pub evidence: EvidenceId,
}

/// Statically extracts declared toolchain requirements from recognized project files.
///
/// Performs zero subprocess invocations.
pub fn extract_toolchain_requirements(
    project: &ProjectContext,
    evidence: &mut EvidenceStore,
) -> Vec<ToolchainEntry> {
    let mut entries = Vec::new();
    let root = &project.root;

    // 1. Rust: rust-toolchain.toml, rust-toolchain, Cargo.toml (rust-version)
    if project.entries.contains("rust-toolchain.toml") {
        let path = root.join("rust-toolchain.toml");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
            && let Some(channel) = doc
                .get("toolchain")
                .and_then(|t| t.get("channel"))
                .and_then(|v| v.as_str())
        {
            let ev = evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
            entries.push(ToolchainEntry {
                tool: "rust".to_string(),
                required: channel.to_string(),
                source_file: path,
                selected: None,
                status: ToolchainStatus::Unprobed,
                is_eol: None,
                eol_date: None,
                evidence: ev,
            });
        }
    } else if project.entries.contains("rust-toolchain") {
        let path = root.join("rust-toolchain");
        if let Ok(raw) = fs::read_to_string(&path) {
            let channel = raw.trim();
            if !channel.is_empty() {
                let ev = evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "rust".to_string(),
                    required: channel.to_string(),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    } else if project.entries.contains("Cargo.toml") {
        let path = root.join("Cargo.toml");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
        {
            let msrv = doc
                .get("package")
                .and_then(|p| p.get("rust-version"))
                .or_else(|| {
                    doc.get("workspace")
                        .and_then(|w| w.get("package"))
                        .and_then(|p| p.get("rust-version"))
                })
                .and_then(|v| v.as_str());
            if let Some(ver) = msrv {
                let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "rust".to_string(),
                    required: format!(">={ver}"),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    }

    // 2. Node.js: .nvmrc, .node-version, package.json engines.node
    for fname in [".nvmrc", ".node-version"] {
        if project.entries.contains(fname) {
            let path = root.join(fname);
            if let Ok(raw) = fs::read_to_string(&path) {
                let ver = raw.trim().trim_start_matches('v');
                if !ver.is_empty() {
                    let ev = evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
                    entries.push(ToolchainEntry {
                        tool: "node".to_string(),
                        required: ver.to_string(),
                        source_file: path,
                        selected: None,
                        status: ToolchainStatus::Unprobed,
                        is_eol: None,
                        eol_date: None,
                        evidence: ev,
                    });
                    break;
                }
            }
        }
    }
    if project.entries.contains("package.json") {
        let path = root.join("package.json");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw)
        {
            if let Some(node_req) = doc
                .get("engines")
                .and_then(|e| e.get("node"))
                .and_then(|v| v.as_str())
                && !entries.iter().any(|e| e.tool == "node")
            {
                let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "node".to_string(),
                    required: node_req.to_string(),
                    source_file: path.clone(),
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
            if let Some(pm) = doc.get("packageManager").and_then(|v| v.as_str())
                && let Some((pm_name, pm_ver)) = pm.split_once('@')
            {
                let clean_ver = pm_ver.split('+').next().unwrap_or(pm_ver);
                let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: pm_name.to_string(),
                    required: clean_ver.to_string(),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    }

    // 3. Python: .python-version, pyproject.toml requires-python
    if project.entries.contains(".python-version") {
        let path = root.join(".python-version");
        if let Ok(raw) = fs::read_to_string(&path) {
            let ver = raw.lines().next().unwrap_or("").trim();
            if !ver.is_empty() {
                let ev = evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "python".to_string(),
                    required: ver.to_string(),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    } else if project.entries.contains("pyproject.toml") {
        let path = root.join("pyproject.toml");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
            && let Some(req) = doc
                .get("project")
                .and_then(|p| p.get("requires-python"))
                .and_then(|v| v.as_str())
        {
            let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);
            entries.push(ToolchainEntry {
                tool: "python".to_string(),
                required: req.to_string(),
                source_file: path,
                selected: None,
                status: ToolchainStatus::Unprobed,
                is_eol: None,
                eol_date: None,
                evidence: ev,
            });
        }
    }

    // 4. Go: go.mod `go` / `toolchain` directives
    if project.entries.contains("go.mod") {
        let path = root.join("go.mod");
        if let Ok(raw) = fs::read_to_string(&path) {
            let mut go_ver = None;
            for line in raw.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("toolchain ") {
                    go_ver = Some(rest.trim().trim_start_matches("go").to_string());
                    break;
                }
                if let Some(rest) = t.strip_prefix("go ") {
                    go_ver = Some(rest.trim().to_string());
                }
            }
            if let Some(ver) = go_ver {
                let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "go".to_string(),
                    required: format!(">={ver}"),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    }

    // 5. Swift: Package.swift `// swift-tools-version:X.Y`
    if project.entries.contains("Package.swift") {
        let path = root.join("Package.swift");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Some(first) = raw.lines().next()
            && let Some(idx) = first.find("swift-tools-version:")
        {
            let ver = first[idx + "swift-tools-version:".len()..].trim();
            if !ver.is_empty() {
                let ev = evidence.add(EvidenceKind::Manifest { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "swift".to_string(),
                    required: format!(">={ver}"),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    }

    // 6. .NET: global.json
    if project.entries.contains("global.json") {
        let path = root.join("global.json");
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw)
            && let Some(ver) = doc
                .get("sdk")
                .and_then(|s| s.get("version"))
                .and_then(|v| v.as_str())
        {
            let ev = evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
            entries.push(ToolchainEntry {
                tool: "dotnet".to_string(),
                required: ver.to_string(),
                source_file: path,
                selected: None,
                status: ToolchainStatus::Unprobed,
                is_eol: None,
                eol_date: None,
                evidence: ev,
            });
        }
    }

    // 7. Ruby: .ruby-version
    if project.entries.contains(".ruby-version") {
        let path = root.join(".ruby-version");
        if let Ok(raw) = fs::read_to_string(&path) {
            let ver = raw.trim().trim_start_matches("ruby-");
            if !ver.is_empty() {
                let ev = evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
                entries.push(ToolchainEntry {
                    tool: "ruby".to_string(),
                    required: ver.to_string(),
                    source_file: path,
                    selected: None,
                    status: ToolchainStatus::Unprobed,
                    is_eol: None,
                    eol_date: None,
                    evidence: ev,
                });
            }
        }
    }

    // 8. Generic: .tool-versions (asdf) and mise.toml / .mise.toml
    if project.entries.contains(".tool-versions") {
        let path = root.join(".tool-versions");
        if let Ok(raw) = fs::read_to_string(&path) {
            for line in raw.lines() {
                let t = line.split('#').next().unwrap_or("").trim();
                let mut parts = t.split_whitespace();
                if let (Some(tool), Some(ver)) = (parts.next(), parts.next()) {
                    let norm_tool = normalize_tool_name(tool);
                    if !entries.iter().any(|e| e.tool == norm_tool) {
                        let ev =
                            evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
                        entries.push(ToolchainEntry {
                            tool: norm_tool,
                            required: ver.to_string(),
                            source_file: path.clone(),
                            selected: None,
                            status: ToolchainStatus::Unprobed,
                            is_eol: None,
                            eol_date: None,
                            evidence: ev,
                        });
                    }
                }
            }
        }
    }

    for mise_file in ["mise.toml", ".mise.toml"] {
        if project.entries.contains(mise_file) {
            let path = root.join(mise_file);
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
                && let Some(tools) = doc.get("tools").and_then(|t| t.as_table())
            {
                for (tool, val) in tools {
                    let norm_tool = normalize_tool_name(tool);
                    if let Some(ver) = val.as_str()
                        && !entries.iter().any(|e| e.tool == norm_tool)
                    {
                        let ev =
                            evidence.add(EvidenceKind::ToolchainFile { path: path.clone() }, None);
                        entries.push(ToolchainEntry {
                            tool: norm_tool,
                            required: ver.to_string(),
                            source_file: path.clone(),
                            selected: None,
                            status: ToolchainStatus::Unprobed,
                            is_eol: None,
                            eol_date: None,
                            evidence: ev,
                        });
                    }
                }
            }
        }
    }

    entries
}

/// Probes host executables for each declared toolchain (ONLY call when explicitly permitted).
pub fn probe_toolchains(entries: &mut [ToolchainEntry], project_root: &std::path::Path) {
    for entry in entries.iter_mut() {
        let (bin, args): (&str, &[&str]) = match entry.tool.as_str() {
            "rust" => ("rustc", &["--version"]),
            "node" => ("node", &["--version"]),
            "python" => ("python3", &["--version"]),
            "go" => ("go", &["version"]),
            "swift" => ("swift", &["--version"]),
            "dotnet" => ("dotnet", &["--version"]),
            "ruby" => ("ruby", &["--version"]),
            other => (other, &["--version"]),
        };

        let output = Command::new(bin).args(args).current_dir(project_root).output();
        match output {
            Ok(out) if out.status.success() => {
                let text = format!(
                    "{} {}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                if let Some(ver) = extract_version_token(&text) {
                    entry.status = evaluate_toolchain_compat(&entry.tool, &entry.required, &ver);
                    entry.selected = Some(ver);
                } else {
                    entry.status = ToolchainStatus::Unknown;
                }
            }
            Ok(_) => {
                entry.status = ToolchainStatus::Missing;
            }
            Err(_) => {
                entry.status = ToolchainStatus::Missing;
            }
        }
    }
}

/// Checks whether `selected` satisfies `required` for `tool`.
pub fn evaluate_toolchain_compat(tool: &str, required: &str, selected: &str) -> ToolchainStatus {
    let req = required.trim();
    if req.eq_ignore_ascii_case("any")
        || req.eq_ignore_ascii_case("stable")
        || req.eq_ignore_ascii_case("nightly")
        || req.eq_ignore_ascii_case("beta")
        || req.eq_ignore_ascii_case("latest")
    {
        return ToolchainStatus::Compatible;
    }

    let eco = match tool {
        "python" => EcosystemId::new(EcosystemId::PYPI),
        _ => EcosystemId::new(EcosystemId::CARGO),
    };

    // Normalize simple prefix pins like "22" or "22.x" or "3.11" or "1.85"
    let normalized_req = normalize_toolchain_req(req);
    let normalized_sel = pad_to_semver(selected);

    if satisfies_requirement(&eco, &normalized_sel, &normalized_req) {
        ToolchainStatus::Compatible
    } else {
        ToolchainStatus::Mismatch
    }
}

fn normalize_toolchain_req(req: &str) -> String {
    let r = req.trim().trim_start_matches('v');
    if r.starts_with(['>', '<', '=', '^', '~']) {
        // Pad bare 2-part versions like `>=1.85` -> `>=1.85.0` for semver compatibility
        let op_len = r
            .chars()
            .take_while(|c| matches!(c, '>' | '<' | '=' | '^' | '~'))
            .count();
        let (op, rest) = r.split_at(op_len);
        if rest.split('.').count() == 2 && !rest.contains(',') && !rest.contains(' ') {
            return format!("{op}{rest}.0");
        }
        return r.to_string();
    }
    if r.ends_with(".x") || r.ends_with(".*") {
        return r.replace(".x", ".*");
    }
    let dots = r.matches('.').count();
    if dots == 0 && r.chars().all(|c| c.is_ascii_digit()) {
        return format!("^{r}.0.0");
    }
    if dots == 1 && r.split('.').all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return format!("~{r}.0");
    }
    format!("^{r}")
}

fn pad_to_semver(ver: &str) -> String {
    let v = ver.trim().trim_start_matches('v');
    let dots = v.matches('.').count();
    if dots == 1 {
        format!("{v}.0")
    } else if dots == 0 {
        format!("{v}.0.0")
    } else {
        v.to_string()
    }
}

fn normalize_tool_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "nodejs" | "node.js" => "node".to_string(),
        "golang" => "go".to_string(),
        "python3" => "python".to_string(),
        other => other.to_string(),
    }
}

fn extract_version_token(output: &str) -> Option<String> {
    for tok in output.split_whitespace() {
        let cleaned = tok
            .trim_start_matches("go")
            .trim_start_matches('v')
            .trim_end_matches([',', ';', ')']);
        let mut parts = cleaned.split('.');
        let first = parts.next().unwrap_or("");
        let second = parts.next().unwrap_or("");
        if !first.is_empty()
            && !second.is_empty()
            && first.chars().all(|c| c.is_ascii_digit())
            && second.chars().take_while(|c| c.is_ascii_digit()).count() > 0
        {
            return Some(cleaned.to_string());
        }
    }
    None
}
