//! Character-item attachment presets.

use crate::error::{AppError, AppResult};
use crate::ports::{Change, Files, Store};
use crate::{Ctx, Saved, Studio, audit, new_id};
use domain::manifest::Transform;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct AttachRequest {
    pub item_asset_id: String,
    /// Character slot id, e.g. `right-hand`.
    pub slot: String,
    /// Item anchor or grip id.
    pub anchor: String,
    pub offset: Transform,
}

impl<S: Store, F: Files> Studio<S, F> {
    /// Fits an item to a character slot. Rig compatibility, slot and anchor are checked by
    /// the domain; the offset is stored as an attachment preset on the character manifest.
    pub async fn attach(
        &self,
        ctx: &Ctx,
        character_id: &str,
        request: AttachRequest,
    ) -> AppResult<Saved> {
        let mut character = self.live_asset(character_id).await?;
        let item = self.live_asset(&request.item_asset_id).await?;
        let attachment = domain::relations::attach_item(
            &mut character,
            &item,
            new_id(),
            &request.slot,
            &request.anchor,
            request.offset,
        )?;
        self.prepare(&mut character).await?;
        let detail = json!({ "item_asset_id": item.id, "slot": attachment.slot, "anchor": attachment.anchor, "clipping": attachment.clipping });
        let changes = vec![
            Change::PutAsset(character.clone()),
            audit(ctx, "relation.attach", "asset", character_id, detail),
        ];
        self.store.commit(changes).await?;
        self.saved(character).await
    }

    pub async fn detach(
        &self,
        ctx: &Ctx,
        character_id: &str,
        attachment_id: &str,
    ) -> AppResult<Saved> {
        let mut character = self.live_asset(character_id).await?;
        let before = character.attachments.len();
        character
            .attachments
            .retain(|attachment| attachment.id != attachment_id);
        if character.attachments.len() == before {
            return Err(AppError::NotFound(format!("attachment {attachment_id}")));
        }
        self.prepare(&mut character).await?;
        let changes = vec![
            Change::PutAsset(character.clone()),
            audit(
                ctx,
                "relation.detach",
                "asset",
                character_id,
                json!({ "attachment_id": attachment_id }),
            ),
        ];
        self.store.commit(changes).await?;
        self.saved(character).await
    }
}
