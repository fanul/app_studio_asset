//! Relations between assets: Character equips Item, wears Outfit, uses Pose; Item
//! attaches to a Character slot; Asset depends on Style Guide; Variant derives from Asset.

use crate::manifest::{
    Anchor, Asset, Attachment, CharacterProfile, Dependency, ItemProfile, Rect, RelationKind, Slot,
    Transform,
};
use crate::{characters, items};
use std::collections::BTreeMap;

/// Share of the item's area that may sit inside the body silhouette before it counts as clipping.
const CLIPPING_THRESHOLD: f64 = 0.5;

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum RelationError {
    #[error("only a character can equip items")]
    NotACharacter,
    #[error("this asset type cannot be attached to a character")]
    NotAttachable,
    #[error("the character has no slot `{0}`")]
    UnknownSlot(String),
    #[error("the item has no anchor `{0}`")]
    UnknownAnchor(String),
    #[error("item supports rigs {item_rigs:?} but the character uses `{character_rig}`")]
    IncompatibleRig {
        item_rigs: Vec<String>,
        character_rig: String,
    },
}

/// An empty rig list means the item is rig-agnostic.
pub fn rig_compatible(character: &CharacterProfile, item: &ItemProfile) -> bool {
    item.compatible_rigs.is_empty() || item.compatible_rigs.contains(&character.rig)
}

pub fn pose_compatible(character: &CharacterProfile, item: &ItemProfile) -> bool {
    item.compatible_poses.is_empty()
        || item
            .compatible_poses
            .iter()
            .any(|pose| character.allowed_poses.contains(pose))
}

/// Where the item lands in the character's normalized box (the box is `height_units` on
/// each side). Rotation is ignored: an axis-aligned estimate is enough to flag clipping.
pub fn placement(
    character: &CharacterProfile,
    item: &ItemProfile,
    slot: &Slot,
    anchor: &Anchor,
    offset: &Transform,
) -> Rect {
    let height = if character.height_units > 0.0 {
        character.height_units
    } else {
        1.0
    };
    let width = item.dimensions.width * offset.scale / height;
    let item_height = item.dimensions.height * offset.scale / height;
    Rect {
        x: slot.position.x + offset.x / height - anchor.position.x * width,
        y: slot.position.y + offset.y / height - anchor.position.y * item_height,
        width,
        height: item_height,
    }
}

pub fn is_clipping(
    character: &CharacterProfile,
    item: &ItemProfile,
    slot: &Slot,
    anchor: &Anchor,
    offset: &Transform,
) -> bool {
    let Some(body) = &character.body_bounds else {
        return false;
    };
    let placed = placement(character, item, slot, anchor, offset);
    placed.area() > 0.0 && placed.overlap_area(body) / placed.area() > CLIPPING_THRESHOLD
}

/// Fits an item to a character slot and stores the attachment preset on the character.
/// Re-attaching to the same slot replaces the previous preset for that slot.
pub fn attach_item(
    character: &mut Asset,
    item: &Asset,
    attachment_id: String,
    slot_id: &str,
    anchor_id: &str,
    offset: Transform,
) -> Result<Attachment, RelationError> {
    let profile = character
        .character
        .as_ref()
        .ok_or(RelationError::NotACharacter)?;
    let item_profile = item.item.as_ref().ok_or(RelationError::NotAttachable)?;
    let slot = characters::find_slot(profile, slot_id)
        .ok_or_else(|| RelationError::UnknownSlot(slot_id.to_string()))?;
    let anchor = items::find_anchor(item_profile, anchor_id)
        .ok_or_else(|| RelationError::UnknownAnchor(anchor_id.to_string()))?;
    if !rig_compatible(profile, item_profile) {
        return Err(RelationError::IncompatibleRig {
            item_rigs: item_profile.compatible_rigs.clone(),
            character_rig: profile.rig.clone(),
        });
    }
    let attachment = Attachment {
        id: attachment_id,
        item_asset_id: item.id.clone(),
        item_version: item.version,
        slot: slot_id.to_string(),
        anchor: anchor_id.to_string(),
        offset,
        clipping: is_clipping(profile, item_profile, slot, anchor, &offset),
    };
    character
        .attachments
        .retain(|existing| existing.slot != slot_id);
    character.attachments.push(attachment.clone());
    Ok(attachment)
}

