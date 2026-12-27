//! Recipe use cases: hand out the prompt, take a recipe back, and show an asset as one.
//!
//! This is the door a language model uses. It never gets library access: it is given
//! the catalogue as text and answers with a recipe, which is checked like any upload.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store, TextModel};
use crate::{Ctx, Saved, Studio, audit, new_id, now};
use domain::manifest::AssetType;
use domain::recipes::{self, Recipe};
use domain::validation::blocks_release;
use serde::Serialize;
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

/// How often a model may answer before the studio gives up: the first try and two
/// corrections. More rarely helps and every try costs the user money.
pub const MAX_MODEL_ATTEMPTS: u32 = 3;

/// An asset a language model wrote, with how it came about.
#[derive(Serialize, Clone, Debug)]
pub struct Written {
    #[serde(flatten)]
    pub saved: Saved,
    pub model: String,
    /// 1 when the first answer was accepted.
    pub attempts: u32,
}

impl<S: Store, F: Files> Studio<S, F> {
    /// Asks `model` for a recipe that answers `brief` and creates the asset. A rejected
    /// answer goes back to the model with the fields to fix, up to
    /// `MAX_MODEL_ATTEMPTS` times; after that the last issues are returned and nothing
    /// is stored. What the model claims about itself is not trusted: the type is the
    /// one that was asked for and the author is the model that answered.
    pub async fn create_with_model<M: TextModel>(
        &self,
        ctx: &Ctx,
        model: &M,
        brief: &str,
        asset_type: &str,
    ) -> AppResult<Written> {
        let first = prompt(brief, asset_type)?;
        let mut ask = first.clone();
        let mut issues = Vec::new();
        for attempt in 1..=MAX_MODEL_ATTEMPTS {
            let answer = model.complete(&ask).await?;
            issues = match recipes::parse(&answer) {
                None => vec![domain::validation::Issue {
                    code: "recipe_not_json",
                    severity: domain::validation::Severity::Error,
                    field: "recipe".to_string(),
                    detail: String::new(),
                }],
                Some(mut recipe) => {
                    recipe.asset_type = asset_type.trim().to_string();
                    recipe.author = model.name().to_string();
                    recipe.brief = brief.trim().to_string();
                    let found = recipes::check(&recipe);
                    if !blocks_release(&found) {
                        let saved = self.create_from_recipe(ctx, recipe).await?;
                        return Ok(Written {
                            saved,
                            model: model.name().to_string(),
                            attempts: attempt,
                        });
                    }
                    found
                }
            };
            let listed = if issues.iter().any(|issue| issue.code == "recipe_not_json") {
                &[][..]
            } else {
                &issues[..]
            };
            ask = recipes::correction(&first, &answer, listed);
        }
        Err(AppError::Validation(issues))
    }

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
