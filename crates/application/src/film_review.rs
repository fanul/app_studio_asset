//! Looking at a film after it is written, and putting right what the look finds: the
//! review a viewer would give it, sentences that were cut across shots, and chapters
//! whose pictures do not show what their captions say.
//!
//! Putting a chapter right never touches its words. The captions were written from
//! notes and checked; a model that restages a chapter is given them and gives them
//! back unchanged, and the code holds it to that.

use crate::error::{AppError, AppResult};
use crate::films::claim_slug;
use crate::long_films::{converse_again, not_json};
use crate::ports::{Change, Files, Store, TextModel, Usage};
use crate::recipes::Written;
use crate::{Ctx, Saved, Studio, audit, new_id, now};
use domain::film::{self, CastOption, Review, ScriptCast};
use domain::film_plan::{self, CastLine, ChapterBrief};
use domain::manifest::{Asset, CastMember, Film};
use domain::validation::blocks_release;
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

/// How one chapter of a film reads.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ChapterReview {
    pub title: String,
    pub shot: usize,
    pub shots: usize,
    pub flagged: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct FilmReview {
    #[serde(flatten)]
    pub review: Review,
    /// The cast ids taken to be presenters.
    pub guides: Vec<String>,
    pub chapters: Vec<ChapterReview>,
}

/// The first and one-past-the-last shot of every chapter; a film without chapters is
/// one chapter.
fn chapter_bounds(film: &Film) -> Vec<(usize, usize)> {
    if film.chapters.is_empty() {
        return vec![(0, film.shots.len())];
    }
    let starts: Vec<usize> = film.chapters.iter().map(|chapter| chapter.shot).collect();
    starts
        .iter()
        .enumerate()
        .map(|(index, &start)| {
            let end = starts.get(index + 1).copied().unwrap_or(film.shots.len());
            (start, end)
        })
        .collect()
}

impl<S: Store, F: Files> Studio<S, F> {
    async fn film_of(&self, id: &str) -> AppResult<(Asset, Film)> {
        let asset = self.live_asset(id).await?;
        let film = asset
            .film
            .clone()
            .ok_or_else(|| AppError::Invalid("this asset is not a film".to_string()))?;
        Ok((asset, film))
    }

    /// Who presents a film. A cast member marked as a guide does. In a film written
    /// before guides were marked, the characters of a film in chapters do, as long as
    /// it has objects too: an explainer is presented, a story is acted.
    async fn film_guides(&self, film: &Film, assets: &BTreeMap<String, Asset>) -> Vec<String> {
        let marked: Vec<String> = film
            .cast
            .iter()
            .filter(|member| member.guide)
            .map(|member| member.id.clone())
            .collect();
        if !marked.is_empty() || film.chapters.is_empty() {
            return marked;
        }
        let character = |member: &&CastMember| {
            assets
                .get(&member.asset_id)
                .is_some_and(|asset| asset.character.is_some())
        };
        let characters: Vec<String> = film
            .cast
            .iter()
            .filter(character)
            .map(|member| member.id.clone())
            .collect();
        if characters.len() == film.cast.len() {
            Vec::new()
        } else {
            characters
        }
    }

    async fn assets_by_id(&self) -> AppResult<BTreeMap<String, Asset>> {
        Ok(self
            .store
            .assets()
            .await?
            .into_iter()
            .map(|stored| (stored.asset.id.clone(), stored.asset))
            .collect())
    }

    /// How a film reads to a viewer, shot by shot and chapter by chapter.
    pub async fn review_film(&self, id: &str) -> AppResult<FilmReview> {
        let (asset, film) = self.film_of(id).await?;
        let assets = self.assets_by_id().await?;
        let guides = self.film_guides(&film, &assets).await;
        let review = film::review(&film, &guides);
        let mut flagged: Vec<usize> = review.findings.iter().map(|f| f.shot).collect();
        flagged.dedup();
        let chapters = chapter_bounds(&film)
            .into_iter()
            .enumerate()
            .map(|(index, (start, end))| ChapterReview {
                title: film
                    .chapters
                    .get(index)
                    .map_or_else(|| asset.name.clone(), |chapter| chapter.title.clone()),
                shot: start,
                shots: end - start,
                flagged: flagged
                    .iter()
                    .filter(|shot| (start..end).contains(shot))
                    .count(),
            })
            .collect();
        Ok(FilmReview {
            review,
            guides,
            chapters,
        })
    }

    /// Puts sentences back together that were cut across shots. No word changes.
    pub async fn mend_film_captions(&self, ctx: &Ctx, id: &str) -> AppResult<(Saved, usize)> {
        let (mut asset, mut film) = self.film_of(id).await?;
        let changed = film::mend_captions(&mut film);
        if changed == 0 {
            return Ok((self.saved(asset).await?, 0));
        }
        asset.film = Some(film);
        self.prepare(&mut asset).await?;
        self.store
            .commit(vec![
                Change::PutAsset(asset.clone()),
                audit(
                    ctx,
                    "film.mend",
                    "asset",
                    id,
                    json!({ "captions": changed }),
                ),
            ])
            .await?;
        Ok((self.saved(asset).await?, changed))
    }

