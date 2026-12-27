//! Wardrobe use cases: the part catalogue, "make from words", a random look, and the
//! starter characters. The rules live in `domain::wardrobe`; this layer checks request
//! sizes and owns the one write (seeding starters).

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store};
use crate::{Ctx, Studio, audit, new_id, now};
use domain::assets;
use domain::manifest::{AssetType, Look};
use domain::recipes::{self, Recipe};
use domain::versioning::{self, SnapshotReason};
use domain::wardrobe::{self, Composition};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// More slots than the catalogue has is never a real look.
const MAX_WORN: usize = 32;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ComposeRequest {
    pub text: String,
    /// The look to adjust; the default look when absent.
    pub base: Option<Look>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct RandomRequest {
    pub seed: Option<u32>,
    pub base: Option<Look>,
    /// Lock keys (`identity`, `outfit`, `pose`) whose part of the look must not change.
    pub locked: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct RandomLook {
    /// The seed that was used, so the same look can be asked for again.
    pub seed: u32,
    pub look: Look,
}

fn base_look(base: Option<Look>) -> AppResult<Look> {
    let mut look = base.unwrap_or_else(wardrobe::default_look);
    if look.wear.len() > MAX_WORN {
        return Err(AppError::Invalid(format!(
            "a look wears at most {MAX_WORN} parts"
        )));
    }
    wardrobe::normalize(&mut look);
    Ok(look)
}

/// The catalogue exactly as the domain reads it.
pub fn catalog_json() -> &'static str {
    wardrobe::CATALOG_JSON
}

pub fn compose(request: ComposeRequest) -> AppResult<Composition> {
    if request.text.chars().count() > wardrobe::MAX_WORDS_CHARS {
        return Err(AppError::Invalid(format!(
            "text is longer than {} characters",
            wardrobe::MAX_WORDS_CHARS
        )));
    }
    Ok(wardrobe::compose(&request.text, &base_look(request.base)?))
}

pub fn random(request: RandomRequest) -> AppResult<RandomLook> {
    let seed = request
        .seed
        .unwrap_or_else(|| uuid::Uuid::new_v4().as_u128() as u32);
    let base = base_look(request.base)?;
    Ok(RandomLook {
        seed,
        look: wardrobe::random(seed, &base, &request.locked),
    })
}

impl<S: Store, F: Files> Studio<S, F> {
    /// Adds the catalogue's starter characters and props that the library does not have yet.
    /// A starter is recognised by its slug, also among deleted assets, so one the user
    /// removed stays removed. Safe to run on every start.
    pub async fn seed_starters(&self, ctx: &Ctx) -> AppResult<usize> {
        let stored = self.store.assets().await?;
        let mut changes = Vec::new();
        let mut slugs = Vec::new();
        for starter in &wardrobe::catalog().starters {
            if stored.iter().any(|known| known.asset.slug == starter.slug) {
                continue;
            }
            let mut asset =
                assets::new_asset(new_id(), AssetType::Character, &starter.name, &now());
            asset.slug = starter.slug.clone();
            asset.template = true;
            asset.version = 1;
            asset.license = "CC0-1.0".to_string();
            asset.author = "Asset Studio".to_string();
            asset.description = if starter.note.is_empty() {
                format!("Karakter awal dari kata \"{}\".", starter.words)
            } else {
                starter.note.clone()
            };
            if let Some(profile) = &mut asset.character {
                profile.look = Some(wardrobe::starter_look(starter));
            }
            self.prepare(&mut asset).await?;
            changes.push(Change::PutSnapshot(versioning::snapshot(
                new_id(),
                &asset,
                SnapshotReason::Save,
                &now(),
            )));
            changes.push(Change::PutAsset(asset));
            slugs.push(starter.slug.clone());
        }
        for prop in &wardrobe::catalog().props {
            if stored.iter().any(|known| known.asset.slug == prop.slug) {
                continue;
            }
            let recipe = Recipe {
                asset_type: prop.asset_type.clone(),
                name: prop.name.clone(),
                tags: prop.tags.clone(),
                author: "Asset Studio".to_string(),
                model: Some(prop.model.clone()),
                ..Recipe::default()
            };
            let mut asset = recipes::build(&recipe, new_id(), &now());
            asset.slug = prop.slug.clone();
            asset.source = domain::manifest::Source::Manual;
            asset.template = true;
            asset.version = 1;
            asset.license = "CC0-1.0".to_string();
            if let Some(profile) = &mut asset.item {
                profile.category = prop.category.clone();
            }
            self.prepare(&mut asset).await?;
            changes.push(Change::PutSnapshot(versioning::snapshot(
                new_id(),
                &asset,
                SnapshotReason::Save,
                &now(),
            )));
            changes.push(Change::PutAsset(asset));
            slugs.push(prop.slug.clone());
        }
        if slugs.is_empty() {
            return Ok(0);
        }
        let count = slugs.len();
        changes.push(audit(
            ctx,
            "library.seed_starters",
            "library",
            "starters",
            json!({ "catalog_version": wardrobe::catalog().version, "slugs": slugs }),
        ));
        self.store.commit(changes).await?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_bounded_and_seeds_are_reported() {
        let long = ComposeRequest {
            text: "a".repeat(wardrobe::MAX_WORDS_CHARS + 1),
            base: None,
        };
        assert!(matches!(compose(long), Err(AppError::Invalid(_))));

        let composed = compose(ComposeRequest {
            text: "petani".into(),
            base: None,
        })
        .unwrap();
        assert_eq!(composed.matched, ["farmer"]);

        let first = random(RandomRequest {
            seed: Some(42),
            ..RandomRequest::default()
        })
        .unwrap();
        let again = random(RandomRequest {
            seed: Some(42),
            ..RandomRequest::default()
        })
        .unwrap();
        assert_eq!((first.seed, &first.look), (42, &again.look));
        assert!(random(RandomRequest::default()).is_ok());
    }
}
