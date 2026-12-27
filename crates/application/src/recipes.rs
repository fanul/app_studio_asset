//! Recipe use cases: hand out the prompt, take a recipe back, and show an asset as one.
//!
//! This is the door a language model uses. It never gets library access: it is given
//! the catalogue as text and answers with a recipe, which is checked like any upload.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store, TextModel, Usage};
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
    /// Tokens over every attempt, and the time spent waiting for the model.
    pub usage: Usage,
    pub millis: u64,
    pub calls: Vec<ModelCall>,
}

/// One round with the model: what was sent, what came back and what became of it.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ModelCall {
    /// What was being written: `script`, `plan`, `cast` or `chapter 3`.
    pub stage: String,
    pub attempt: u32,
    pub millis: u64,
    pub prompt_chars: usize,
    pub answer_chars: usize,
    pub usage: Usage,
    /// `accepted`, `rejected` (the rules found issues) or `not_json`.
    pub outcome: &'static str,
    /// The codes of the issues that sent the answer back.
    pub issues: Vec<String>,
}

/// Keeps the rounds of one conversation with a model.
pub(crate) struct Rounds {
    stage: String,
    calls: Vec<ModelCall>,
}

impl Default for Rounds {
    fn default() -> Self {
        Self::staged("script")
    }
}

impl Rounds {
    pub(crate) fn staged(stage: &str) -> Self {
        Self {
            stage: stage.to_string(),
            calls: Vec::new(),
        }
    }

    pub(crate) fn into_calls(self) -> Vec<ModelCall> {
        self.calls
    }

    /// Asks the model once and notes what it cost; the outcome is filled in by `settle`.
    pub(crate) async fn ask<M: TextModel>(&mut self, model: &M, prompt: &str) -> AppResult<String> {
        let started = std::time::Instant::now();
        let answer = model.complete(prompt).await?;
        self.calls.push(ModelCall {
            stage: self.stage.clone(),
            attempt: self.calls.len() as u32 + 1,
            millis: started.elapsed().as_millis() as u64,
            prompt_chars: prompt.chars().count(),
            answer_chars: answer.text.chars().count(),
            usage: answer.usage,
            outcome: "accepted",
            issues: Vec::new(),
        });
        Ok(answer.text)
    }

    /// Records why the last answer was sent back.
    pub(crate) fn rejected(&mut self, issues: &[domain::validation::Issue]) {
        if let Some(call) = self.calls.last_mut() {
            let not_json = issues.iter().any(|issue| issue.code == "recipe_not_json");
            call.outcome = if not_json { "not_json" } else { "rejected" };
            call.issues = issues.iter().map(|issue| issue.code.to_string()).collect();
        }
    }

    pub(crate) fn written<M: TextModel>(self, saved: Saved, model: &M) -> Written {
        let mut usage = Usage::default();
        for call in &self.calls {
            usage.add(&call.usage);
        }
        Written {
            saved,
            model: model.name().to_string(),
            attempts: self.calls.len() as u32,
            usage,
            millis: self.calls.iter().map(|call| call.millis).sum(),
            calls: self.calls,
        }
    }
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
        let mut rounds = Rounds::default();
        for _ in 1..=MAX_MODEL_ATTEMPTS {
            let answer = rounds.ask(model, &ask).await?;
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
                        return Ok(rounds.written(saved, model));
                    }
                    found
                }
            };
            rounds.rejected(&issues);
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
