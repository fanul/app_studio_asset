//! Application services: the use cases of Asset Studio.
//!
//! `Studio` orchestrates domain rules and the two ports. It owns transaction boundaries
//! (one `Store::commit` per use case) and the audit trail. No HTTP, SQL or paths here.

pub mod assets;
pub mod error;
pub mod export;
pub mod film_review;
pub mod films;
pub mod generation;
pub mod long_films;
pub mod mock_provider;
pub mod ports;
pub mod recipes;
pub mod relations;
pub mod stages;
pub mod wardrobe;

use domain::manifest::Asset;
use domain::validation::{self, Context, Issue};
use error::{AppError, AppResult};
use ports::{AuditEntry, Change, Files, Store};
use serde::Serialize;
use std::collections::BTreeMap;

/// Per-request context. The correlation id ties log lines and audit rows together.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub correlation_id: String,
}

impl Ctx {
    pub fn system() -> Self {
        Self {
            correlation_id: "system".to_string(),
        }
    }
}

/// An asset together with its current quality-gate result.
#[derive(Serialize, Clone, Debug)]
pub struct Saved {
    pub asset: Asset,
    pub issues: Vec<Issue>,
}

pub struct Studio<S, F> {
    store: S,
    files: F,
}

pub fn now() -> String {
    let now = time::OffsetDateTime::now_utc();
    let now = now
        .replace_nanosecond(now.millisecond() as u32 * 1_000_000)
        .unwrap_or(now);
    now.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn audit(
    ctx: &Ctx,
    action: &str,
    entity_type: &str,
    entity_id: &str,
    detail: serde_json::Value,
) -> Change {
    Change::Audit(AuditEntry {
        id: new_id(),
        at: now(),
        correlation_id: ctx.correlation_id.clone(),
        action: action.to_string(),
        entity_type: entity_type.to_string(),
        entity_id: entity_id.to_string(),
        detail,
    })
}

impl<S: Store, F: Files> Studio<S, F> {
    pub fn new(store: S, files: F) -> Self {
        Self { store, files }
    }

    pub async fn ready(&self) -> AppResult<()> {
        Ok(self.store.ping().await?)
    }

    pub async fn audit_trail(&self, limit: u32) -> AppResult<Vec<AuditEntry>> {
        Ok(self.store.audit(limit.min(500)).await?)
    }

    async fn live_asset(&self, id: &str) -> AppResult<Asset> {
        match self.store.asset(id).await? {
            Some(stored) if stored.deleted_at.is_none() => Ok(stored.asset),
            _ => Err(AppError::NotFound(format!("asset {id}"))),
        }
    }

    /// The live assets a manifest refers to, by id.
    async fn related(&self, asset: &Asset) -> AppResult<BTreeMap<String, Asset>> {
        let mut related = BTreeMap::new();
        for id in domain::relations::referenced_ids(asset) {
            if let Some(stored) = self.store.asset(&id).await?
                && stored.deleted_at.is_none()
            {
                related.insert(id, stored.asset);
            }
        }
        Ok(related)
    }

    /// The shared write path: canonical form plus derived relation data. Every use case
    /// that stores an edited manifest goes through here.
    async fn prepare(&self, asset: &mut Asset) -> AppResult<()> {
        domain::assets::normalize(asset);
        let related = self.related(asset).await?;
        domain::relations::refresh(asset, &related);
        asset.updated_at = now();
        Ok(())
    }

    async fn issues(&self, asset: &Asset) -> AppResult<Vec<Issue>> {
        let mut context = Context {
            related: self.related(asset).await?,
            ..Context::default()
        };
        for stored in self.store.assets().await? {
            if stored.asset.id != asset.id && stored.deleted_at.is_none() {
                context.other_slugs.insert(stored.asset.slug);
            }
        }
        for file in asset.media_files() {
            if self.files.has_media(&file.file_name()).await? {
                context.present_media.insert(file.sha256.clone());
            }
        }
        Ok(validation::validate(asset, &context))
    }

    async fn saved(&self, asset: Asset) -> AppResult<Saved> {
        let issues = self.issues(&asset).await?;
        Ok(Saved { asset, issues })
    }
}
