//! Local-first, ecosystem-agnostic project health and development intelligence.
//!
//! Separates factual observations from configurable health policies, normalizes
//! dependency inventories with PURLs and graph provenance, enforces strict privacy
//! and offline-by-default boundaries, and supports portfolio-wide deduplicated inspection.

pub mod adapters;
pub mod cache;
pub mod context;
pub mod engine;
pub mod evidence;
pub mod inventory;
pub mod model;
pub mod policy;
pub mod portfolio;
pub mod providers;
pub mod toolchains;
pub mod transport;
pub mod versioning;

#[cfg(feature = "network")]
pub use cache::SqliteCache;
pub use cache::{CacheEntry, CacheKey, InMemoryCache, IntelligenceCache};
pub use context::{EcosystemId, ProjectContext, ProjectSelector};
pub use engine::{InspectionOptions, InspectionOutput, inspect_project_health};
pub use evidence::{Evidence, EvidenceId, EvidenceKind, EvidenceStore, Freshness};
pub use inventory::{
    ComponentId, ComponentKind, DependencyDeclaration, DependencyEdge, DependencyInventory,
    DependencyScope, EcosystemCapabilities, ExtractorDescriptor, GitSource, InventoryCompleteness,
    InventoryExtractor, PackageIdentity, PackageSource, PackageUrl, RegistryIdentity,
    ResolvedComponent, SupportLevel, builtin_extractors, extract_project_inventory,
};
pub use model::{
    CheckCategory, CoverageReport, DiagnosticSubject, ExecutionStatus, ExitCodePolicy, Finding,
    INSPECTION_SCHEMA_VERSION, InspectionReport, NetworkMode, Observation, PlannedOperation,
    ProjectRef, ProviderStatus, ReportSummary, Severity, SnapshotMeta,
};
pub use policy::{
    CacheConfig, CustomCheckAdapter, CustomCheckConfig, CustomCheckWhen, FindingException,
    HealthConfig, LicenseEvaluation, LicensePolicy, NetworkLimitsConfig, PolicyEngine,
    ProjectHealthConfig, ProviderConfig, RuleAction,
};
pub use portfolio::{
    DeduplicationStats, PortfolioOutput, PortfolioReport, PortfolioSummary, inspect_portfolio,
};
pub use providers::ProviderCapability;
pub use providers::forge::{CiStatus, CiSubject, ForgeCiReport, ForgeKind, ForgeRepoRef};
pub use providers::osv::{AdvisorySeverity, NormalizedAdvisory};
pub use toolchains::{
    ToolchainEntry, ToolchainStatus, evaluate_toolchain_compat, extract_toolchain_requirements,
    probe_toolchains,
};
#[cfg(feature = "network")]
pub use transport::UreqTransport;
pub use transport::{
    HttpMethod, HttpRequest, HttpResponse, HttpTransport, NoopTransport, TransportError,
    redact_url, validate_remote_url,
};
pub use versioning::{UpdateCandidate, analyze_updates, compare_versions, satisfies_requirement};
