//! Library, CRUD, autosave, save/publish, soft delete, history and tags.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store};
use crate::{Ctx, Saved, Studio, audit, new_id, now};
use domain::assets::{self, Filter};
use domain::manifest::{Asset, AssetType, MediaFile, Status};
use domain::staging::{self, Footprint};
use domain::validation;
use domain::versioning::{self, SnapshotReason};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct NewAsset {
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    pub name: String,
    /// Start from a template asset instead of an empty manifest.
    pub template_id: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct AssetView {
    pub asset: Asset,
    pub deleted_at: Option<String>,
    /// Size on a stage, derived from the manifest.
    pub footprint: Footprint,
}

#[derive(Serialize, Clone, Debug)]
pub struct SnapshotInfo {
    pub id: String,
    pub version: u32,
    pub reason: SnapshotReason,
    pub checksum: String,
    pub created_at: String,
    pub name: String,
}

impl<S: Store, F: Files> Studio<S, F> {
    pub async fn list(&self, filter: &Filter, include_deleted: bool) -> AppResult<Vec<AssetView>> {
        let mut views: Vec<AssetView> = self
            .store
            .assets()
            .await?
            .into_iter()
            .filter(|stored| include_deleted == stored.deleted_at.is_some())
            .filter(|stored| assets::matches_filter(&stored.asset, filter))
            .map(|stored| AssetView {
                footprint: staging::footprint(&stored.asset),
                asset: stored.asset,
                deleted_at: stored.deleted_at,
            })
            .collect();
        views.sort_by(|a, b| b.asset.updated_at.cmp(&a.asset.updated_at));
        Ok(views)
    }

    pub async fn get(&self, id: &str) -> AppResult<Saved> {
        let asset = self.live_asset(id).await?;
        self.saved(asset).await
    }

    /// Runs the quality gate on the stored asset.
    pub async fn validate(&self, id: &str) -> AppResult<Vec<validation::Issue>> {
        Ok(self.get(id).await?.issues)
    }

    /// A slug no other asset (deleted ones included) uses.
    pub(crate) async fn unique_slug(&self, wanted: &str, own_id: &str) -> AppResult<String> {
        let taken: Vec<String> = self
            .store
            .assets()
            .await?
            .into_iter()
            .filter(|stored| stored.asset.id != own_id)
            .map(|stored| stored.asset.slug)
            .collect();
        let mut slug = wanted.to_string();
        let mut suffix = 2;
        while taken.contains(&slug) {
            slug = format!("{wanted}-{suffix}");
            suffix += 1;
        }
        Ok(slug)
    }

    pub async fn create(&self, ctx: &Ctx, new: NewAsset) -> AppResult<Saved> {
        let name = new.name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(AppError::Invalid("name must be 1 to 120 characters".into()));
        }
        let timestamp = now();
        let mut asset = match &new.template_id {
            Some(template_id) => {
                let template = self.live_asset(template_id).await?;
                Asset {
                    id: new_id(),
                    name: name.to_string(),
                    slug: assets::slugify(name),
                    template: false,
                    version: 0,
                    status: Status::Draft,
                    created_at: timestamp.clone(),
                    ..template
                }
            }
            None => assets::new_asset(new_id(), new.asset_type, name, &timestamp),
        };
        asset.slug = self.unique_slug(&asset.slug, &asset.id).await?;
        self.prepare(&mut asset).await?;
        let detail = json!({ "type": asset.asset_type.as_str(), "template_id": new.template_id });
        self.store
            .commit(vec![
                Change::PutAsset(asset.clone()),
                audit(ctx, "asset.create", "asset", &asset.id, detail),
            ])
            .await?;
        self.saved(asset).await
    }

    /// Autosave: stores the edited draft. Identity and provenance stay as stored; they
    /// change only through their own use cases (save, generate, import).
    pub async fn update(&self, ctx: &Ctx, id: &str, incoming: Asset) -> AppResult<Saved> {
        let stored = self.live_asset(id).await?;
        let mut asset = Asset {
            id: stored.id.clone(),
            asset_type: stored.asset_type,
            version: stored.version,
            created_at: stored.created_at.clone(),
            source: stored.source,
            prompt_history: stored.prompt_history.clone(),
            model_provider_metadata: stored.model_provider_metadata.clone(),
            template: stored.template,
            ..incoming
        };
        self.prepare(&mut asset).await?;
        let paths: Vec<String> = versioning::diff(&stored, &asset)
            .into_iter()
            .map(|change| change.path)
            .filter(|path| path != "/updated_at")
            .take(24)
            .collect();
        if paths.is_empty() {
            return self.saved(stored).await;
        }
        let detail = json!({ "changed": paths });
        self.store
            .commit(vec![
                Change::PutAsset(asset.clone()),
                audit(ctx, "asset.update", "asset", id, detail),
            ])
            .await?;
        self.saved(asset).await
    }

    /// Explicit save: a new version with a snapshot.
    pub async fn save(&self, ctx: &Ctx, id: &str) -> AppResult<Saved> {
        let mut asset = self.live_asset(id).await?;
        asset.version += 1;
        self.prepare(&mut asset).await?;
        self.commit_version(ctx, "asset.save", &asset).await?;
        self.saved(asset).await
    }

    /// Publish: only when the quality gate reports no error.
    pub async fn publish(&self, ctx: &Ctx, id: &str) -> AppResult<Saved> {
        let mut asset = self.live_asset(id).await?;
        let issues = self.issues(&asset).await?;
        if validation::blocks_release(&issues) {
            return Err(AppError::Validation(issues));
        }
        asset.status = Status::Approved;
        asset.version += 1;
        self.prepare(&mut asset).await?;
        self.commit_version(ctx, "asset.publish", &asset).await?;
        self.saved(asset).await
    }

    async fn commit_version(&self, ctx: &Ctx, action: &str, asset: &Asset) -> AppResult<()> {
        let snapshot = versioning::snapshot(new_id(), asset, SnapshotReason::Save, &now());
        let detail = json!({ "version": asset.version, "checksum": snapshot.checksum });
        let changes = vec![
            Change::PutAsset(asset.clone()),
            Change::PutSnapshot(snapshot),
            audit(ctx, action, "asset", &asset.id, detail),
        ];
        Ok(self.store.commit(changes).await?)
    }

    /// Soft delete. A snapshot is taken first and the asset can be restored.
    pub async fn delete(&self, ctx: &Ctx, id: &str) -> AppResult<()> {
        let asset = self.live_asset(id).await?;
        let snapshot = versioning::snapshot(new_id(), &asset, SnapshotReason::PreDelete, &now());
        let changes = vec![
            Change::PutSnapshot(snapshot),
            Change::SetAssetDeleted {
                id: id.to_string(),
                deleted_at: Some(now()),
            },
            audit(ctx, "asset.delete", "asset", id, json!({})),
        ];
        Ok(self.store.commit(changes).await?)
    }

    pub async fn restore(&self, ctx: &Ctx, id: &str) -> AppResult<Saved> {
        let stored = self
            .store
            .asset(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("asset {id}")))?;
        let changes = vec![
            Change::SetAssetDeleted {
                id: id.to_string(),
                deleted_at: None,
            },
            audit(ctx, "asset.restore", "asset", id, json!({})),
        ];
        self.store.commit(changes).await?;
        self.saved(stored.asset).await
    }

    pub async fn history(&self, id: &str) -> AppResult<Vec<SnapshotInfo>> {
        let snapshots = self.store.snapshots(id).await?;
        Ok(snapshots
            .into_iter()
            .map(|snapshot| SnapshotInfo {
                id: snapshot.id,
                version: snapshot.version,
                reason: snapshot.reason,
                checksum: snapshot.checksum,
                created_at: snapshot.created_at,
                name: snapshot.manifest.name,
            })
            .collect())
    }

    /// A manifest by reference: `current` or a snapshot id.
    pub async fn manifest_at(&self, id: &str, reference: &str) -> AppResult<Asset> {
        if reference == "current" {
            return self.live_asset(id).await;
        }
        let snapshots = self.store.snapshots(id).await?;
        let found = snapshots
            .into_iter()
            .find(|snapshot| snapshot.id == reference);
        found
            .map(|snapshot| snapshot.manifest)
            .ok_or_else(|| AppError::NotFound(format!("snapshot {reference}")))
    }

    pub async fn diff(&self, id: &str, from: &str, to: &str) -> AppResult<Vec<versioning::Change>> {
        Ok(versioning::diff(
            &self.manifest_at(id, from).await?,
            &self.manifest_at(id, to).await?,
        ))
    }

    /// Brings a snapshot back. The current state is snapshotted first, so this is undoable.
    pub async fn restore_snapshot(
        &self,
        ctx: &Ctx,
        id: &str,
        snapshot_id: &str,
    ) -> AppResult<Saved> {
        let current = self.live_asset(id).await?;
        let mut asset = self.manifest_at(id, snapshot_id).await?;
        asset.version = current.version;
        self.prepare(&mut asset).await?;
        let changes = vec![
            Change::PutSnapshot(versioning::snapshot(
                new_id(),
                &current,
                SnapshotReason::PreRestore,
                &now(),
            )),
            Change::PutAsset(asset.clone()),
            audit(
                ctx,
                "asset.restore_snapshot",
                "asset",
                id,
                json!({ "snapshot_id": snapshot_id }),
            ),
        ];
        self.store.commit(changes).await?;
        self.saved(asset).await
    }

    pub async fn suggest_tags(&self, partial: &str) -> AppResult<Vec<String>> {
        let mut known: Vec<String> = self
            .store
            .assets()
            .await?
            .into_iter()
            .flat_map(|stored| stored.asset.tags)
            .collect();
        known.sort();
        known.dedup();
        Ok(assets::suggest_tags(&known, partial))
    }

    /// Stores an uploaded image. Content is sniffed and checked before it is written.
    pub async fn upload(&self, ctx: &Ctx, name: &str, bytes: &[u8]) -> AppResult<MediaFile> {
        let file = domain::media::inspect(name, bytes)?;
        self.files.put_media(&file.file_name(), bytes).await?;
        let detail = json!({ "name": file.name, "mime": file.mime, "size": file.size });
        self.store
            .commit(vec![audit(
                ctx,
                "media.upload",
                "media",
                &file.sha256,
                detail,
            )])
            .await?;
        Ok(file)
    }

    pub async fn media(&self, file_name: &str) -> AppResult<Vec<u8>> {
        self.files
            .media(file_name)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("media {file_name}")))
    }
}
