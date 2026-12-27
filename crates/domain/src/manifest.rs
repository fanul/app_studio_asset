//! Versioned asset manifest schema (JSON, see [`SCHEMA_VERSION`]).
//!
//! Self-contained on purpose: only `serde`, `serde_json` and `std`. The exporter ships
//! this file verbatim as `src/asset.rs` of every exported crate, so the typed API of an
//! export can never drift from the model the studio itself uses.
//!
//! Compatibility rule: every struct is `#[serde(default)]`, so adding a field is a
//! backward-compatible change. Removing or re-typing a field is breaking and needs a
//! `SCHEMA_VERSION` bump plus an explicit migration.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SCHEMA_VERSION: u32 = 1;

/// Top-level manifest keys a variant override may never change.
pub const PROTECTED_KEYS: [&str; 10] = [
    "schema_version",
    "id",
    "slug",
    "type",
    "parent_asset_id",
    "version",
    "variants",
    "created_at",
    "updated_at",
    "template",
];

macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $first:ident => $first_text:literal $(, $variant:ident => $text:literal)* $(,)? }) => {
        $(#[$meta])*
        #[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            #[default]
            #[serde(rename = $first_text)]
            $first,
            $(#[serde(rename = $text)] $variant),*
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$name::$first $(, $name::$variant)*];

            pub fn as_str(self) -> &'static str {
                match self {
                    $name::$first => $first_text,
                    $($name::$variant => $text),*
                }
            }

            pub fn parse(text: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.as_str() == text)
            }
        }
    };
}

string_enum!(AssetType {
    Character => "character",
    Item => "item",
    Outfit => "outfit",
    Accessory => "accessory",
    Pose => "pose",
    Animation => "animation",
    Effect => "effect",
    Environment => "environment",
});

string_enum!(Status {
    Draft => "draft",
    Review => "review",
    Approved => "approved",
    Archived => "archived",
});

string_enum!(Source {
    Manual => "manual",
    Imported => "imported",
    Generated => "generated",
});

string_enum!(
    /// Turnaround reference views. All six are needed for a complete turnaround.
    View {
        Front => "front",
        ThreeQuarter => "three_quarter",
        Side => "side",
        Back => "back",
        Top => "top",
        Bottom => "bottom",
    }
);

string_enum!(RelationKind {
    Equips => "equips",
    Wears => "wears",
    UsesPose => "uses_pose",
    AttachesTo => "attaches_to",
    StyleGuide => "style_guide",
    DerivesFrom => "derives_from",
    Features => "features",
});

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn area(&self) -> f64 {
        self.width.max(0.0) * self.height.max(0.0)
    }

    pub fn overlap_area(&self, other: &Rect) -> f64 {
        let width = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let height = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        width.max(0.0) * height.max(0.0)
    }
}

/// Position/rotation/scale offset. Rotation is in degrees; scale 1.0 is unscaled.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Transform {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub scale: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale: 1.0,
        }
    }
}

/// A media file stored outside the manifest, addressed by its SHA-256.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct MediaFile {
    pub sha256: String,
    pub mime: String,
    pub size: u64,
    /// Original file name, kept for display only. Never used as a path.
    pub name: String,
}

