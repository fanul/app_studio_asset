//! Shared fixtures: a real Studio on a real SQLite file and directory, in a temp folder.
#![allow(dead_code)]

use application::assets::NewAsset;
use application::{Ctx, Saved, Studio};
use domain::generation::GenerateRequest;
use domain::manifest::{Asset, AssetType};
use infrastructure::{FsFiles, SqliteStore};
use std::path::{Path, PathBuf};

pub type TestStudio = Studio<SqliteStore, FsFiles>;

pub fn ctx() -> Ctx {
    Ctx {
        correlation_id: "test".to_string(),
    }
}

pub fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("asset-studio-{label}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub async fn open(dir: &Path) -> TestStudio {
    let store = SqliteStore::open(&dir.join("studio.sqlite")).await.unwrap();
    Studio::new(store, FsFiles::open(dir).unwrap())
}

pub fn svg(label: &str) -> Vec<u8> {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\"><title>{label}</title></svg>"
    )
    .into_bytes()
}

pub async fn create(studio: &TestStudio, asset_type: AssetType, name: &str) -> Asset {
    studio
        .create(
            &ctx(),
            NewAsset {
                asset_type,
                name: name.to_string(),
                template_id: None,
            },
        )
        .await
        .unwrap()
        .asset
}

/// A generated, licensed asset: complete enough to pass the quality gate.
pub async fn generated(
    studio: &TestStudio,
    asset_type: AssetType,
    name: &str,
    prompt: &str,
    seed: u32,
) -> Asset {
    let asset = create(studio, asset_type, name).await;
    let request = GenerateRequest {
        asset_id: Some(asset.id.clone()),
        asset_type,
        prompt: prompt.to_string(),
        seed,
        variants: 1,
        ..GenerateRequest::default()
    };
    let candidates = studio.generate(&ctx(), request).await.unwrap();
    let mut asset = studio
        .approve(&ctx(), &candidates[0].id)
        .await
        .unwrap()
        .asset;
    asset.license = "CC-BY-4.0".to_string();
    asset.author = "Test Author".to_string();
    let Saved { asset, .. } = studio
        .update(&ctx(), &asset.id.clone(), asset)
        .await
        .unwrap();
    asset
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target)
        } else {
            std::fs::copy(entry.path(), target).map(|_| ()).unwrap()
        }
    }
}
