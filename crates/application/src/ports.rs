//! Ports: what the application needs from the outside world. Infrastructure implements
//! them; the application never names a database or a path.

use domain::generation::Candidate;
use domain::manifest::Asset;
use domain::stage::Stage;
use domain::versioning::Snapshot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;

#[derive(thiserror::Error, Debug)]
pub enum PortError {
    #[error("storage failure: {0}")]
    Storage(String),
    #[error("{0} not found")]
    NotFound(String),
    #[error("rejected: {0}")]
    Rejected(String),
    /// A service outside the studio answered with an error or not at all. The text is
    /// meant for the person at the screen ("this model is out of quota").
    #[error("{0}")]
    Provider(String),
}

pub type PortResult<T> = Result<T, PortError>;

#[derive(Clone, Debug)]
pub struct StoredAsset {
    pub asset: Asset,
    pub deleted_at: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StoredStage {
    pub stage: Stage,
    pub deleted_at: Option<String>,
}

/// One row of the audit trail: who (correlation id) did what to which entity.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AuditEntry {
    pub id: String,
    pub at: String,
    pub correlation_id: String,
    pub action: String,
    pub entity_type: String,
    pub entity_id: String,
    pub detail: serde_json::Value,
}

/// A single write. `Store::commit` applies a list of these in one transaction, so a
/// use case either lands completely (asset, snapshot and audit row together) or not at all.
// A change list lives for exactly one commit, so the size gap between variants costs
// nothing worth a Box on every manifest write.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Change {
    PutAsset(Asset),
    SetAssetDeleted {
        id: String,
        deleted_at: Option<String>,
    },
    PutSnapshot(Snapshot),
    PutCandidate(Candidate),
    PutStage(Stage),
    SetStageDeleted {
        id: String,
        deleted_at: Option<String>,
    },
    Audit(AuditEntry),
}

pub trait Store: Send + Sync + 'static {
    fn assets(&self) -> impl Future<Output = PortResult<Vec<StoredAsset>>> + Send;
    fn asset(&self, id: &str) -> impl Future<Output = PortResult<Option<StoredAsset>>> + Send;
    /// Newest first.
    fn snapshots(&self, asset_id: &str) -> impl Future<Output = PortResult<Vec<Snapshot>>> + Send;
    /// Newest first; all candidates when `asset_id` is `None`.
    fn candidates(
        &self,
        asset_id: Option<&str>,
    ) -> impl Future<Output = PortResult<Vec<Candidate>>> + Send;
    fn candidate(&self, id: &str) -> impl Future<Output = PortResult<Option<Candidate>>> + Send;
    fn stages(&self) -> impl Future<Output = PortResult<Vec<StoredStage>>> + Send;
    fn stage(&self, id: &str) -> impl Future<Output = PortResult<Option<StoredStage>>> + Send;
    /// Newest first.
    fn audit(&self, limit: u32) -> impl Future<Output = PortResult<Vec<AuditEntry>>> + Send;
    /// Applies every change atomically.
    fn commit(&self, changes: Vec<Change>) -> impl Future<Output = PortResult<()>> + Send;
    fn ping(&self) -> impl Future<Output = PortResult<()>> + Send;
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct PackageInfo {
    /// `exports/<dir>` or `imports/<dir>`; the only form `read_package` accepts.
    pub name: String,
    pub path: String,
}

/// Media and package storage. Media is content-addressed and write-once.
pub trait Files: Send + Sync + 'static {
    fn put_media(
        &self,
        file_name: &str,
        bytes: &[u8],
    ) -> impl Future<Output = PortResult<()>> + Send;
    fn media(&self, file_name: &str) -> impl Future<Output = PortResult<Option<Vec<u8>>>> + Send;
    fn has_media(&self, file_name: &str) -> impl Future<Output = PortResult<bool>> + Send;
    /// Writes a package directory atomically and returns its path.
    fn write_package(
        &self,
        dir_name: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> impl Future<Output = PortResult<String>> + Send;
    /// Reads a package without ever modifying it.
    fn read_package(
        &self,
        name: &str,
    ) -> impl Future<Output = PortResult<BTreeMap<String, Vec<u8>>>> + Send;
    fn packages(&self) -> impl Future<Output = PortResult<Vec<PackageInfo>>> + Send;
}

/// A language model: one prompt in, one answer out. The studio decides what to ask and
/// checks what comes back; which service answers is infrastructure's business.
pub trait TextModel: Send + Sync {
    /// The model's name, recorded as the author of what it writes.
    fn name(&self) -> &str;
    fn complete(&self, prompt: &str) -> impl Future<Output = PortResult<String>> + Send;
}
