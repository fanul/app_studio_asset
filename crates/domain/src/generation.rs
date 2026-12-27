//! Generation rules that hold for any provider: lockable components, generate scope,
//! deterministic prompt composition and how a candidate may change an asset.

use crate::manifest::{Asset, AssetType, MediaFile, View};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Every component of the asset (locked ones are still preserved).
    #[default]
    Entire,
    /// One named component.
    Component,
    /// Every component that is not locked.
    Unlocked,
}

/// A lockable part of the manifest: a key plus the JSON pointers it owns.
pub struct Component {
    pub key: &'static str,
    pub paths: &'static [&'static str],
}

pub const COMPONENTS: [Component; 11] = [
    Component {
        key: "identity",
        paths: &[
            "/consistency/immutable_identity_traits",
            "/character/archetype",
            "/character/skin",
            "/character/hair",
            "/character/facial_features",
            "/character/expression_set",
            "/character/identity_locks",
            "/character/look/skin",
            "/character/look/hair",
            "/character/look/face",
            "/character/look/build",
            "/character/look/expression",
        ],
    },
    Component {
        key: "silhouette",
        paths: &[
            "/consistency/shape_language",
            "/consistency/proportions",
            "/character/proportions",
            "/character/silhouette_notes",
            "/item/silhouette_notes",
        ],
    },
    Component {
        key: "palette",
        paths: &["/palette"],
    },
    Component {
        key: "outfit",
        paths: &[
            "/character/outfit_slots",
            "/character/accessory_slots",
            "/character/look/wear",
        ],
    },
    Component {
        key: "pose",
        paths: &[
            "/character/allowed_poses",
            "/compatibility/poses",
            "/item/compatible_poses",
            "/character/look/pose",
            "/character/look/motion",
        ],
    },
    Component {
        key: "item_geometry",
        paths: &[
            "/item/category",
            "/item/dimensions",
            "/item/pivot",
            "/item/bounding_box",
            "/item/collision_bounds",
            "/item/default_orientation",
            "/model",
        ],
    },
    Component {
        key: "anchors",
        paths: &[
            "/item/grip_anchors",
            "/item/attachment_anchors",
            "/character/hand_slots",
        ],
    },
    Component {
        key: "material",
        paths: &[
            "/item/material",
            "/item/color_variants",
            "/item/state_variants",
            "/consistency/materials",
        ],
    },
    Component {
        key: "style",
        paths: &[
            "/consistency/visual_style",
            "/consistency/preferred_descriptors",
            "/consistency/forbidden_descriptors",
            "/consistency/negative_constraints",
        ],
    },
    Component {
        key: "description",
        paths: &["/description"],
    },
    Component {
        key: "images",
        paths: &["/reference_images", "/thumbnail"],
    },
];

