//! Evidence records linking observations and findings to verifiable sources.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Opaque identifier referencing an [`Evidence`] record within an inspection report.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EvidenceId(pub String);

impl EvidenceId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// Freshness state of a remotely fetched record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Freshness {
    Live,
    Cached,
    Stale,
    Offline,
}

/// Category of source backing an evidence record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum EvidenceKind {
    Manifest {
        path: PathBuf,
    },
    Lockfile {
        path: PathBuf,
        #[serde(skip_serializing_if = "Option::is_none")]
        format_version: Option<String>,
    },
    ToolchainFile {
        path: PathBuf,
    },
    ConfigFile {
        path: PathBuf,
    },
    VcsState {
        vcs: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        revision: Option<String>,
    },
    Remote {
        provider: String,
        freshness: Freshness,
        #[serde(skip_serializing_if = "Option::is_none")]
        fetched_at: Option<DateTime<Utc>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    Sbom {
        path: PathBuf,
        format: String,
    },
    ExternalTool {
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
}

/// A single provenance record attached to observations, components, and findings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub id: EvidenceId,
    #[serde(flatten)]
    pub kind: EvidenceKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Append-only collector for evidence records during an inspection run.
#[derive(Debug, Default, Clone)]
pub struct EvidenceStore {
    records: Vec<Evidence>,
}

impl EvidenceStore {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    pub fn add(&mut self, kind: EvidenceKind, detail: Option<String>) -> EvidenceId {
        let id = EvidenceId(format!("ev-{}", self.records.len() + 1));
        self.records.push(Evidence {
            id: id.clone(),
            kind,
            detail,
        });
        id
    }

    pub fn get(&self, id: &EvidenceId) -> Option<&Evidence> {
        self.records.iter().find(|e| &e.id == id)
    }

    pub fn into_vec(self) -> Vec<Evidence> {
        self.records
    }

    pub fn as_slice(&self) -> &[Evidence] {
        &self.records
    }
}