    /// Has `model` stage one chapter of a film again: new pictures for the same words.
    /// The chapter may bring a few objects of its own; they are stored with the film in
    /// one transaction, and the chapter's captions and timing stay exactly as they were.
    pub async fn restage_chapter<M: TextModel>(
        &self,
        ctx: &Ctx,
        model: &M,
        id: &str,
        chapter: usize,
    ) -> AppResult<Written> {
        let (asset, film) = self.film_of(id).await?;
        let bounds = chapter_bounds(&film);
        let Some(&(start, end)) = bounds.get(chapter) else {
            return Err(AppError::Invalid(format!(
                "the film has {} chapters",
                bounds.len()
            )));
        };
        let fixed = film.shots[start..end].to_vec();
        let assets = self.assets_by_id().await?;
        let guides = self.film_guides(&film, &assets).await;
        let options = self.cast_options().await?;
        let library: Vec<CastOption> = options.iter().map(|(option, _)| option.clone()).collect();

        // The film's cast, without what this chapter brought the last time it was staged.
        let own = film_plan::chapter_cast_id(chapter, "");
        let kept: Vec<&CastMember> = film
            .cast
            .iter()
            .filter(|member| !member.id.starts_with(&own))
            .collect();
        let named = |member: &CastMember| {
            assets
                .get(&member.asset_id)
                .map(|asset| (asset.name.clone(), asset.slug.clone()))
                .unwrap_or_default()
        };
        let size = |member: &CastMember| if member.size > 0.0 { member.size } else { 2.0 };
        let lines: Vec<CastLine> = kept
            .iter()
            .map(|member| CastLine {
                id: member.id.clone(),
                size: size(member),
                guide: guides.contains(&member.id),
                what: named(member).0,
                note: member.note.clone(),
            })
            .collect();
        let shared: Vec<ScriptCast> = kept
            .iter()
            .map(|member| ScriptCast {
                id: member.id.clone(),
                uses: named(member).1,
                size: size(member),
                role: if guides.contains(&member.id) {
                    "guide".to_string()
                } else {
                    String::new()
                },
                ..ScriptCast::default()
            })
            .collect();

        let title = film
            .chapters
            .get(chapter)
            .map_or_else(|| asset.name.clone(), |part| part.title.clone());
        let brief = ChapterBrief {
            film: &asset.name,
            logline: &film.logline,
            number: chapter + 1,
            count: bounds.len(),
            title: &title,
            about: "",
            seconds: fixed.iter().map(|shot| shot.seconds).sum(),
            points: &[],
            before: None,
            fixed: Some(&fixed),
        };
        let stage = format!("restage {}", chapter + 1);
        let (draft, calls) = converse_again(
            model,
            &stage,
            &film_plan::chapter_prompt(&brief, &lines),
            |answer| {
                let mut draft = film_plan::parse_chapter(answer).ok_or_else(|| not_json(&stage))?;
                if let Some(issue) = film_plan::hold_to(&mut draft, &fixed) {
                    return Err(vec![issue]);
                }
                let found = film_plan::check_chapter(&brief, &shared, &draft, &library);
                if blocks_release(&found) {
                    Err(found)
                } else {
                    Ok(draft)
                }
            },
        )
        .await?;
        let draft = film_plan::chapter_for_film(chapter, draft.map_err(AppError::Validation)?);

        // The model took minutes. The film is read again now, so that whatever was
        // stored in the meantime (another chapter staged, a caption mended) is kept and
        // only this chapter's shots are replaced.
        let (mut asset, film) = self.film_of(id).await?;
        let same_words = chapter_bounds(&film).get(chapter) == Some(&(start, end))
            && film.shots[start..end]
                .iter()
                .zip(&fixed)
                .all(|(now, then)| now.caption == then.caption && now.seconds == then.seconds);
        if !same_words {
            return Err(AppError::Invalid(
                "the chapter was changed while it was being staged; stage it again".to_string(),
            ));
        }
        let kept: Vec<&CastMember> = film
            .cast
            .iter()
            .filter(|member| !member.id.starts_with(&own))
            .collect();

        let mut taken: Vec<String> = assets.values().map(|asset| asset.slug.clone()).collect();
        let mut changes = Vec::new();
        let mut brought = Vec::new();
        let mut cast: Vec<CastMember> = kept
            .into_iter()
            .cloned()
            .map(|mut member| {
                member.guide = guides.contains(&member.id);
                member
            })
            .collect();
        for member in &draft.cast {
            let asset_id = match &member.recipe {
                Some(recipe) => {
                    let mut recipe = recipe.clone();
                    recipe.author = model.name().to_string();
                    let mut made = domain::recipes::build(&recipe, new_id(), &now());
                    made.slug = claim_slug(&mut taken, &made.slug);
                    self.prepare(&mut made).await?;
                    brought.push(made.slug.clone());
                    let id = made.id.clone();
                    changes.push(Change::PutAsset(made));
                    id
                }
                None => options
                    .iter()
                    .find(|(option, _)| option.slug == member.uses.trim())
                    .map(|(_, id)| id.clone())
                    .unwrap_or_default(),
            };
            cast.push(CastMember {
                id: member.id.clone(),
                asset_id,
                size: member.size,
                guide: false,
                note: member
                    .note
                    .trim()
                    .chars()
                    .take(film::MAX_NOTE_CHARS)
                    .collect(),
            });
        }

        let mut shots = film.shots.clone();
        let opened_with = shots[start].transition.clone();
        shots.splice(start..end, draft.shots);
        shots[start].transition = opened_with;
        asset.film = Some(Film {
            cast,
            shots,
            ..film
        });
        self.prepare(&mut asset).await?;
        changes.push(Change::PutAsset(asset.clone()));
        changes.push(audit(
            ctx,
            "film.restage",
            "asset",
            id,
            json!({ "chapter": chapter + 1, "shots": end - start, "new_cast": brought, "model": model.name() }),
        ));
        self.store.commit(changes).await?;
        let saved = self.saved(asset).await?;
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