impl MediaFile {
    pub fn extension(&self) -> &'static str {
        match self.mime.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            _ => "bin",
        }
    }

    /// Storage file name: content hash plus extension, safe on every platform.
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.sha256, self.extension())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ReferenceImage {
    pub view: View,
    pub file: MediaFile,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PromptRecord {
    pub prompt: String,
    pub negative_prompt: String,
    pub composed_prompt: String,
    pub seed: u32,
    pub model: String,
    pub parameters: BTreeMap<String, String>,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ProviderMetadata {
    pub provider: String,
    pub model: String,
    pub parameters: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Dependency {
    pub asset_id: String,
    pub version: u32,
    pub kind: RelationKind,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Compatibility {
    pub rigs: Vec<String>,
    pub poses: Vec<String>,
    pub slots: Vec<String>,
}

/// The consistency manifest: what must stay true across every image of this asset.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ConsistencyManifest {
    pub immutable_identity_traits: Vec<String>,
    pub preferred_descriptors: Vec<String>,
    pub forbidden_descriptors: Vec<String>,
    pub shape_language: String,
    pub proportions: String,
    pub materials: Vec<String>,
    pub visual_style: String,
    pub negative_constraints: Vec<String>,
}

/// A named attachment point. `position` is normalized (0..1) inside the owner's box.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Slot {
    pub id: String,
    pub position: Vec2,
    /// Outfit/accessory currently worn in this slot, if any.
    pub equipped_asset_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Anchor {
    pub id: String,
    pub position: Vec2,
    pub rotation: f64,
}

/// One catalogue part worn in a slot, with the colours chosen for it (`#rrggbb`).
/// An empty `colors` list means the part's own default colours.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Worn {
    pub part: String,
    pub colors: Vec<String>,
}

/// The shapes of a face that stay the same whatever the expression. An empty id means
/// the catalogue's default shape.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Face {
    pub eyes: String,
    pub nose: String,
    pub mouth: String,
    /// Marks such as freckles, a moustache or a scar; any number of them.
    pub marks: Vec<String>,
}

/// One primitive of a [`Model`]. Every piece fills a box of `size` (x, y, z) centred
/// at `at`, turned by `turn` degrees around x, y and z. One unit is half a figure:
/// a character stands two units tall, the ground is y = 0 and +z faces the viewer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Piece {
    /// `ball`, `box`, `cylinder`, `cone`, `capsule` or `torus`.
    pub shape: String,
    pub size: [f64; 3],
    pub at: [f64; 3],
    pub turn: [f64; 3],
    /// Index into the model's palette.
    pub color: usize,
    /// Edge rounding of a `box`, in units.
    pub round: f64,
}

/// A 3D shape described as data: a short palette and a list of primitives. This is how
/// anything that is not a character (a bag, a boat, a flower) gets its form, and it is
/// plain enough for a person or a language model to write by hand.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Model {
    pub palette: Vec<String>,
    pub pieces: Vec<Piece>,
}

/// Where a cast member stands in a shot and how large it is. Positions are in stage
/// units: x runs left to right, y is height above the ground, z comes towards the
/// viewer. A character is two units tall.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Placement {
    pub at: [f64; 3],
    /// 1 is natural size; 0 makes it vanish, which is how things appear and disappear.
    pub scale: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            at: [0.0; 3],
            scale: 1.0,
        }
    }
}

/// What one cast member does during one shot: it goes from `from` to `to` (or stays
/// put), in a pose and with an expression.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Cue {
    /// A cast id of the film.
    pub cast: String,
    pub from: Placement,
    pub to: Option<Placement>,
    pub pose: String,
    pub expression: String,
    pub motion: String,
    /// Degrees around the vertical axis: 0 faces the viewer, 90 faces right.
    pub turn: f64,
    /// How many of it there are (raindrops); 0 and 1 both mean one.
    pub copies: u32,
    /// How far the copies scatter around the placement, per axis.
    pub spread: [f64; 3],
    /// `linear`, `in`, `out`, `in_out`, `back` (overshoots, then settles) or `bounce`;
    /// empty means `in_out`.
    pub ease: String,
    /// When in the shot the move from `from` to `to` begins and ends, as fractions of
    /// the shot (0 is its first frame, 1 its last). An `end` of 0 means the last frame.
    /// Before `start` the cast member waits at `from`; after `end` it stays at `to`.
    pub start: f64,
    pub end: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FilmCamera {
    /// `wide`, `medium` or `close`.
    pub frame: String,
    /// The point the camera looks at, and where that point drifts to by the end.
    pub at: [f64; 3],
    pub to: Option<[f64; 3]>,
    /// Degrees the camera stands to the side of straight-on.
    pub angle: f64,
}

/// One shot: a few seconds from one camera position, with one line of text on screen.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Shot {
    pub seconds: f64,
    /// The words shown on screen. The film is silent, so this carries the telling.
    pub caption: String,
    /// What the viewer sees, in one sentence: the script's action line.
    pub picture: String,
    pub backdrop: String,
    /// Set dressing the player builds itself (`hills`, `trees`, `graves`, `moon`...).
    pub scenery: Vec<String>,
    /// What is in the air for the whole shot (`rain`, `mist`, `fireflies`...).
    pub effect: String,
    /// How the shot begins: `cut` (the default) or `fade` from dark.
    pub transition: String,
    pub camera: FilmCamera,
    pub cues: Vec<Cue>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CastMember {
    pub id: String,
    pub asset_id: String,
    /// How large it is on stage at scale 1, in stage units: a character's height, an
    /// object's longest side. 0 keeps the size the asset was built at.
    pub size: f64,
    /// A presenter: it shows and reacts to the subject and is never the subject itself.
    pub guide: bool,
    /// What it stands for in this film, for whoever stages a chapter again later: a
    /// ballot box is not a loudspeaker, however boxy it looks.
    pub note: String,
}

