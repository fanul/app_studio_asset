//! Where the asset model meets the stage: how big an asset is on a stage and which
//! clips its actor can play.

use crate::manifest::Asset;
use crate::stage::{Bounds, Stage};
use serde::Serialize;
use std::collections::BTreeMap;

/// Stage pixels per asset scale unit, so a 1.7 m character and a 0.6 m crate keep their
/// relative size when dropped on a stage.
pub const PIXELS_PER_UNIT: f64 = 72.0;

/// An asset's boxes on a stage, relative to its origin (bottom-centre).
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    /// Where the (square) preview image is drawn.
    pub sprite: Bounds,
    /// Collision bounds when the asset is used as an obstacle.
    pub collision: Bounds,
}

fn rounded(bounds: Bounds) -> Bounds {
    let round = |value: f64| (value * 100.0).round() / 100.0;
    Bounds {
        x: round(bounds.x),
        y: round(bounds.y),
        width: round(bounds.width),
        height: round(bounds.height),
    }
}

pub fn footprint(asset: &Asset) -> Footprint {
    let exact = exact_footprint(asset);
    Footprint {
        sprite: rounded(exact.sprite),
        collision: rounded(exact.collision),
    }
}

fn exact_footprint(asset: &Asset) -> Footprint {
    if let Some(profile) = &asset.item {
        let width = profile.dimensions.width.max(0.05) * PIXELS_PER_UNIT;
        let height = profile.dimensions.height.max(0.05) * PIXELS_PER_UNIT;
        let side = width.max(height);
        // The image is square with the item centred in it; the origin is the item's bottom-centre.
        let sprite = Bounds {
            x: -side / 2.0,
            y: -(side + height) / 2.0,
            width: side,
            height: side,
        };
        let collision = match &profile.collision_bounds {
            Some(bounds) => Bounds {
                x: -width / 2.0 + bounds.x * width,
                y: -height + bounds.y * height,
                width: bounds.width * width,
                height: bounds.height * height,
            },
            None => Bounds {
                x: -width / 2.0,
                y: -height,
                width,
                height,
            },
        };
        return Footprint { sprite, collision };
    }
    let height = asset
        .character
        .as_ref()
        .map_or(1.0, |profile| profile.height_units.max(0.1))
        * PIXELS_PER_UNIT;
    let body = Bounds {
        x: -height / 2.0,
        y: -height,
        width: height,
        height,
    };
    Footprint {
        sprite: body,
        collision: Bounds {
            x: -height / 6.0,
            y: -height,
            width: height / 3.0,
            height,
        },
    }
}

/// Clips each actor can play, from its asset or the variant it uses.
pub fn capabilities(stage: &Stage, assets: &[Asset]) -> BTreeMap<String, Vec<String>> {
    let mut capabilities = BTreeMap::new();
    for actor in &stage.actors {
        let Some(asset) = assets.iter().find(|asset| asset.id == actor.asset_id) else {
            continue;
        };
        let variant = actor
            .variant_id
            .as_deref()
            .and_then(|id| asset.resolve_variant(id));
        capabilities.insert(
            actor.id.clone(),
            variant.as_ref().unwrap_or(asset).animation_capabilities(),
        );
    }
    capabilities
}
