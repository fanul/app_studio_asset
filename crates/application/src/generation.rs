//! Generate, review (approve / reject / promote / regenerate) and scoped randomize.
//!
//! A generated draft is always a `Candidate` first. It reaches an asset only through
//! `domain::generation::merge_candidate`, which is where scope and locks are enforced.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store};
use crate::{Ctx, Saved, Studio, audit, mock_provider, new_id, now};
use domain::assets;
use domain::generation::{
    COMPONENTS, Candidate, CandidateStatus, GenerateRequest, PromptRequest, Scope, compose_prompt,
    merge_candidate,
};
use domain::manifest::{
    Asset, PromptRecord, ProviderMetadata, ReferenceImage, Source, Variant, View,
};
use domain::versioning::{self, SnapshotReason};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_CANDIDATES: u32 = 4;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct RandomizeRequest {
    pub scope: Scope,
    pub component: Option<String>,
    pub seed: Option<u32>,
}

struct Draft {
    proposed: Asset,
    composed_prompt: String,
    changed: Vec<String>,
    skipped_locked: Vec<String>,
}

fn title_from_prompt(request: &GenerateRequest) -> String {
    let words: Vec<String> = request
        .prompt
        .split_whitespace()
        .take(4)
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect();
    if words.is_empty() {
        format!("Generated {}", request.asset_type.as_str())
    } else {
        words.join(" ")
    }
}

impl<S: Store, F: Files> Studio<S, F> {
    /// Renders and stores the six turnaround views of a manifest.
    async fn render_views(&self, asset: &mut Asset) -> AppResult<()> {
        let mut images = Vec::new();
        for view in View::ALL {
            let svg = mock_provider::render(asset, *view);
            let file = domain::media::inspect(
                &format!("{}-{}.svg", asset.slug, view.as_str()),
                svg.as_bytes(),
            )?;
            self.files
                .put_media(&file.file_name(), svg.as_bytes())
                .await?;
            images.push(ReferenceImage { view: *view, file });
        }
        asset.thumbnail = images.first().map(|image| image.file.clone());
        asset.reference_images = images;
        Ok(())
    }

    /// One proposal for `base`: provider output, cut down to scope and locks, with images
    /// and provenance attached.
    async fn draft(&self, base: &Asset, request: &GenerateRequest, seed: u32) -> AppResult<Draft> {
        let mut working = base.clone();
        let known = |key: &String| COMPONENTS.iter().any(|component| component.key == key);
        working
            .locks
            .extend(request.locks.iter().filter(|key| known(key)).cloned());
        working.locks.sort();
        working.locks.dedup();
        if request.style_guide_id.is_some() {
            working.style_guide_id = request.style_guide_id.clone();
        }

        let raw = mock_provider::propose(&working, &request.prompt, seed);
        let merge = merge_candidate(&working, &raw, request.scope, request.component.as_deref())?;
        let mut proposed = merge.asset;
        let images_locked = working.locks.iter().any(|lock| lock == "images");
        let images_in_scope = request.scope != Scope::Component
            || request.component.as_deref() == Some("images")
            || !merge.changed.is_empty();
        if !images_locked && images_in_scope {
            self.render_views(&mut proposed).await?;
        }

        let related = self.related(&proposed).await?;
        let dependencies: Vec<&Asset> = related.values().collect();
        let prompt_request = PromptRequest {
            request: request.prompt.clone(),
            pose_state: request.pose_state.clone(),
            view: request.view,
            output_constraints: "single subject, centred, transparent background".to_string(),
            negative_prompt: request.negative_prompt.clone(),
        };
        let composed_prompt = compose_prompt(&proposed, &dependencies, &prompt_request);

        let mut parameters = BTreeMap::from([
            (
                "scope".to_string(),
                format!("{:?}", request.scope).to_lowercase(),
            ),
            ("locks".to_string(), working.locks.join(",")),
        ]);
        if let Some(component) = &request.component {
            parameters.insert("component".to_string(), component.clone());
        }
        if !request.reference_images.is_empty() {
            let hashes: Vec<&str> = request
                .reference_images
                .iter()
                .map(|file| file.sha256.as_str())
                .collect();
            parameters.insert("reference_images".to_string(), hashes.join(","));
        }
        proposed.seed = Some(seed);
        if !request.negative_prompt.trim().is_empty() {
            proposed.negative_prompt = request.negative_prompt.trim().to_string();
        }
        proposed.model_provider_metadata = Some(ProviderMetadata {
            provider: mock_provider::PROVIDER.into(),
            model: mock_provider::MODEL.into(),
            parameters: parameters.clone(),
        });
        proposed.prompt_history.push(PromptRecord {
            prompt: request.prompt.clone(),
            negative_prompt: request.negative_prompt.clone(),
            composed_prompt: composed_prompt.clone(),
            seed,
            model: mock_provider::MODEL.into(),
            parameters,
            created_at: now(),
        });
        Ok(Draft {
            proposed,
            composed_prompt,
            changed: merge.changed,
            skipped_locked: merge.skipped_locked,
        })
    }

