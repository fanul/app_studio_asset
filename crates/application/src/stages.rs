//! Stage planning: store, simulate and export stages.

use crate::error::{AppError, AppResult};
use crate::export::Exported;
use crate::ports::{Change, Files, Store};
use crate::{Ctx, Studio, audit, new_id, now};
use domain::export;
use domain::manifest::Asset;
use domain::stage::{self, STAGE_SCHEMA_VERSION, Simulation, Stage};
use domain::staging;
use domain::validation::{Issue, Severity};
use serde::Serialize;
use serde_json::json;

#[derive(Serialize, Clone, Debug)]
pub struct StageSaved {
    pub stage: Stage,
    pub simulation: Simulation,
}

impl<S: Store, F: Files> Studio<S, F> {
    async fn live_stage(&self, id: &str) -> AppResult<Stage> {
        match self.store.stage(id).await? {
            Some(stored) if stored.deleted_at.is_none() => Ok(stored.stage),
            _ => Err(AppError::NotFound(format!("stage {id}"))),
        }
    }

    /// The live assets a stage places, deduplicated.
    async fn stage_assets(&self, stage: &Stage) -> AppResult<Vec<Asset>> {
        let mut ids: Vec<&String> = stage
            .actors
            .iter()
            .map(|a| &a.asset_id)
            .chain(stage.obstacles.iter().map(|o| &o.asset_id))
            .collect();
        ids.sort();
        ids.dedup();
        let mut assets = Vec::new();
        for id in ids {
            if let Some(stored) = self.store.asset(id).await?
                && stored.deleted_at.is_none()
            {
                assets.push(stored.asset);
            }
        }
        Ok(assets)
    }

    /// Runs the deterministic simulation. Works on unsaved stages too, so the editor can
    /// preview an edit before it is stored.
    pub async fn simulate(&self, stage: &Stage) -> AppResult<Simulation> {
        let assets = self.stage_assets(stage).await?;
        Ok(stage::simulate(
            stage,
            &staging::capabilities(stage, &assets),
        )?)
    }

    pub async fn stages(&self) -> AppResult<Vec<Stage>> {
        let mut stages: Vec<Stage> = self
            .store
            .stages()
            .await?
            .into_iter()
            .filter(|stored| stored.deleted_at.is_none())
            .map(|stored| stored.stage)
            .collect();
        stages.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(stages)
    }

    pub async fn stage(&self, id: &str) -> AppResult<StageSaved> {
        let stage = self.live_stage(id).await?;
        let simulation = self.simulate(&stage).await?;
        Ok(StageSaved { stage, simulation })
    }

    pub async fn create_stage(&self, ctx: &Ctx, name: &str) -> AppResult<StageSaved> {
        let timestamp = now();
        let stage = Stage {
            id: new_id(),
            name: name.trim().to_string(),
            created_at: timestamp.clone(),
            updated_at: timestamp,
            ..Stage::default()
        };
        self.store_stage(ctx, "stage.create", stage).await
    }

    /// Validates, pins asset versions, records the final state and stores the stage.
    async fn store_stage(
        &self,
        ctx: &Ctx,
        action: &str,
        mut stage: Stage,
    ) -> AppResult<StageSaved> {
        stage.schema_version = STAGE_SCHEMA_VERSION;
        stage.updated_at = now();
        let assets = self.stage_assets(&stage).await?;
        let version_of = |id: &str| {
            assets
                .iter()
                .find(|asset| asset.id == id)
                .map(|asset| asset.version)
        };
        for actor in &mut stage.actors {
            actor.asset_version = version_of(&actor.asset_id).unwrap_or(actor.asset_version);
        }
        for obstacle in &mut stage.obstacles {
            obstacle.asset_version =
                version_of(&obstacle.asset_id).unwrap_or(obstacle.asset_version);
        }
        let simulation = stage::simulate(&stage, &staging::capabilities(&stage, &assets))?;
        stage.final_state = Some(simulation.final_state());
        let detail = json!({ "version": stage.version, "ticks": simulation.total_ticks, "digest": simulation.digest });
        self.store
            .commit(vec![
                Change::PutStage(stage.clone()),
                audit(ctx, action, "stage", &stage.id, detail),
            ])
            .await?;
        Ok(StageSaved { stage, simulation })
    }

    /// Autosave of an edited stage.
    pub async fn update_stage(
        &self,
        ctx: &Ctx,
        id: &str,
        incoming: Stage,
    ) -> AppResult<StageSaved> {
        let stored = self.live_stage(id).await?;
        let stage = Stage {
            id: stored.id,
            version: stored.version,
            created_at: stored.created_at,
            ..incoming
        };
        self.store_stage(ctx, "stage.update", stage).await
    }

    /// Explicit save: a new stage version.
    pub async fn save_stage(&self, ctx: &Ctx, id: &str) -> AppResult<StageSaved> {
        let mut stage = self.live_stage(id).await?;
        stage.version += 1;
        self.store_stage(ctx, "stage.save", stage).await
    }

    pub async fn delete_stage(&self, ctx: &Ctx, id: &str) -> AppResult<()> {
        self.live_stage(id).await?;
        let changes = vec![
            Change::SetStageDeleted {
                id: id.to_string(),
                deleted_at: Some(now()),
            },
            audit(ctx, "stage.delete", "stage", id, json!({})),
        ];
        Ok(self.store.commit(changes).await?)
    }

    /// Exports the stage with the assets it uses as one standalone crate. Blocked while
    /// any of those assets has a quality-gate error.
    pub async fn export_stage(&self, ctx: &Ctx, id: &str) -> AppResult<Exported> {
        let stage = self.live_stage(id).await?;
        let mut bundled = Vec::new();
        let mut errors: Vec<Issue> = Vec::new();
        let mut warnings: Vec<Issue> = Vec::new();
        for asset in self.stage_assets(&stage).await? {
            for mut issue in self.issues(&asset).await? {
                issue.field = format!("{}: {}", asset.name, issue.field);
                if issue.severity == Severity::Error {
                    errors.push(issue)
                } else {
                    warnings.push(issue)
                }
            }
            let media = self.media_blobs(&asset).await?;
            bundled.push((asset, media));
        }
        if !errors.is_empty() {
            return Err(AppError::Validation(errors));
        }
        let package = export::stage_package(&stage, &bundled)?;
        let exported = self.write_package(&package, warnings).await?;
        let detail = json!({ "path": exported.path, "version": stage.version, "checksum": exported.checksum });
        self.store
            .commit(vec![audit(ctx, "stage.export", "stage", id, detail)])
            .await?;
        Ok(exported)
    }
}