/// A film: a cast of library assets and a list of shots played one after another.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Film {
    pub logline: String,
    pub cast: Vec<CastMember>,
    pub shots: Vec<Shot>,
    /// The parts of a long film, in order. Empty for a film of one piece.
    pub chapters: Vec<FilmChapter>,
}

/// One part of a long film: its title and the index of its first shot.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct FilmChapter {
    pub title: String,
    pub shot: usize,
}

/// What the modular figure looks like. It holds catalogue ids only, so a look stays
/// small, diffable and lockable per area; the catalogue itself is studio data and is
/// not part of an exported crate.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Look {
    /// Version of the part catalogue the ids refer to.
    pub catalog_version: u32,
    pub skin: String,
    pub hair: Option<Worn>,
    pub face: Face,
    /// Body build from -50 (very thin) to 50 (very heavy); 0 is average.
    pub build: i8,
    pub expression: String,
    /// Slot id (`top`, `hat`, `prop`...) to the part worn there.
    pub wear: BTreeMap<String, Worn>,
    pub pose: String,
    /// Looping motion id; empty means the figure holds its pose.
    pub motion: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CharacterProfile {
    pub archetype: String,
    pub proportions: String,
    /// Height in `scale_unit`; the preview board maps the character box to this height.
    pub height_units: f64,
    pub scale_unit: String,
    pub skin: String,
    pub hair: String,
    pub facial_features: String,
    pub expression_set: Vec<String>,
    pub outfit_slots: Vec<Slot>,
    pub accessory_slots: Vec<Slot>,
    pub hand_slots: Vec<Slot>,
    pub rig: String,
    pub allowed_poses: Vec<String>,
    pub identity_locks: Vec<String>,
    pub silhouette_notes: String,
    /// Normalized body silhouette box, used for the clipping check.
    pub body_bounds: Option<Rect>,
    /// The modular figure, when the character is built from catalogue parts.
    pub look: Option<Look>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Dimensions {
    pub width: f64,
    pub height: f64,
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ItemProfile {
    pub category: String,
    pub dimensions: Dimensions,
    pub scale_unit: String,
    pub pivot: Option<Vec2>,
    pub bounding_box: Option<Rect>,
    pub collision_bounds: Option<Rect>,
    /// Degrees.
    pub default_orientation: f64,
    /// Grip anchors use the ids `left-hand`, `right-hand` and `two-hand`.
    pub grip_anchors: Vec<Anchor>,
    pub attachment_anchors: Vec<Anchor>,
    pub compatible_rigs: Vec<String>,
    pub compatible_poses: Vec<String>,
    pub material: String,
    pub color_variants: Vec<String>,
    /// e.g. `closed`/`open`, `intact`/`damaged`, `off`/`on`.
    pub state_variants: Vec<String>,
    pub silhouette_notes: String,
}

/// A saved attachment preset: an item fitted to a character slot.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Attachment {
    pub id: String,
    pub item_asset_id: String,
    pub item_version: u32,
    /// Character slot id.
    pub slot: String,
    /// Item anchor id.
    pub anchor: String,
    /// Offset in the character's scale unit, plus rotation and scale.
    pub offset: Transform,
    pub clipping: bool,
}

/// A variant is a delta on its parent, never a full copy: `overrides` is a JSON merge
/// patch (RFC 7386) over the parent manifest.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Variant {
    pub id: String,
    pub parent_asset_id: String,
    pub name: String,
    pub overrides: Value,
    pub reference_images: Vec<ReferenceImage>,
    pub prompt: String,
    pub seed: Option<u32>,
    pub status: Status,
    pub created_at: String,
}

