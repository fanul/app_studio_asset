//! Film use cases: hand out the screenwriter's prompt, turn a script into a film, and
//! let a connected model do the writing.
//!
//! A script may bring its own cast as recipes. Those assets and the film are stored in
//! one transaction: either the whole film exists with everyone in it, or nothing does.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store, TextModel};
use crate::recipes::{MAX_MODEL_ATTEMPTS, Written};
use crate::{Ctx, Saved, Studio, audit, new_id, now};
use domain::film::{self, CastOption, FilmScript};
use domain::validation::{Issue, Severity, blocks_release};
use serde_json::json;
use std::collections::BTreeMap;

pub const MIN_FILM_SECONDS: f64 = 8.0;
pub const MAX_FILM_SECONDS: f64 = 120.0;
/// How many library assets the prompt offers as cast; the newest come first.
const MAX_CAST_OPTIONS: usize = 60;

fn checked_request(idea: &str, seconds: f64) -> AppResult<()> {
    if idea.trim().is_empty() {
        return Err(AppError::Invalid("the idea is empty".to_string()));
    }
    if idea.chars().count() > film::MAX_IDEA_CHARS {
        return Err(AppError::Invalid(format!(
            "the idea is longer than {} characters",
            film::MAX_IDEA_CHARS
        )));
    }
    if !seconds.is_finite() || !(MIN_FILM_SECONDS..=MAX_FILM_SECONDS).contains(&seconds) {
        return Err(AppError::Invalid(format!(
            "a film runs {MIN_FILM_SECONDS:.0} to {MAX_FILM_SECONDS:.0} seconds"
        )));
    }
    Ok(())
}

/// A slug nothing in `taken` uses yet; the result is added to `taken`.
fn claim_slug(taken: &mut Vec<String>, wanted: &str) -> String {
    let mut slug = wanted.to_string();
    let mut suffix = 2;
    while taken.contains(&slug) {
        slug = format!("{wanted}-{suffix}");
        suffix += 1;
    }
    taken.push(slug.clone());
    slug
}

impl<S: Store, F: Files> Studio<S, F> {
    /// The assets a film may cast, with the user's own work ahead of the templates.
    async fn cast_options(&self) -> AppResult<Vec<(CastOption, String)>> {
        let mut live: Vec<_> = self
            .store
            .assets()
            .await?
            .into_iter()
            .filter(|stored| stored.deleted_at.is_none())
            .map(|stored| stored.asset)
            .collect();
        live.sort_by(|a, b| {
            a.template
                .cmp(&b.template)
                .then(b.updated_at.cmp(&a.updated_at))
        });
        Ok(live
            .iter()
            .filter_map(|asset| film::cast_option(asset).map(|option| (option, asset.id.clone())))
            .take(MAX_CAST_OPTIONS)
            .collect())
    }

    /// The prompt to give a language model for a film about `idea`.
    pub async fn film_prompt(&self, idea: &str, seconds: f64) -> AppResult<String> {
        checked_request(idea, seconds)?;
        let library: Vec<CastOption> = self
            .cast_options()
            .await?
            .into_iter()
            .map(|(option, _)| option)
            .collect();
        Ok(film::prompt(idea, seconds, &library))
    }

    /// Creates a film from a script, and with it every cast member the script wrote as
    /// a recipe. A script with any issue creates nothing.
    pub async fn create_film(
        &self,
        ctx: &Ctx,
        script: FilmScript,
        target: Option<f64>,
    ) -> AppResult<Saved> {
        let options = self.cast_options().await?;
        let library: Vec<CastOption> = options.iter().map(|(option, _)| option.clone()).collect();
        let issues = film::check(&script, &library, target);
        if blocks_release(&issues) {
            return Err(AppError::Validation(issues));
        }

        let mut taken: Vec<String> = self
            .store
            .assets()
            .await?
            .into_iter()
            .map(|stored| stored.asset.slug)
            .collect();
        let mut changes = Vec::new();
        let mut cast = BTreeMap::new();
        let mut written = Vec::new();
        for member in &script.cast {
            let asset_id = match &member.recipe {
                Some(recipe) => {
                    let mut recipe = recipe.clone();
                    if recipe.author.trim().is_empty() {
                        recipe.author = script.author.clone();
                    }
                    let mut asset = domain::recipes::build(&recipe, new_id(), &now());
                    asset.slug = claim_slug(&mut taken, &asset.slug);
                    self.prepare(&mut asset).await?;
                    written.push(asset.slug.clone());
                    let id = asset.id.clone();
                    changes.push(Change::PutAsset(asset));
                    id
                }
                None => options
                    .iter()
                    .find(|(option, _)| option.slug == member.uses.trim())
                    .map(|(_, id)| id.clone())
                    .unwrap_or_default(),
            };
            cast.insert(member.id.clone(), asset_id);
        }

        let mut asset = film::build(&script, &cast, new_id(), &now());
        asset.slug = claim_slug(&mut taken, &asset.slug);
        self.prepare(&mut asset).await?;
        let detail = json!({
            "author": asset.author,
            "brief": script.brief.trim(),
            "shots": script.shots.len(),
            "seconds": asset.film.as_ref().map(film::duration),
            "new_cast": written,
        });
        changes.push(Change::PutAsset(asset.clone()));
        changes.push(audit(ctx, "film.create", "asset", &asset.id, detail));
        self.store.commit(changes).await?;
        self.saved(asset).await
    }

    /// Asks `model` to write a film about `idea` and creates it. A rejected script goes
    /// back with the fields to fix, up to `MAX_MODEL_ATTEMPTS` times.
    pub async fn create_film_with_model<M: TextModel>(
        &self,
        ctx: &Ctx,
        model: &M,
        idea: &str,
        seconds: f64,
    ) -> AppResult<Written> {
        let first = self.film_prompt(idea, seconds).await?;
        let mut ask = first.clone();
        let mut issues: Vec<Issue> = Vec::new();
        for attempt in 1..=MAX_MODEL_ATTEMPTS {
            let answer = model.complete(&ask).await?;
            let Some(mut script) = film::parse(&answer) else {
                issues = vec![Issue {
                    code: "recipe_not_json",
                    severity: Severity::Error,
                    field: "script".to_string(),
                    detail: String::new(),
                }];
                ask = domain::recipes::correction(&first, &answer, &[]);
                continue;
            };
            script.author = model.name().to_string();
            script.brief = idea.trim().to_string();
            match self.create_film(ctx, script, Some(seconds)).await {
                Ok(saved) => {
                    return Ok(Written {
                        saved,
                        model: model.name().to_string(),
                        attempts: attempt,
                    });
                }
                Err(AppError::Validation(found)) => {
                    ask = domain::recipes::correction(&first, &answer, &found);
                    issues = found;
                }
                Err(other) => return Err(other),
            }
        }
        Err(AppError::Validation(issues))
    }
}