/// Recomputes everything derived from relations: clipping flags, pinned item versions
/// and the dependency list. `related` holds the live assets this one points at.
pub fn refresh(asset: &mut Asset, related: &BTreeMap<String, Asset>) {
    if let Some(profile) = &asset.character {
        for attachment in &mut asset.attachments {
            let Some(item) = related.get(&attachment.item_asset_id) else {
                continue;
            };
            attachment.item_version = item.version;
            if let Some(item_profile) = &item.item
                && let Some(slot) = characters::find_slot(profile, &attachment.slot)
                && let Some(anchor) = items::find_anchor(item_profile, &attachment.anchor)
            {
                attachment.clipping =
                    is_clipping(profile, item_profile, slot, anchor, &attachment.offset);
            }
        }
    } else {
        asset.attachments.clear();
    }

    // Derived relations are rebuilt; hand-declared ones (uses_pose, attaches_to) are kept.
    let mut dependencies: Vec<Dependency> = asset
        .dependencies
        .iter()
        .filter(|dependency| {
            matches!(
                dependency.kind,
                RelationKind::UsesPose | RelationKind::AttachesTo
            )
        })
        .cloned()
        .collect();
    let mut add = |asset_id: &str, kind: RelationKind| {
        dependencies.push(Dependency {
            asset_id: asset_id.to_string(),
            version: 0,
            kind,
        });
    };
    for attachment in &asset.attachments {
        add(&attachment.item_asset_id, RelationKind::Equips);
    }
    if let Some(profile) = &asset.character {
        for slot in profile.outfit_slots.iter().chain(&profile.accessory_slots) {
            if let Some(worn) = &slot.equipped_asset_id {
                add(worn, RelationKind::Wears);
            }
        }
    }
    if let Some(film) = &asset.film {
        for member in &film.cast {
            add(&member.asset_id, RelationKind::Features);
        }
    }
    if let Some(style_guide) = &asset.style_guide_id {
        add(style_guide, RelationKind::StyleGuide);
    }
    if let Some(parent) = &asset.parent_asset_id {
        add(parent, RelationKind::DerivesFrom);
    }
    for dependency in &mut dependencies {
        if let Some(target) = related.get(&dependency.asset_id) {
            dependency.version = target.version;
        }
    }
    dependencies
        .retain(|dependency| !dependency.asset_id.is_empty() && dependency.asset_id != asset.id);
    dependencies.sort_by(|a, b| (&a.asset_id, a.kind).cmp(&(&b.asset_id, b.kind)));
    dependencies.dedup_by(|a, b| a.asset_id == b.asset_id && a.kind == b.kind);
    asset.dependencies = dependencies;
}

/// Ids of every asset this manifest refers to (before `refresh` has rebuilt dependencies).
pub fn referenced_ids(asset: &Asset) -> Vec<String> {
    let mut ids: Vec<String> = asset
        .dependencies
        .iter()
        .map(|dependency| dependency.asset_id.clone())
        .collect();
    ids.extend(
        asset
            .attachments
            .iter()
            .map(|attachment| attachment.item_asset_id.clone()),
    );
    if let Some(profile) = &asset.character {
        ids.extend(
            profile
                .outfit_slots
                .iter()
                .chain(&profile.accessory_slots)
                .filter_map(|slot| slot.equipped_asset_id.clone()),
        );
    }
    if let Some(film) = &asset.film {
        ids.extend(film.cast.iter().map(|member| member.asset_id.clone()));
    }
    ids.extend(asset.style_guide_id.clone());
    ids.extend(asset.parent_asset_id.clone());
    ids.retain(|id| !id.is_empty() && *id != asset.id);
    ids.sort();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::new_asset;
    use crate::manifest::{AssetType, Vec2};

    fn pair() -> (Asset, Asset) {
        let character = new_asset("c".into(), AssetType::Character, "Hero", "now");
        let mut item = new_asset("i".into(), AssetType::Item, "Sword", "now");
        let profile = item.item.as_mut().unwrap();
        profile.dimensions.width = 0.1;
        profile.dimensions.height = 0.9;
        profile.grip_anchors.push(Anchor {
            id: "right-hand".into(),
            position: Vec2 { x: 0.5, y: 0.9 },
            rotation: 0.0,
        });
        (character, item)
    }

    #[test]
    fn attaches_item_to_hand_slot_with_saved_offset() {
        let (mut character, item) = pair();
        let offset = Transform {
            x: 0.02,
            y: -0.01,
            rotation: 15.0,
            scale: 1.1,
        };
        let attachment = attach_item(
            &mut character,
            &item,
            "a1".into(),
            "right-hand",
            "right-hand",
            offset,
        )
        .unwrap();
        assert_eq!(character.attachments, vec![attachment.clone()]);
        assert_eq!(attachment.offset, offset);
        assert!(!attachment.clipping);

        let related = BTreeMap::from([(item.id.clone(), item.clone())]);
        refresh(&mut character, &related);
        assert_eq!(
            character.dependencies,
            vec![Dependency {
                asset_id: "i".into(),
                version: 0,
                kind: RelationKind::Equips
            }]
        );

        // Same slot again replaces the preset instead of stacking a second item in one hand.
        attach_item(
            &mut character,
            &item,
            "a2".into(),
            "right-hand",
            "right-hand",
            Transform::default(),
        )
        .unwrap();
        assert_eq!(character.attachments.len(), 1);
    }

    #[test]
    fn rejects_incompatible_rig_and_unknown_points() {
        let (mut character, mut item) = pair();
        assert_eq!(
            attach_item(
                &mut character,
                &item,
                "a".into(),
                "tail",
                "right-hand",
                Transform::default()
            ),
            Err(RelationError::UnknownSlot("tail".into()))
        );
        assert_eq!(
            attach_item(
                &mut character,
                &item,
                "a".into(),
                "right-hand",
                "hilt",
                Transform::default()
            ),
            Err(RelationError::UnknownAnchor("hilt".into()))
        );
        item.item.as_mut().unwrap().compatible_rigs = vec!["quadruped-v1".into()];
        assert!(matches!(
            attach_item(
                &mut character,
                &item,
                "a".into(),
                "right-hand",
                "right-hand",
                Transform::default()
            ),
            Err(RelationError::IncompatibleRig { .. })
        ));
    }

    #[test]
    fn flags_clipping_when_item_sits_inside_the_body() {
        let (mut character, mut item) = pair();
        let profile = item.item.as_mut().unwrap();
        profile.dimensions.width = 0.4;
        profile.dimensions.height = 0.4;
        profile.attachment_anchors.push(Anchor {
            id: "center".into(),
            position: Vec2 { x: 0.5, y: 0.5 },
            rotation: 0.0,
        });
        let attachment = attach_item(
            &mut character,
            &item,
            "a".into(),
            "torso",
            "center",
            Transform::default(),
        )
        .unwrap();
        assert!(attachment.clipping);
    }
}
