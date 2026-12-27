//! Character-specific rules. The data lives in [`CharacterProfile`]; this module owns
//! the defaults and lookups.

use crate::manifest::{CharacterProfile, Rect, Slot, Vec2};

pub const DEFAULT_RIG: &str = "humanoid-v1";

fn slot(id: &str, x: f64, y: f64) -> Slot {
    Slot {
        id: id.to_string(),
        position: Vec2 { x, y },
        equipped_asset_id: None,
    }
}

/// A humanoid starting point: two hand slots, basic outfit and accessory slots.
pub fn default_profile() -> CharacterProfile {
    CharacterProfile {
        height_units: 1.7,
        scale_unit: "m".to_string(),
        rig: DEFAULT_RIG.to_string(),
        hand_slots: vec![
            slot("right-hand", 0.27, 0.56),
            slot("left-hand", 0.73, 0.56),
        ],
        outfit_slots: vec![
            slot("torso", 0.5, 0.45),
            slot("legs", 0.5, 0.75),
            slot("feet", 0.5, 0.95),
        ],
        accessory_slots: vec![slot("head", 0.5, 0.1), slot("back", 0.5, 0.4)],
        allowed_poses: vec![
            "idle".to_string(),
            "walk".to_string(),
            "holding".to_string(),
        ],
        expression_set: vec!["neutral".to_string()],
        body_bounds: Some(Rect {
            x: 0.36,
            y: 0.05,
            width: 0.28,
            height: 0.92,
        }),
        look: Some(crate::wardrobe::default_look()),
        ..CharacterProfile::default()
    }
}

pub fn find_slot<'a>(profile: &'a CharacterProfile, id: &str) -> Option<&'a Slot> {
    profile
        .hand_slots
        .iter()
        .chain(&profile.outfit_slots)
        .chain(&profile.accessory_slots)
        .find(|slot| slot.id == id)
}