    /// The asset a request generates for: the stored one, or a fresh draft.
    async fn generation_base(&self, request: &GenerateRequest) -> AppResult<Asset> {
        match &request.asset_id {
            Some(id) => self.live_asset(id).await,
            None => {
                let mut base = assets::new_asset(
                    new_id(),
                    request.asset_type,
                    &title_from_prompt(request),
                    &now(),
                );
                base.slug = self.unique_slug(&base.slug, &base.id).await?;
                Ok(base)
            }
        }
    }

    pub async fn generate(&self, ctx: &Ctx, request: GenerateRequest) -> AppResult<Vec<Candidate>> {
        if request.prompt.chars().count() > 2000 {
            return Err(AppError::Invalid(
                "prompt is longer than 2000 characters".into(),
            ));
        }
        let base = self.generation_base(&request).await?;
        let count = request.variants.clamp(1, MAX_CANDIDATES);
        let mut candidates = Vec::new();
        let mut changes = Vec::new();
        for offset in 0..count {
            let seed = request.seed.wrapping_add(offset);
            let draft = self.draft(&base, &request, seed).await?;
            let candidate = Candidate {
                id: new_id(),
                asset_id: request.asset_id.clone(),
                request: request.clone(),
                seed,
                model: mock_provider::MODEL.to_string(),
                composed_prompt: draft.composed_prompt,
                proposed: draft.proposed,
                changed: draft.changed,
                skipped_locked: draft.skipped_locked,
                status: CandidateStatus::Pending,
                created_at: now(),
            };
            changes.push(Change::PutCandidate(candidate.clone()));
            candidates.push(candidate);
        }
        let detail = json!({ "asset_id": request.asset_id, "seed": request.seed, "count": count, "model": mock_provider::MODEL });
        changes.push(audit(
            ctx,
            "generation.generate",
            "candidate",
            &candidates[0].id,
            detail,
        ));
        self.store.commit(changes).await?;
        Ok(candidates)
    }

    pub async fn candidates(&self, asset_id: Option<&str>) -> AppResult<Vec<Candidate>> {
        Ok(self.store.candidates(asset_id).await?)
    }

