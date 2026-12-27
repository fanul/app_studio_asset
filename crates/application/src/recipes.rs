//! Recipe use cases: hand out the prompt, take a recipe back, and show an asset as one.
//!
//! This is the door a language model uses. It never gets library access: it is given
//! the catalogue as text and answers with a recipe, which is checked like any upload.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store};
use crate::{Ctx, Saved, Studio, audit, new_id, now};
use domain::manifest::AssetType;
use domain::recipes::{self, Recipe};
use domain::validation::blocks_release;
use serde_json::json;

/// The prompt to give a language model for `brief`. `asset_type` is the manifest name of
/// the type to make (`character`, `item`, ...).
pub fn prompt(brief: &str, asset_type: &str) -> AppResult<String> {
    let kind = AssetType::parse(asset_type.trim())
        .ok_or_else(|| AppError::Invalid(format!("unknown asset type \"{asset_type}\"")))?;
    if brief.trim().is_empty() {
        return Err(AppError::Invalid("the brief is empty".to_string()));
    }
    if brief.chars().count() > recipes::MAX_BRIEF_CHARS {
        return Err(AppError::Invalid(format!(
            "the brief is longer than {} characters",
            recipes::MAX_BRIEF_CHARS
        )));
    }
    Ok(recipes::prompt(brief, kind))
}

impl<S: Store, F: Files> Studio<S, F> {
    /// Creates a draft asset from a recipe. A recipe with any issue creates nothing; the
    /// issues name the field to fix, so the writer can correct and send it again.
    pub async fn create_from_recipe(&self, ctx: &Ctx, recipe: Recipe) -> AppResult<Saved> {
        let issues = recipes::check(&recipe);
        if blocks_release(&issues) {
            return Err(AppError::Validation(issues));
        }
        let mut asset = recipes::build(&recipe, new_id(), &now());
        asset.slug = self.unique_slug(&asset.slug, &asset.id).await?;
        self.prepare(&mut asset).await?;
        let detail = json!({ "type": asset.asset_type.as_str(), "author": asset.author, "brief": recipe.brief.trim() });
        self.store
            .commit(vec![
                Change::PutAsset(asset.clone()),
                audit(ctx, "asset.create_from_recipe", "asset", &asset.id, detail),
            ])
            .await?;
        self.saved(asset).await
    }

    pub async fn recipe_of(&self, id: &str) -> AppResult<Recipe> {
        Ok(recipes::from_asset(&self.live_asset(id).await?))
    }
}
