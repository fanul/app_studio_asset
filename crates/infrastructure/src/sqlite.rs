//! SQLite implementation of the `Store` port.

use application::ports::{
    AuditEntry, Change, PortError, PortResult, Store, StoredAsset, StoredStage,
};
use domain::generation::Candidate;
use domain::manifest::Asset;
use domain::stage::Stage;
use domain::versioning::Snapshot;
use serde::de::DeserializeOwned;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow};
use sqlx::{Row, SqlitePool};
use std::path::Path;

fn storage(error: impl std::fmt::Display) -> PortError {
    PortError::Storage(error.to_string())
}

fn decode<T: DeserializeOwned>(json: &str) -> PortResult<T> {
    serde_json::from_str(json).map_err(storage)
}

fn encode<T: serde::Serialize>(value: &T) -> PortResult<String> {
    serde_json::to_string(value).map_err(storage)
}

#[derive(Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    /// Opens (creating if needed) the database and applies pending migrations. Migrations
    /// are tracked, so running this on every start is safe.
    pub async fn open(path: &Path) -> PortResult<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(storage)?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(storage)?;
        tracing::info!(database = %path.display(), "database ready");
        Ok(Self { pool })
    }
}

fn stored_asset(row: &SqliteRow) -> PortResult<StoredAsset> {
    Ok(StoredAsset {
        asset: decode(row.try_get("manifest_json").map_err(storage)?)?,
        deleted_at: row.try_get("deleted_at").map_err(storage)?,
    })
}

fn stored_stage(row: &SqliteRow) -> PortResult<StoredStage> {
    Ok(StoredStage {
        stage: decode(row.try_get("manifest_json").map_err(storage)?)?,
        deleted_at: row.try_get("deleted_at").map_err(storage)?,
    })
}

fn json_column<T: DeserializeOwned>(row: &SqliteRow, column: &str) -> PortResult<T> {
    decode(row.try_get(column).map_err(storage)?)
}

impl Store for SqliteStore {
    async fn assets(&self) -> PortResult<Vec<StoredAsset>> {
        let rows = sqlx::query("SELECT manifest_json, deleted_at FROM assets")
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        rows.iter().map(stored_asset).collect()
    }