/// Component keys that apply to an asset type (a path under `/character` needs a character).
pub fn components_for(asset_type: AssetType) -> Vec<&'static str> {
    let character = asset_type == AssetType::Character;
    let item = crate::assets::has_item_profile(asset_type);
    COMPONENTS
        .iter()
        .filter(|component| {
            component
                .paths
                .iter()
                .any(|path| match path.split('/').nth(1) {
                    Some("character") => character,
                    Some("item") => item,
                    Some("model") => !character,
                    _ => true,
                })
        })
        .map(|component| component.key)
        .collect()
}

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum GenerationError {
    #[error("scope `component` needs a component key")]
    MissingComponent,
    #[error("unknown component `{0}`")]
    UnknownComponent(String),
    #[error("candidate type does not match the asset type")]
    TypeMismatch,
    #[error("manifest could not be merged: {0}")]
    Manifest(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Merge {
    pub asset: Asset,
    pub changed: Vec<String>,
    /// Components that were in scope but locked, and therefore left untouched.
    pub skipped_locked: Vec<String>,
}

/// The only way generated content reaches an asset. Copies the in-scope components from
/// `candidate` onto `base`; a component listed in `base.locks` is never changed, whatever
/// the scope. Everything outside the component paths stays as it is in `base`.
pub fn merge_candidate(
    base: &Asset,
    candidate: &Asset,
    scope: Scope,
    component: Option<&str>,
) -> Result<Merge, GenerationError> {
    if base.asset_type != candidate.asset_type {
        return Err(GenerationError::TypeMismatch);
    }
    let selected: Vec<&Component> = match scope {
        Scope::Entire | Scope::Unlocked => COMPONENTS.iter().collect(),
        Scope::Component => {
            let key = component.ok_or(GenerationError::MissingComponent)?;
            let found = COMPONENTS.iter().find(|candidate| candidate.key == key);
            vec![found.ok_or_else(|| GenerationError::UnknownComponent(key.to_string()))?]
        }
    };
    let invalid = |error: serde_json::Error| GenerationError::Manifest(error.to_string());
    let mut merged = serde_json::to_value(base).map_err(invalid)?;
    let source = serde_json::to_value(candidate).map_err(invalid)?;
    let mut changed = Vec::new();
    let mut skipped_locked = Vec::new();
    for component in selected {
        if base.locks.iter().any(|lock| lock == component.key) {
            skipped_locked.push(component.key.to_string());
            continue;
        }
        let mut touched = false;
        for path in component.paths {
            if let Some(value) = source.pointer(path)
                && let Some(target) = merged.pointer_mut(path)
                && target != value
            {
                *target = value.clone();
                touched = true;
            }
        }
        if touched {
            changed.push(component.key.to_string());
        }
    }
    let asset: Asset = serde_json::from_value(merged).map_err(invalid)?;
    Ok(Merge {
        asset,
        changed,
        skipped_locked,
    })
}

/// What the author asked for, beyond what the manifest already pins down.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PromptRequest {
    pub request: String,
    pub pose_state: String,
    pub view: Option<View>,
    pub output_constraints: String,
    pub negative_prompt: String,
}

fn section(lines: &mut Vec<String>, title: &str, parts: Vec<String>) {
    let parts: Vec<String> = parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect();
    let body = if parts.is_empty() {
        "-".to_string()
    } else {
        parts.join("; ")
    };
    lines.push(format!("[{title}] {body}"));
}

fn labelled(label: &str, value: &str) -> String {
    if value.trim().is_empty() {
        String::new()
    } else {
        format!("{label}: {}", value.trim())
    }
}

fn labelled_list(label: &str, values: &[String]) -> String {
    labelled(label, &values.join(", "))
}

/// Builds the prompt in a fixed order so the same manifest and request always give the
/// same text: 1 identity/style locks, 2 request, 3 pose/state, 4 camera/view, 5 output
/// constraints, 6 negative constraints. Only the asset and the dependencies passed in are
/// used; the rest of the library never reaches the model.
pub fn compose_prompt(asset: &Asset, dependencies: &[&Asset], request: &PromptRequest) -> String {
    let consistency = &asset.consistency;
    let mut lines = Vec::new();

    let mut identity = vec![
        format!("{} ({})", asset.name, asset.asset_type.as_str()),
        labelled_list("identity", &consistency.immutable_identity_traits),
        labelled("style", &consistency.visual_style),
        labelled("shape", &consistency.shape_language),
        labelled("proportions", &consistency.proportions),
        labelled_list("palette", &asset.palette),
        labelled_list("materials", &consistency.materials),
        labelled_list("prefer", &consistency.preferred_descriptors),
        labelled_list("locked", &asset.locks),
    ];
    let mut sorted: Vec<&&Asset> = dependencies.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    for dependency in sorted {
        let traits = dependency.consistency.immutable_identity_traits.join(", ");
        identity.push(
            format!(
                "with {} ({}) {}",
                dependency.name,
                dependency.asset_type.as_str(),
                traits
            )
            .trim()
            .to_string(),
        );
    }
    section(&mut lines, "1 identity/style", identity);
    section(
        &mut lines,
        "2 request",
        vec![request.request.trim().to_string()],
    );
    section(
        &mut lines,
        "3 pose/state",
        vec![request.pose_state.trim().to_string()],
    );
    let view = request
        .view
        .map(|view| format!("{} view", view.as_str().replace('_', " ")))
        .unwrap_or_default();
    section(&mut lines, "4 camera/view", vec![view]);
    section(
        &mut lines,
        "5 output",
        vec![request.output_constraints.trim().to_string()],
    );
    let negative = vec![
        request.negative_prompt.trim().to_string(),
        asset.negative_prompt.trim().to_string(),
        consistency.forbidden_descriptors.join(", "),
        consistency.negative_constraints.join(", "),
    ];
    section(&mut lines, "6 negative", negative);
    lines.join("\n")
}

/// Generator input, as submitted from the Generate panel.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct GenerateRequest {
    /// Asset to generate for. `None` drafts a new asset of `asset_type`.
    pub asset_id: Option<String>,
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    pub prompt: String,
    pub negative_prompt: String,
    pub style_guide_id: Option<String>,
    pub reference_images: Vec<MediaFile>,
    pub seed: u32,
    /// Number of candidates, 1..=4.
    pub variants: u32,
    /// Component keys to lock for this run, in addition to the asset's own locks.
    pub locks: Vec<String>,
    pub scope: Scope,
    pub component: Option<String>,
    pub pose_state: String,
    pub view: Option<View>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CandidateStatus {
    #[default]
    Pending,
    Approved,
    Rejected,
    Promoted,
}

/// One generated draft. It never overwrites its base asset on its own: the author has to
/// approve it (apply to the asset) or promote it (keep it as a variant).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Candidate {
    pub id: String,
    pub asset_id: Option<String>,
    pub request: GenerateRequest,
    pub seed: u32,
    pub model: String,
    pub composed_prompt: String,
    /// The full manifest this candidate proposes, locks already respected.
    pub proposed: Asset,
    pub changed: Vec<String>,
    pub skipped_locked: Vec<String>,
    pub status: CandidateStatus,
    pub created_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::new_asset;

    fn hero() -> Asset {
        let mut hero = new_asset("c".into(), AssetType::Character, "Hero", "now");
        hero.palette = vec!["#112233".into()];
        hero.consistency.immutable_identity_traits = vec!["scar over left eye".into()];
        hero.consistency.visual_style = "soft-3d".into();
        hero.character.as_mut().unwrap().hair = "short black".into();
        hero
    }

    fn generated() -> Asset {
        let mut candidate = hero();
        candidate.palette = vec!["#ff0000".into()];
        candidate.description = "regenerated".into();
        candidate.consistency.immutable_identity_traits = vec!["eye patch".into()];
        candidate.consistency.visual_style = "pixel".into();
        candidate.character.as_mut().unwrap().hair = "long silver".into();
        candidate.name = "Renamed by model".into();
        candidate
    }

    #[test]
    fn locked_components_never_change() {
        let mut base = hero();
        base.locks = vec!["identity".into(), "palette".into()];
        let merge = merge_candidate(&base, &generated(), Scope::Entire, None).unwrap();
        assert_eq!(merge.asset.palette, base.palette);
        assert_eq!(
            merge.asset.consistency.immutable_identity_traits,
            base.consistency.immutable_identity_traits
        );
        assert_eq!(merge.asset.character.as_ref().unwrap().hair, "short black");
        assert_eq!(merge.asset.consistency.visual_style, "pixel");
        assert_eq!(merge.asset.description, "regenerated");
        assert_eq!(merge.skipped_locked, vec!["identity", "palette"]);
        // Fields no component owns are out of the generator's reach.
        assert_eq!(merge.asset.name, "Hero");
        assert_eq!(merge.asset.locks, base.locks);
    }

    #[test]
    fn component_scope_touches_only_that_component() {
        let base = hero();
        let merge =
            merge_candidate(&base, &generated(), Scope::Component, Some("palette")).unwrap();
        assert_eq!(merge.changed, vec!["palette"]);
        assert_eq!(merge.asset.palette, vec!["#ff0000"]);
        assert_eq!(merge.asset.description, base.description);
        assert_eq!(merge.asset.consistency, base.consistency);

        let mut locked = hero();
        locked.locks = vec!["palette".into()];
        let merge =
            merge_candidate(&locked, &generated(), Scope::Component, Some("palette")).unwrap();
        assert_eq!(merge.asset, locked);
        assert_eq!(
            merge_candidate(&base, &generated(), Scope::Component, Some("aura")),
            Err(GenerationError::UnknownComponent("aura".into()))
        );
    }

    #[test]
    fn prompt_is_deterministic_and_ordered() {
        let asset = hero();
        let sword = new_asset("b".into(), AssetType::Item, "Sword", "now");
        let shield = new_asset("a".into(), AssetType::Item, "Shield", "now");
        let request = PromptRequest {
            request: "holding the sword high".into(),
            pose_state: "holding".into(),
            view: Some(View::ThreeQuarter),
            output_constraints: "transparent background".into(),
            negative_prompt: "blurry".into(),
        };
        let first = compose_prompt(&asset, &[&sword, &shield], &request);
        let second = compose_prompt(&asset, &[&shield, &sword], &request);
        assert_eq!(first, second);
        let order: Vec<usize> = [
            "[1 identity",
            "[2 request",
            "[3 pose",
            "[4 camera",
            "[5 output",
            "[6 negative",
        ]
        .iter()
        .map(|marker| first.find(marker).unwrap())
        .collect();
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(first.contains("scar over left eye") && first.contains("three quarter view"));
        assert!(first.find("Shield").unwrap() < first.find("Sword").unwrap());
    }

    #[test]
    fn components_follow_the_asset_type() {
        assert!(components_for(AssetType::Character).contains(&"outfit"));
        assert!(!components_for(AssetType::Character).contains(&"item_geometry"));
        assert!(components_for(AssetType::Item).contains(&"item_geometry"));
        assert!(!components_for(AssetType::Item).contains(&"outfit"));
    }
}
