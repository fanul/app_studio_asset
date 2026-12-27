//! Long films, written in parts: a plan, one cast for the whole film, then the chapters,
//! several at a time. Nothing is stored until every chapter has passed its check; then
//! the film and the cast it brought are stored in one transaction, like any other film.

use crate::error::{AppError, AppResult};
use crate::ports::{Files, Store, TextModel, Usage};
use crate::recipes::{MAX_MODEL_ATTEMPTS, ModelCall, Rounds, Written};
use crate::{Ctx, Studio};
use domain::film::{self, CastOption};
use domain::film_plan::{self, ChapterDraft, Plan};
use domain::validation::{Issue, Severity, blocks_release};
use futures_util::stream::{self, StreamExt};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// How many chapters are with the model at the same time.
pub const CHAPTERS_AT_ONCE: usize = 3;
/// How many fresh conversations a chapter gets before the film is given up.
const CHAPTER_CONVERSATIONS: usize = 2;

/// Where the writing of a long film has got to.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LongProgress {
    /// `plan`, `cast`, `chapters` or `saving`.
    pub stage: &'static str,
    pub done: usize,
    pub total: usize,
    pub tokens: u64,
}

fn not_json(field: &str) -> Vec<Issue> {
    vec![Issue {
        code: "recipe_not_json",
        severity: Severity::Error,
        field: field.to_string(),
        detail: String::new(),
    }]
}

/// One conversation with the model about one thing: ask, read the answer, and send a
/// rejected answer back with why, up to `MAX_MODEL_ATTEMPTS` times. `read` turns an
/// answer into the thing or into the issues that reject it.
async fn converse<M: TextModel, T>(
    model: &M,
    stage: &str,
    first: &str,
    read: impl Fn(&str) -> Result<T, Vec<Issue>>,
) -> AppResult<(Result<T, Vec<Issue>>, Vec<ModelCall>)> {
    let mut rounds = Rounds::staged(stage);
    let mut ask = first.to_string();
    let mut issues = Vec::new();
    for _ in 1..=MAX_MODEL_ATTEMPTS {
        let answer = rounds.ask(model, &ask).await?;
        match read(&answer) {
            Ok(written) => return Ok((Ok(written), rounds.into_calls())),
            Err(found) => {
                rounds.rejected(&found);
                let unreadable = found.iter().any(|issue| issue.code == "recipe_not_json");
                let listed = if unreadable { &[][..] } else { &found[..] };
                ask = domain::recipes::correction(first, &answer, listed);
                issues = found;
            }
        }
    }
    Ok((Err(issues), rounds.into_calls()))
}

/// `converse`, tried once more from the start when the model service itself fails: a
/// gateway timing out once is no reason to give up a film.
async fn converse_again<M: TextModel, T>(
    model: &M,
    stage: &str,
    first: &str,
    read: impl Fn(&str) -> Result<T, Vec<Issue>>,
) -> AppResult<(Result<T, Vec<Issue>>, Vec<ModelCall>)> {
    match converse(model, stage, first, &read).await {
        Err(AppError::Provider(_)) => converse(model, stage, first, &read).await,
        outcome => outcome,
    }
}

/// Whether a request for a long film can be started at all.
pub fn checked_request(idea: &str, seconds: f64, notes: &str) -> AppResult<()> {
    if idea.trim().is_empty() {
        return Err(AppError::Invalid("the idea is empty".to_string()));
    }
    if idea.chars().count() > film::MAX_IDEA_CHARS {
        return Err(AppError::Invalid(format!(
            "the idea is longer than {} characters",
            film::MAX_IDEA_CHARS
        )));
    }
    let range = film_plan::MIN_LONG_SECONDS..=film_plan::MAX_LONG_SECONDS;
    if !seconds.is_finite() || !range.contains(&seconds) {
        return Err(AppError::Invalid(format!(
            "a long film runs {:.0} to {:.0} seconds",
            film_plan::MIN_LONG_SECONDS,
            film_plan::MAX_LONG_SECONDS
        )));
    }
    if notes.chars().count() > film_plan::MAX_NOTES_CHARS {
        return Err(AppError::Invalid(format!(
            "the notes are longer than {} characters",
            film_plan::MAX_NOTES_CHARS
        )));
    }
    Ok(())
}