    async fn asset(&self, id: &str) -> PortResult<Option<StoredAsset>> {
        let row = sqlx::query("SELECT manifest_json, deleted_at FROM assets WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        row.as_ref().map(stored_asset).transpose()
    }

    async fn snapshots(&self, asset_id: &str) -> PortResult<Vec<Snapshot>> {
        let rows = sqlx::query("SELECT id, asset_id, version, reason, checksum, created_at, manifest_json FROM asset_snapshots WHERE asset_id = ? ORDER BY rowid DESC")
            .bind(asset_id)
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        rows.iter()
            .map(|row| {
                let manifest: Asset = json_column(row, "manifest_json")?;
                let reason: String = row.try_get("reason").map_err(storage)?;
                Ok(Snapshot {
                    id: row.try_get("id").map_err(storage)?,
                    asset_id: row.try_get("asset_id").map_err(storage)?,
                    version: row.try_get::<i64, _>("version").map_err(storage)? as u32,
                    reason: decode(&format!("\"{reason}\""))?,
                    checksum: row.try_get("checksum").map_err(storage)?,
                    created_at: row.try_get("created_at").map_err(storage)?,
                    manifest,
                })
            })
            .collect()
    }

    async fn candidates(&self, asset_id: Option<&str>) -> PortResult<Vec<Candidate>> {
        let query = match asset_id {
            Some(asset_id) => sqlx::query("SELECT candidate_json FROM candidates WHERE asset_id = ? ORDER BY rowid DESC LIMIT 60").bind(asset_id),
            None => sqlx::query("SELECT candidate_json FROM candidates ORDER BY rowid DESC LIMIT 60"),
        };
        let rows = query.fetch_all(&self.pool).await.map_err(storage)?;
        rows.iter()
            .map(|row| json_column(row, "candidate_json"))
            .collect()
    }

    async fn candidate(&self, id: &str) -> PortResult<Option<Candidate>> {
        let row = sqlx::query("SELECT candidate_json FROM candidates WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        row.as_ref()
            .map(|row| json_column(row, "candidate_json"))
            .transpose()
    }

    async fn stages(&self) -> PortResult<Vec<StoredStage>> {
        let rows = sqlx::query("SELECT manifest_json, deleted_at FROM stages")
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        rows.iter().map(stored_stage).collect()
    }

    async fn stage(&self, id: &str) -> PortResult<Option<StoredStage>> {
        let row = sqlx::query("SELECT manifest_json, deleted_at FROM stages WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        row.as_ref().map(stored_stage).transpose()
    }

    async fn audit(&self, limit: u32) -> PortResult<Vec<AuditEntry>> {
        let rows = sqlx::query("SELECT id, at, correlation_id, action, entity_type, entity_id, detail_json FROM audit_log ORDER BY rowid DESC LIMIT ?")
            .bind(limit as i64)
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        rows.iter()
            .map(|row| {
                Ok(AuditEntry {
                    id: row.try_get("id").map_err(storage)?,
                    at: row.try_get("at").map_err(storage)?,
                    correlation_id: row.try_get("correlation_id").map_err(storage)?,
                    action: row.try_get("action").map_err(storage)?,
                    entity_type: row.try_get("entity_type").map_err(storage)?,
                    entity_id: row.try_get("entity_id").map_err(storage)?,
                    detail: json_column(row, "detail_json")?,
                })
            })
            .collect()
    }

    /// The transaction boundary of every use case: all changes commit together or the
    /// transaction rolls back when it is dropped on the first error.
    async fn commit(&self, changes: Vec<Change>) -> PortResult<()> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        for change in &changes {
            let result = match change {
                Change::PutAsset(asset) => put_asset(asset)?.execute(&mut *tx).await,
                Change::SetAssetDeleted { id, deleted_at } => {
                    sqlx::query("UPDATE assets SET deleted_at = ? WHERE id = ?").bind(deleted_at).bind(id).execute(&mut *tx).await
                }
                Change::PutSnapshot(snapshot) => {
                    let reason = encode(&snapshot.reason)?.trim_matches('"').to_string();
                    sqlx::query("INSERT INTO asset_snapshots (id, asset_id, version, reason, checksum, created_at, manifest_json) VALUES (?, ?, ?, ?, ?, ?, ?)")
                        .bind(&snapshot.id)
                        .bind(&snapshot.asset_id)
                        .bind(snapshot.version as i64)
                        .bind(reason)
                        .bind(&snapshot.checksum)
                        .bind(&snapshot.created_at)
                        .bind(encode(&snapshot.manifest)?)
                        .execute(&mut *tx)
                        .await
                }
                Change::PutCandidate(candidate) => {
                    let status = encode(&candidate.status)?.trim_matches('"').to_string();
                    sqlx::query(
                        "INSERT INTO candidates (id, asset_id, status, created_at, candidate_json) VALUES (?, ?, ?, ?, ?) \
                         ON CONFLICT(id) DO UPDATE SET status = excluded.status, candidate_json = excluded.candidate_json",
                    )
                    .bind(&candidate.id)
                    .bind(&candidate.asset_id)
                    .bind(status)
                    .bind(&candidate.created_at)
                    .bind(encode(candidate)?)
                    .execute(&mut *tx)
                    .await
                }
                Change::PutStage(stage) => put_stage(stage)?.execute(&mut *tx).await,
                Change::SetStageDeleted { id, deleted_at } => {
                    sqlx::query("UPDATE stages SET deleted_at = ? WHERE id = ?").bind(deleted_at).bind(id).execute(&mut *tx).await
                }
                Change::Audit(entry) => {
                    sqlx::query("INSERT INTO audit_log (id, at, correlation_id, action, entity_type, entity_id, detail_json) VALUES (?, ?, ?, ?, ?, ?, ?)")
                        .bind(&entry.id)
                        .bind(&entry.at)
                        .bind(&entry.correlation_id)
                        .bind(&entry.action)
                        .bind(&entry.entity_type)
                        .bind(&entry.entity_id)
                        .bind(encode(&entry.detail)?)
                        .execute(&mut *tx)
                        .await
                }
            };
            result.map_err(storage)?;
        }
        tx.commit().await.map_err(storage)
    }

    async fn ping(&self) -> PortResult<()> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(storage)
    }
}

type Query<'q> = sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>;

fn put_asset(asset: &Asset) -> PortResult<Query<'_>> {
    Ok(sqlx::query(
        "INSERT INTO assets (id, slug, type, name, status, version, schema_version, manifest_json, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET slug = excluded.slug, type = excluded.type, name = excluded.name, status = excluded.status, \
         version = excluded.version, schema_version = excluded.schema_version, manifest_json = excluded.manifest_json, updated_at = excluded.updated_at",
    )
    .bind(&asset.id)
    .bind(&asset.slug)
    .bind(asset.asset_type.as_str())
    .bind(&asset.name)
    .bind(asset.status.as_str())
    .bind(asset.version as i64)
    .bind(asset.schema_version as i64)
    .bind(encode(asset)?)
    .bind(&asset.updated_at))
}

fn put_stage(stage: &Stage) -> PortResult<Query<'_>> {
    Ok(sqlx::query(
        "INSERT INTO stages (id, name, version, manifest_json, updated_at) VALUES (?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, version = excluded.version, manifest_json = excluded.manifest_json, updated_at = excluded.updated_at",
    )
    .bind(&stage.id)
    .bind(&stage.name)
    .bind(stage.version as i64)
    .bind(encode(stage)?)
    .bind(&stage.updated_at))
}