    async fn pending_candidate(&self, id: &str) -> AppResult<Candidate> {
        let candidate = self
            .store
            .candidate(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("candidate {id}")))?;
        if candidate.status != CandidateStatus::Pending {
            return Err(AppError::Invalid(
                "this candidate was already reviewed".into(),
            ));
        }
        Ok(candidate)
    }

    /// Applies a proposal to the current asset state. Locks are checked again here, against
    /// the asset as it is now plus the locks of the request, so a lock added after
    /// generating still holds and a field locked for the run is not rolled back.
    fn apply(current: &Asset, proposed: &Asset, request: &GenerateRequest) -> AppResult<Asset> {
        let mut guarded = current.clone();
        guarded.locks.extend(request.locks.iter().cloned());
        let merged = merge_candidate(
            &guarded,
            proposed,
            request.scope,
            request.component.as_deref(),
        )?
        .asset;
        let mut asset = merge_candidate(&merged, proposed, Scope::Component, Some("images"))?.asset;
        asset.locks = current.locks.clone();
        asset.seed = proposed.seed;
        asset.negative_prompt = proposed.negative_prompt.clone();
        asset.model_provider_metadata = proposed.model_provider_metadata.clone();
        asset.style_guide_id = proposed.style_guide_id.clone();
        if let Some(record) = proposed.prompt_history.last() {
            asset.prompt_history.push(record.clone());
        }
        Ok(asset)
    }

    /// Approve: the proposal becomes the asset. The previous state is snapshotted first.
    pub async fn approve(&self, ctx: &Ctx, candidate_id: &str) -> AppResult<Saved> {
        let mut candidate = self.pending_candidate(candidate_id).await?;
        candidate.status = CandidateStatus::Approved;
        let mut changes = Vec::new();
        let mut asset = match &candidate.asset_id {
            Some(asset_id) => {
                let current = self.live_asset(asset_id).await?;
                changes.push(Change::PutSnapshot(versioning::snapshot(
                    new_id(),
                    &current,
                    SnapshotReason::PreGenerate,
                    &now(),
                )));
                Self::apply(&current, &candidate.proposed, &candidate.request)?
            }
            None => candidate.proposed.clone(),
        };
        asset.source = Source::Generated;
        self.prepare(&mut asset).await?;
        changes.push(Change::PutAsset(asset.clone()));
        changes.push(Change::PutCandidate(candidate));
        changes.push(audit(
            ctx,
            "generation.approve",
            "asset",
            &asset.id,
            json!({ "candidate_id": candidate_id }),
        ));
        self.store.commit(changes).await?;
        self.saved(asset).await
    }

    /// Promote: keep the proposal as a variant of the asset; the asset itself is unchanged.
    /// Without a base asset there is nothing to derive from, so it becomes a new asset.
    pub async fn promote(&self, ctx: &Ctx, candidate_id: &str) -> AppResult<Saved> {
        let candidate = self.pending_candidate(candidate_id).await?;
        let Some(asset_id) = candidate.asset_id.clone() else {
            return self.approve(ctx, candidate_id).await;
        };
        let mut asset = self.live_asset(&asset_id).await?;
        let applied = Self::apply(&asset, &candidate.proposed, &candidate.request)?;
        let (before, after) = (
            serde_json::to_value(&asset).unwrap_or(Value::Null),
            serde_json::to_value(&applied).unwrap_or(Value::Null),
        );
        let mut overrides = serde_json::Map::new();
        if let (Value::Object(before), Value::Object(after)) = (before, after) {
            for (key, value) in after {
                // Images live on the variant itself; provenance stays with the candidate.
                let own_field = matches!(
                    key.as_str(),
                    "reference_images"
                        | "thumbnail"
                        | "prompt_history"
                        | "seed"
                        | "model_provider_metadata"
                );
                if !own_field && before.get(&key) != Some(&value) {
                    overrides.insert(key, value);
                }
            }
        }
        asset.variants.push(Variant {
            id: new_id(),
            parent_asset_id: asset.id.clone(),
            name: format!("Seed {}", candidate.seed),
            overrides: Value::Object(overrides),
            reference_images: if applied.reference_images == asset.reference_images {
                Vec::new()
            } else {
                applied.reference_images
            },
            prompt: candidate.request.prompt.clone(),
            seed: Some(candidate.seed),
            ..Variant::default()
        });
        if let Some(variant) = asset.variants.last_mut() {
            variant.created_at = now();
        }
        self.prepare(&mut asset).await?;
        let reviewed = Candidate {
            status: CandidateStatus::Promoted,
            ..candidate
        };
        let changes = vec![
            Change::PutAsset(asset.clone()),
            Change::PutCandidate(reviewed),
            audit(
                ctx,
                "generation.promote",
                "asset",
                &asset.id,
                json!({ "candidate_id": candidate_id }),
            ),
        ];
        self.store.commit(changes).await?;
        self.saved(asset).await
    }

    pub async fn reject(&self, ctx: &Ctx, candidate_id: &str) -> AppResult<Candidate> {
        let candidate = Candidate {
            status: CandidateStatus::Rejected,
            ..self.pending_candidate(candidate_id).await?
        };
        let changes = vec![
            Change::PutCandidate(candidate.clone()),
            audit(
                ctx,
                "generation.reject",
                "candidate",
                candidate_id,
                json!({}),
            ),
        ];
        self.store.commit(changes).await?;
        Ok(candidate)
    }

    /// Same request again with fresh seeds; the reviewed candidate is left as it is.
    pub async fn regenerate(&self, ctx: &Ctx, candidate_id: &str) -> AppResult<Vec<Candidate>> {
        let candidate = self
            .store
            .candidate(candidate_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("candidate {candidate_id}")))?;
        let count = candidate.request.variants.clamp(1, MAX_CANDIDATES);
        let request = GenerateRequest {
            seed: candidate.request.seed.wrapping_add(count),
            ..candidate.request
        };
        self.generate(ctx, request).await
    }

    /// Scoped randomize: a generate and approve in one step. Locked components do not move.
    pub async fn randomize(
        &self,
        ctx: &Ctx,
        id: &str,
        request: RandomizeRequest,
    ) -> AppResult<Saved> {
        let current = self.live_asset(id).await?;
        let seed = request
            .seed
            .unwrap_or_else(|| uuid::Uuid::new_v4().as_u128() as u32);
        let generate = GenerateRequest {
            asset_id: Some(id.to_string()),
            asset_type: current.asset_type,
            prompt: current.name.clone(),
            seed,
            variants: 1,
            scope: request.scope,
            component: request.component.clone(),
            ..GenerateRequest::default()
        };
        let draft = self.draft(&current, &generate, seed).await?;
        let mut asset = Self::apply(&current, &draft.proposed, &generate)?;
        self.prepare(&mut asset).await?;
        let detail = json!({ "seed": seed, "changed": draft.changed, "skipped_locked": draft.skipped_locked });
        let changes = vec![
            Change::PutSnapshot(versioning::snapshot(
                new_id(),
                &current,
                SnapshotReason::PreRandomize,
                &now(),
            )),
            Change::PutAsset(asset.clone()),
            audit(ctx, "generation.randomize", "asset", id, detail),
        ];
        self.store.commit(changes).await?;
        self.saved(asset).await
    }

    /// First run only: starter templates so an empty library has something to build from.
    pub async fn seed_templates(&self, ctx: &Ctx) -> AppResult<usize> {
        if !self.store.assets().await?.is_empty() {
            return Ok(0);
        }
        let starters = [
            (
                domain::manifest::AssetType::Character,
                "Humanoid Character",
                "explorer with a scarf",
                11u32,
            ),
            (
                domain::manifest::AssetType::Item,
                "Wooden Crate",
                "wooden crate",
                5,
            ),
            (
                domain::manifest::AssetType::Item,
                "Handheld Sword",
                "short sword",
                9,
            ),
        ];
        let mut changes = Vec::new();
        for (asset_type, name, prompt, seed) in starters {
            let mut base = assets::new_asset(new_id(), asset_type, name, &now());
            base.template = true;
            base.license = "CC0-1.0".to_string();
            base.author = "Asset Studio".to_string();
            let request = GenerateRequest {
                asset_type,
                prompt: prompt.to_string(),
                seed,
                variants: 1,
                ..GenerateRequest::default()
            };
            let mut asset = self.draft(&base, &request, seed).await?.proposed;
            asset.source = Source::Generated;
            asset.version = 1;
            self.prepare(&mut asset).await?;
            changes.push(Change::PutSnapshot(versioning::snapshot(
                new_id(),
                &asset,
                SnapshotReason::Save,
                &now(),
            )));
            changes.push(Change::PutAsset(asset));
        }
        let count = starters.len();
        changes.push(audit(
            ctx,
            "library.seed_templates",
            "library",
            "templates",
            json!({ "count": count }),
        ));
        self.store.commit(changes).await?;
        Ok(count)
    }
}