impl<S: Store, F: Files> Studio<S, F> {
    /// Has `model` plan, cast and write a long film about `idea`, chapter by chapter,
    /// and creates it. `notes` are the facts the film may tell; with notes the model is
    /// held to them. `progress` hears about every step, from any thread.
    pub async fn create_long_film_with_model<M: TextModel>(
        &self,
        ctx: &Ctx,
        model: &M,
        idea: &str,
        seconds: f64,
        notes: &str,
        progress: &(dyn Fn(LongProgress) + Send + Sync),
    ) -> AppResult<Written> {
        checked_request(idea, seconds, notes)?;
        let library: Vec<CastOption> = self
            .cast_options()
            .await?
            .into_iter()
            .map(|(option, _)| option)
            .collect();
        let tokens = AtomicU64::new(0);
        let spent = |calls: &[ModelCall]| {
            let sum: u64 = calls.iter().map(|call| call.usage.total_tokens).sum();
            tokens.fetch_add(sum, Ordering::Relaxed) + sum
        };
        let mut calls: Vec<ModelCall> = Vec::new();

        progress(LongProgress {
            stage: "plan",
            ..LongProgress::default()
        });
        let (plan, made) = converse_again(
            model,
            "plan",
            &film_plan::plan_prompt(idea, seconds, notes),
            |answer| {
                let plan = film_plan::parse_plan(answer).ok_or_else(|| not_json("plan"))?;
                let found = film_plan::check_plan(&plan, seconds);
                if blocks_release(&found) {
                    Err(found)
                } else {
                    Ok(plan)
                }
            },
        )
        .await?;
        let after_plan = spent(&made);
        calls.extend(made);
        let plan: Plan = plan.map_err(AppError::Validation)?;
        let total = plan.chapters.len();

        progress(LongProgress {
            stage: "cast",
            done: 0,
            total,
            tokens: after_plan,
        });
        let (sheet, made) = converse_again(
            model,
            "cast",
            &film_plan::cast_prompt(&plan, &library),
            |answer| {
                let sheet = film_plan::parse_cast(answer).ok_or_else(|| not_json("cast"))?;
                let found = film_plan::check_cast(&sheet, &library);
                if blocks_release(&found) {
                    Err(found)
                } else {
                    Ok(sheet)
                }
            },
        )
        .await?;
        let after_cast = spent(&made);
        calls.extend(made);
        let cast = sheet.map_err(AppError::Validation)?.cast;

        progress(LongProgress {
            stage: "chapters",
            done: 0,
            total,
            tokens: after_cast,
        });
        let done = AtomicUsize::new(0);
        let (plan_ref, cast_ref, library_ref) = (&plan, &cast, &library);
        let (done_ref, spent_ref) = (&done, &spent);
        let written: Vec<AppResult<(ChapterDraft, Vec<ModelCall>)>> = stream::iter(0..total)
            .map(|index| async move {
                let stage = format!("chapter {}", index + 1);
                let first = film_plan::chapter_prompt(plan_ref, index, cast_ref);
                let mut made = Vec::new();
                let mut last = AppError::Validation(not_json(&stage));
                // A chapter that will not come right gets a fresh start: a conversation
                // that has gone wrong three times rarely recovers on the fourth.
                for _ in 0..CHAPTER_CONVERSATIONS {
                    let outcome = converse(model, &stage, &first, |answer| {
                        let draft =
                            film_plan::parse_chapter(answer).ok_or_else(|| not_json(&stage))?;
                        let found = film_plan::check_chapter(
                            plan_ref,
                            index,
                            cast_ref,
                            &draft,
                            library_ref,
                        );
                        if blocks_release(&found) {
                            Err(found)
                        } else {
                            Ok(draft)
                        }
                    })
                    .await;
                    match outcome {
                        Ok((result, rounds)) => {
                            let tokens = spent_ref(&rounds);
                            made.extend(rounds);
                            match result {
                                Ok(draft) => {
                                    progress(LongProgress {
                                        stage: "chapters",
                                        done: done_ref.fetch_add(1, Ordering::Relaxed) + 1,
                                        total,
                                        tokens,
                                    });
                                    return Ok((draft, made));
                                }
                                Err(mut issues) => {
                                    for issue in &mut issues {
                                        issue.field = format!("chapters.{index}.{}", issue.field);
                                    }
                                    last = AppError::Validation(issues);
                                }
                            }
                        }
                        // The model service failing once is no reason to lose the film.
                        Err(error @ AppError::Provider(_)) => last = error,
                        Err(other) => return Err(other),
                    }
                }
                Err(last)
            })
            .buffered(CHAPTERS_AT_ONCE)
            .collect()
            .await;

        let mut drafts = Vec::with_capacity(total);
        for chapter in written {
            let (draft, made) = chapter?;
            calls.extend(made);
            drafts.push(draft);
        }

        progress(LongProgress {
            stage: "saving",
            done: total,
            total,
            tokens: tokens.load(Ordering::Relaxed),
        });
        let script = film_plan::assemble(&plan, cast, drafts, model.name(), idea.trim());
        let saved = self.create_film(ctx, script, Some(seconds)).await?;
        let mut usage = Usage::default();
        for call in &calls {
            usage.add(&call.usage);
        }
        Ok(Written {
            saved,
            model: model.name().to_string(),
            attempts: calls.len() as u32,
            usage,
            millis: calls.iter().map(|call| call.millis).sum(),
            calls,
        })
    }
}
