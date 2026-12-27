//! Export an asset as a standalone Cargo crate, and import one back.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, PackageInfo, Store};
use crate::{Ctx, Saved, Studio, audit, new_id, now};
use domain::export::{self, MediaBlob};
use domain::manifest::Asset;
use domain::validation::{self, Issue};
use domain::versioning::{self, SnapshotReason};
use serde::Serialize;
use serde_json::json;

#[derive(Serialize, Clone, Debug)]
pub struct Exported {
    pub name: String,
    pub path: String,
    pub files: usize,
    /// SHA-256 of `checksums.sha256`: one value that pins the whole package.
    pub checksum: String,
    /// Warnings that did not block the export.
    pub warnings: Vec<Issue>,
}

impl<S: Store, F: Files> Studio<S, F> {
    pub(crate) async fn media_blobs(&self, asset: &Asset) -> AppResult<Vec<MediaBlob>> {
        let mut blobs = Vec::new();
        for file in asset.media_files() {
            let bytes = self
                .files
                .media(&file.file_name())
                .await?
                .ok_or_else(|| export::ExportError::MissingMedia(file.name.clone()))?;
            blobs.push(MediaBlob {
                file: file.clone(),
                bytes,
            });
        }
        Ok(blobs)
    }

    pub(crate) async fn write_package(
        &self,
        package: &export::Package,
        warnings: Vec<Issue>,
    ) -> AppResult<Exported> {
        let path = self
            .files
            .write_package(&package.dir_name, &package.files)
            .await?;
        let checksum = package
            .files
            .get(export::CHECKSUM_FILE)
            .map(|listing| domain::media::sha256_hex(listing))
            .unwrap_or_default();
        Ok(Exported {
            name: format!("exports/{}", package.dir_name),
            path,
            files: package.files.len(),
            checksum,
            warnings,
        })
    }

    /// Export runs the quality gate first: errors block it, warnings are returned.
    pub async fn export_asset(&self, ctx: &Ctx, id: &str) -> AppResult<Exported> {
        let asset = self.live_asset(id).await?;
        let issues = self.issues(&asset).await?;
        if validation::blocks_release(&issues) {
            return Err(AppError::Validation(issues));
        }
        let package = export::asset_package(&asset, &self.media_blobs(&asset).await?)?;
        let exported = self.write_package(&package, issues).await?;
        let detail = json!({ "path": exported.path, "version": asset.version, "checksum": exported.checksum });
        self.store
            .commit(vec![audit(ctx, "asset.export", "asset", id, detail)])
            .await?;
        Ok(exported)
    }

    pub async fn packages(&self) -> AppResult<Vec<PackageInfo>> {
        Ok(self.files.packages().await?)
    }

    /// Imports an exported asset crate. The package is verified as a whole before anything
    /// is written, the source directory is only read, and an asset that already exists is
    /// snapshotted before it is replaced. The manifest is stored exactly as exported, so
    /// id, relations, variants, locks, version and checksum survive the round trip.
    pub async fn import(&self, ctx: &Ctx, name: &str) -> AppResult<Saved> {
        let files = self.files.read_package(name).await?;
        let imported = export::parse_asset_package(&files)?;
        for blob in &imported.media {
            self.files
                .put_media(&blob.file.file_name(), &blob.bytes)
                .await?;
        }
        let asset = imported.asset;
        let mut changes = Vec::new();
        if let Some(existing) = self.store.asset(&asset.id).await? {
            changes.push(Change::PutSnapshot(versioning::snapshot(
                new_id(),
                &existing.asset,
                SnapshotReason::PreImport,
                &now(),
            )));
            changes.push(Change::SetAssetDeleted {
                id: asset.id.clone(),
                deleted_at: None,
            });
        }
        changes.push(Change::PutAsset(asset.clone()));
        let detail = json!({ "package": name, "version": asset.version, "checksum": versioning::checksum(&asset) });
        changes.push(audit(ctx, "asset.import", "asset", &asset.id, detail));
        self.store.commit(changes).await?;
        self.saved(asset).await
    }
}