/// The one generic asset model. Character, Item and the other types differ only by
/// `type`, metadata and which optional profile is present.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Asset {
    pub schema_version: u32,
    pub id: String,
    pub slug: String,
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    pub name: String,
    pub description: String,
    pub status: Status,
    pub parent_asset_id: Option<String>,
    pub version: u32,
    /// Namespaced system tags, `namespace:value`.
    pub tags: Vec<String>,
    /// Free-form tags, kept apart from the system tags.
    pub free_tags: Vec<String>,
    pub source: Source,
    pub prompt_history: Vec<PromptRecord>,
    pub negative_prompt: String,
    pub seed: Option<u32>,
    pub model_provider_metadata: Option<ProviderMetadata>,
    pub style_guide_id: Option<String>,
    pub palette: Vec<String>,
    pub reference_images: Vec<ReferenceImage>,
    pub thumbnail: Option<MediaFile>,
    pub files: Vec<MediaFile>,
    pub variants: Vec<Variant>,
    pub dependencies: Vec<Dependency>,
    pub compatibility: Compatibility,
    pub license: String,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    pub consistency: ConsistencyManifest,
    /// Locked component keys; generate/randomize never change a locked component.
    pub locks: Vec<String>,
    pub character: Option<CharacterProfile>,
    pub item: Option<ItemProfile>,
    /// The 3D form of an asset that is not a character.
    pub model: Option<Model>,
    /// The film, for an animation asset that is one.
    pub film: Option<Film>,
    pub attachments: Vec<Attachment>,
    pub template: bool,
}

impl Asset {
    /// All slots of a character: hands, then outfit, then accessory.
    pub fn slots(&self) -> Vec<&Slot> {
        match &self.character {
            Some(profile) => profile
                .hand_slots
                .iter()
                .chain(&profile.outfit_slots)
                .chain(&profile.accessory_slots)
                .collect(),
            None => Vec::new(),
        }
    }

    /// All anchors of an item: grips, then attachment anchors.
    pub fn anchors(&self) -> Vec<&Anchor> {
        match &self.item {
            Some(profile) => profile
                .grip_anchors
                .iter()
                .chain(&profile.attachment_anchors)
                .collect(),
            None => Vec::new(),
        }
    }

    pub fn reference(&self, view: View) -> Option<&ReferenceImage> {
        self.reference_images
            .iter()
            .find(|image| image.view == view)
    }

    /// Every media file this manifest points at, deduplicated by hash.
    pub fn media_files(&self) -> Vec<&MediaFile> {
        let mut files: Vec<&MediaFile> = Vec::new();
        let variant_images = self
            .variants
            .iter()
            .flat_map(|variant| &variant.reference_images);
        let all = self.thumbnail.iter().chain(&self.files).chain(
            self.reference_images
                .iter()
                .chain(variant_images)
                .map(|image| &image.file),
        );
        for file in all {
            if !files.iter().any(|known| known.sha256 == file.sha256) {
                files.push(file);
            }
        }
        files
    }

    /// Animation clips/poses this asset can play on a stage.
    pub fn animation_capabilities(&self) -> Vec<String> {
        let mut clips = self.compatibility.poses.clone();
        if let Some(profile) = &self.character {
            clips.extend(profile.allowed_poses.iter().cloned());
        }
        clips.sort();
        clips.dedup();
        clips
    }

    /// The parent with one variant's overrides applied.
    pub fn resolve_variant(&self, variant_id: &str) -> Option<Asset> {
        let variant = self
            .variants
            .iter()
            .find(|variant| variant.id == variant_id)?;
        let mut value = serde_json::to_value(self).ok()?;
        if let Value::Object(patch) = &variant.overrides {
            for (key, change) in patch {
                if !PROTECTED_KEYS.contains(&key.as_str()) {
                    merge_patch(&mut value[key.as_str()], change);
                }
            }
        }
        let mut resolved: Asset = serde_json::from_value(value).ok()?;
        resolved.variants.clear();
        resolved.parent_asset_id = Some(self.id.clone());
        resolved.status = variant.status;
        if !variant.reference_images.is_empty() {
            resolved.reference_images = variant.reference_images.clone();
        }
        if variant.seed.is_some() {
            resolved.seed = variant.seed;
        }
        Some(resolved)
    }
}

/// RFC 7386 JSON merge patch.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(changes) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(serde_json::Map::new());
    }
    if let Value::Object(fields) = target {
        for (key, change) in changes {
            if change.is_null() {
                fields.remove(key);
            } else {
                merge_patch(fields.entry(key.clone()).or_insert(Value::Null), change);
            }
        }
    }
}
