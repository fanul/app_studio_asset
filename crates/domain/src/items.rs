//! Item-specific rules (also used by outfits and accessories, which share the profile).

use crate::manifest::{Anchor, Dimensions, ItemProfile};

pub const GRIP_IDS: [&str; 3] = ["left-hand", "right-hand", "two-hand"];

/// A new item starts without pivot or anchors on purpose: the quality gate asks the
/// author to place them instead of trusting a guessed default.
pub fn default_profile() -> ItemProfile {
    ItemProfile {
        dimensions: Dimensions {
            width: 0.3,
            height: 0.3,
            depth: 0.3,
        },
        scale_unit: "m".to_string(),
        ..ItemProfile::default()
    }
}

pub fn find_anchor<'a>(profile: &'a ItemProfile, id: &str) -> Option<&'a Anchor> {
    profile
        .grip_anchors
        .iter()
        .chain(&profile.attachment_anchors)
        .find(|anchor| anchor.id == id)
}

pub fn has_anchor(profile: &ItemProfile) -> bool {
    !profile.grip_anchors.is_empty() || !profile.attachment_anchors.is_empty()
}
