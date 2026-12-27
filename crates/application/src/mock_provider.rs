//! The one AI provider of the MVP: a deterministic mock. Same base, prompt and seed
//! always give the same draft and the same images, so the whole generate workflow can be
//! exercised and tested without any API cost.
//!
//! There is deliberately no provider trait yet: a second provider is the moment to add one.

use domain::manifest::{Anchor, Asset, AssetType, Rect, Vec2, View};
use domain::wardrobe;

pub const PROVIDER: &str = "mock";
pub const MODEL: &str = "mock-deterministic-v1";

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn new(seed: u32, salt: &str) -> Self {
        let mut state = 0xCBF2_9CE4_8422_2325u64 ^ seed as u64;
        for byte in salt.bytes() {
            state = (state ^ byte as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
        Self(state)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn pick(&mut self, options: &[&str]) -> String {
        options[(self.next() % options.len() as u64) as usize].to_string()
    }

    fn pick_some(&mut self, options: &[&str], count: usize) -> Vec<String> {
        let mut pool: Vec<&str> = options.to_vec();
        let mut chosen = Vec::new();
        while chosen.len() < count && !pool.is_empty() {
            chosen.push(
                pool.remove((self.next() % pool.len() as u64) as usize)
                    .to_string(),
            );
        }
        chosen
    }

    /// A value in `low..=high`, in steps of 0.01.
    fn range(&mut self, low: f64, high: f64) -> f64 {
        let steps = ((high - low) * 100.0).round().max(0.0) as u64 + 1;
        ((low * 100.0).round() + (self.next() % steps) as f64) / 100.0
    }
}

fn hsl_hex(hue: u64, saturation: f64, lightness: f64) -> String {
    let h = (hue % 360) as f64 / 60.0;
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = chroma * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    let channel = |value: f64| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", channel(r), channel(g), channel(b))
}

const STYLES: [&str; 5] = ["pixel", "soft-3d", "flat-vector", "cel-shaded", "painterly"];
const SHAPES: [&str; 4] = ["round", "angular", "blocky", "slender"];
const CHARACTER_PROPORTIONS: [&str; 4] = ["2.5 heads", "4 heads", "6 heads", "7.5 heads"];
const SKIN_TONES: [&str; 5] = ["#f2c9a1", "#e0a878", "#c68650", "#9a5f38", "#6b4226"];
const HAIR_COLORS: [(&str, &str); 5] = [
    ("black", "#1f1b1b"),
    ("brown", "#5a3a22"),
    ("auburn", "#8a3b1e"),
    ("blond", "#d9b45a"),
    ("silver", "#c9ccd1"),
];
const HAIR_STYLES: [&str; 5] = ["short", "long", "tied-back", "curly", "cropped"];
const ARCHETYPES: [&str; 6] = [
    "explorer", "medic", "knight", "mage", "engineer", "merchant",
];
const FACES: [&str; 4] = [
    "round eyes, small nose",
    "narrow eyes, strong jaw",
    "wide eyes, freckles",
    "calm eyes, thick brows",
];
const EXPRESSIONS: [&str; 6] = ["happy", "sad", "angry", "surprised", "focused", "tired"];
const CHARACTER_TRAITS: [&str; 6] = [
    "scar across the left brow",
    "always wears a scarf",
    "mismatched gloves",
    "round glasses",
    "braided side lock",
    "badge on the chest",
];
const ITEM_TRAITS: [&str; 6] = [
    "chipped corner",
    "engraved maker's mark",
    "wrapped handle",
    "brass corner caps",
    "painted stripe",
    "rope loop",
];
const DESCRIPTORS: [&str; 8] = [
    "clean outline",
    "readable silhouette",
    "soft rim light",
    "flat shading",
    "bold shapes",
    "muted shadows",
    "crisp edges",
    "hand-drawn feel",
];
const EXTRA_POSES: [&str; 5] = ["run", "jump", "attack", "interact", "sit"];
const CATEGORIES: [&str; 6] = ["crate", "sword", "bottle", "shield", "staff", "lamp"];

/// Prompt keyword to category/archetype, in English and Indonesian.
const KEYWORDS: [(&str, &str); 22] = [
    ("crate", "crate"),
    ("box", "crate"),
    ("kotak", "crate"),
    ("peti", "crate"),
    ("sword", "sword"),
    ("pedang", "sword"),
    ("bottle", "bottle"),
    ("botol", "bottle"),
    ("potion", "bottle"),
    ("shield", "shield"),
    ("perisai", "shield"),
    ("staff", "staff"),
    ("tongkat", "staff"),
    ("lamp", "lamp"),
    ("lampu", "lamp"),
    ("medic", "medic"),
    ("doctor", "medic"),
    ("dokter", "medic"),
    ("knight", "knight"),
    ("ksatria", "knight"),
    ("mage", "mage"),
    ("penyihir", "mage"),
];

fn keyword(prompt: &str, allowed: &[&str]) -> Option<String> {
    let prompt = prompt.to_lowercase();
    let words: Vec<&str> = prompt.split(|c: char| !c.is_alphanumeric()).collect();
    KEYWORDS
        .iter()
        .find(|(word, target)| allowed.contains(target) && words.contains(word))
        .map(|(_, target)| target.to_string())
}

fn anchor(id: &str, x: f64, y: f64) -> Anchor {
    Anchor {
        id: id.to_string(),
        position: Vec2 { x, y },
        rotation: 0.0,
    }
}

/// A full proposal for `base`. Which parts of it are actually used is decided afterwards
/// by `domain::generation::merge_candidate` (scope and locks); this function does not
/// need to know about either.
pub fn propose(base: &Asset, prompt: &str, seed: u32) -> Asset {
    let mut rng = Rng::new(seed, prompt);
    let mut asset = base.clone();
    let hue = rng.next() % 360;
    let skin = rng.pick(&SKIN_TONES);
    let (hair_name, hair_hex) = HAIR_COLORS[(rng.next() % HAIR_COLORS.len() as u64) as usize];
    asset.palette = vec![
        hsl_hex(hue, 0.55, 0.42),
        hsl_hex(hue + 150, 0.4, 0.55),
        hsl_hex(hue + 40, 0.7, 0.55),
        skin,
        hair_hex.to_string(),
    ];

    let style = rng.pick(&STYLES);
    let shape = rng.pick(&SHAPES);
    asset.consistency.visual_style = style.clone();
    asset.consistency.shape_language = shape.clone();
    asset.consistency.preferred_descriptors = rng.pick_some(&DESCRIPTORS, 3);
    asset.consistency.forbidden_descriptors =
        vec!["photorealistic".into(), "text".into(), "watermark".into()];
    asset.consistency.negative_constraints = vec!["cropped".into(), "extra limbs".into()];
    let subject = if prompt.trim().is_empty() {
        base.name.clone()
    } else {
        prompt.trim().to_string()
    };
    asset.description = format!("{subject}. {style} style, {shape} shapes.");

    if let Some(profile) = &mut asset.character {
        // The figure: a seeded look, then whatever the prompt's words ask for on top.
        let current = profile.look.clone().unwrap_or_else(wardrobe::default_look);
        let rolled = wardrobe::random(seed, &current, &[]);
        profile.look = Some(wardrobe::compose(prompt, &rolled).look);
        let proportions = rng.pick(&CHARACTER_PROPORTIONS);
        asset.consistency.proportions = proportions.clone();
        asset.consistency.immutable_identity_traits = rng.pick_some(&CHARACTER_TRAITS, 2);
        asset.consistency.materials = vec!["cloth".into(), "leather".into()];
        profile.archetype = keyword(prompt, &ARCHETYPES).unwrap_or_else(|| rng.pick(&ARCHETYPES));
        profile.height_units = match proportions.as_str() {
            "2.5 heads" => 1.0,
            "4 heads" => 1.3,
            "6 heads" => 1.6,
            _ => 1.8,
        };
        profile.proportions = proportions;
        profile.skin = asset.palette[3].clone();
        profile.hair = format!("{} {hair_name}", rng.pick(&HAIR_STYLES));
        profile.facial_features = rng.pick(&FACES);
        profile.expression_set =
            [vec!["neutral".to_string()], rng.pick_some(&EXPRESSIONS, 3)].concat();
        profile.allowed_poses = [
            vec![
                "idle".to_string(),
                "walk".to_string(),
                "holding".to_string(),
            ],
            rng.pick_some(&EXTRA_POSES, 2),
        ]
        .concat();
        profile.silhouette_notes = format!("{shape} silhouette, {} build", profile.archetype);
        let reach = rng.range(0.24, 0.3);
        for slot in &mut profile.hand_slots {
            let side = if slot.id.starts_with("left") {
                1.0 - reach
            } else {
                reach
            };
            slot.position = Vec2 { x: side, y: 0.56 };
        }
    }

    if let Some(profile) = &mut asset.item {
        let category = keyword(prompt, &CATEGORIES).unwrap_or_else(|| rng.pick(&CATEGORIES));
        let (width, height, depth, material) = match category.as_str() {
            "crate" => (
                rng.range(0.5, 0.8),
                rng.range(0.5, 0.8),
                rng.range(0.5, 0.8),
                "wood",
            ),
            "sword" => (rng.range(0.1, 0.16), rng.range(0.8, 1.1), 0.04, "metal"),
            "bottle" => (rng.range(0.1, 0.16), rng.range(0.22, 0.34), 0.12, "glass"),
            "shield" => (rng.range(0.5, 0.65), rng.range(0.6, 0.8), 0.08, "metal"),
            "staff" => (rng.range(0.08, 0.12), rng.range(1.3, 1.7), 0.08, "wood"),
            _ => (rng.range(0.18, 0.26), rng.range(0.3, 0.42), 0.2, "metal"),
        };
        profile.dimensions = domain::manifest::Dimensions {
            width,
            height,
            depth,
        };
        profile.bounding_box = Some(Rect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        });
        profile.collision_bounds = Some(Rect {
            x: 0.04,
            y: 0.04,
            width: 0.92,
            height: 0.96,
        });
        profile.default_orientation = 0.0;
        profile.material = material.to_string();
        profile.compatible_rigs = vec![domain::characters::DEFAULT_RIG.to_string()];
        let (grips, attachments, pivot, states): (Vec<Anchor>, Vec<Anchor>, Vec2, &[&str]) =
            match category.as_str() {
                "crate" => (
                    vec![anchor("two-hand", 0.5, 0.5)],
                    vec![anchor("top", 0.5, 0.0)],
                    Vec2 { x: 0.5, y: 1.0 },
                    &["closed", "open", "intact", "damaged"],
                ),
                "sword" | "staff" => (
                    vec![
                        anchor("right-hand", 0.5, 0.86),
                        anchor("left-hand", 0.5, 0.86),
                    ],
                    vec![anchor("tip", 0.5, 0.0)],
                    Vec2 { x: 0.5, y: 0.86 },
                    &["intact", "damaged"],
                ),
                "bottle" => (
                    vec![
                        anchor("right-hand", 0.5, 0.6),
                        anchor("left-hand", 0.5, 0.6),
                    ],
                    vec![anchor("cap", 0.5, 0.0)],
                    Vec2 { x: 0.5, y: 1.0 },
                    &["empty", "filled"],
                ),
                "shield" => (
                    vec![
                        anchor("left-hand", 0.5, 0.5),
                        anchor("right-hand", 0.5, 0.5),
                    ],
                    vec![anchor("back", 0.5, 0.5)],
                    Vec2 { x: 0.5, y: 0.5 },
                    &["intact", "damaged"],
                ),
                _ => (
                    vec![
                        anchor("right-hand", 0.5, 0.1),
                        anchor("left-hand", 0.5, 0.1),
                    ],
                    vec![anchor("base", 0.5, 1.0)],
                    Vec2 { x: 0.5, y: 1.0 },
                    &["off", "on"],
                ),
            };
        profile.grip_anchors = grips;
        profile.attachment_anchors = attachments;
        profile.pivot = Some(pivot);
        profile.state_variants = states.iter().map(|state| state.to_string()).collect();
        profile.color_variants = vec![asset.palette[0].clone(), asset.palette[1].clone()];
        profile.silhouette_notes = format!("{shape} {category}");
        profile.category = category;
        asset.consistency.proportions = if height > width * 1.5 {
            "elongated"
        } else if width > height * 1.5 {
            "wide"
        } else {
            "compact"
        }
        .to_string();
        asset.consistency.immutable_identity_traits = rng.pick_some(&ITEM_TRAITS, 2);
        asset.consistency.materials = vec![material.to_string()];
    }
    asset
}

fn color(asset: &Asset, index: usize, fallback: &str) -> String {
    let valid = |text: &&String| {
        text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
    };
    asset
        .palette
        .get(index)
        .filter(valid)
        .cloned()
        .unwrap_or_else(|| fallback.to_string())
}

fn svg(body: String) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 512 512\" width=\"512\" height=\"512\">{body}</svg>"
    )
}

fn rect(x: f64, y: f64, width: f64, height: f64, radius: f64, fill: &str) -> String {
    format!(
        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"{radius:.1}\" fill=\"{fill}\"/>"
    )
}

fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64, fill: &str) -> String {
    format!(
        "<ellipse cx=\"{cx:.1}\" cy=\"{cy:.1}\" rx=\"{rx:.1}\" ry=\"{ry:.1}\" fill=\"{fill}\"/>"
    )
}

fn render_character(asset: &Asset, view: View) -> String {
    let (primary, secondary, accent) = (
        color(asset, 0, "#3f6f8f"),
        color(asset, 1, "#8f6f3f"),
        color(asset, 2, "#d9a441"),
    );
    let (skin, hair) = (color(asset, 3, "#e0a878"), color(asset, 4, "#3a2a1f"));
    let heads: f64 = asset
        .consistency
        .proportions
        .split_whitespace()
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(5.0);
    let heads = heads.clamp(2.0, 9.0);
    let (corner, girth) = match asset.consistency.shape_language.as_str() {
        "round" => (0.5, 1.15),
        "blocky" => (0.08, 1.1),
        "slender" => (0.3, 0.8),
        _ => (0.15, 1.0),
    };
    let head = 500.0 / heads;
    let radius = head / 2.0;
    let body_top = 6.0 + head;
    let body_height = 500.0 - head;
    let torso_height = body_height * 0.45;
    let leg_height = body_height - torso_height;
    let width = (head * 1.25 * girth).min(230.0);
    let mut out = String::new();

    if matches!(view, View::Top | View::Bottom) {
        out += &ellipse(256.0, 256.0, width * 0.75, width * 0.42, &primary);
        if view == View::Top {
            out += &ellipse(256.0, 256.0, radius * 0.9, radius * 0.9, &hair);
            out += &ellipse(
                256.0 - width * 0.7,
                256.0,
                radius * 0.3,
                radius * 0.3,
                &skin,
            );
            out += &ellipse(
                256.0 + width * 0.7,
                256.0,
                radius * 0.3,
                radius * 0.3,
                &skin,
            );
        } else {
            out += &ellipse(
                256.0 - width * 0.28,
                256.0,
                width * 0.2,
                width * 0.3,
                &accent,
            );
            out += &ellipse(
                256.0 + width * 0.28,
                256.0,
                width * 0.2,
                width * 0.3,
                &accent,
            );
        }
        return svg(out);
    }

    // Narrower when turned; the facing offset moves the face and the visible arm.
    let (turn, facing) = match view {
        View::Side => (0.55, 0.5),
        View::ThreeQuarter => (0.82, 0.22),
        _ => (1.0, 0.0),
    };
    let torso = width * turn;
    let limb = width * 0.24;
    let left = 256.0 - torso / 2.0;
    let leg_gap = torso * 0.08;
    let leg_width = (torso - leg_gap) / 2.0;
    out += &rect(
        left,
        body_top + torso_height - 4.0,
        leg_width,
        leg_height - 14.0,
        leg_width * corner,
        &secondary,
    );
    out += &rect(
        left + leg_width + leg_gap,
        body_top + torso_height - 4.0,
        leg_width,
        leg_height - 14.0,
        leg_width * corner,
        &secondary,
    );
    out += &rect(left - 4.0, 486.0, leg_width + 8.0, 20.0, 8.0, &accent);
    out += &rect(
        left + leg_width + leg_gap - 4.0,
        486.0,
        leg_width + 8.0,
        20.0,
        8.0,
        &accent,
    );
    if view != View::Side {
        out += &rect(
            left - limb,
            body_top + 6.0,
            limb,
            torso_height * 0.92,
            limb * 0.5,
            &primary,
        );
        out += &ellipse(
            left - limb / 2.0,
            body_top + torso_height * 0.98,
            limb * 0.5,
            limb * 0.5,
            &skin,
        );
    }
    out += &rect(
        left,
        body_top,
        torso,
        torso_height,
        torso * corner * 0.4,
        &primary,
    );
    out += &rect(
        left,
        body_top + torso_height * 0.82,
        torso,
        torso_height * 0.1,
        3.0,
        &accent,
    );
    let arm_x = if view == View::Side {
        256.0 - limb / 2.0
    } else {
        left + torso
    };
    out += &rect(
        arm_x,
        body_top + 6.0,
        limb,
        torso_height * 0.92,
        limb * 0.5,
        &primary,
    );
    out += &ellipse(
        arm_x + limb / 2.0,
        body_top + torso_height * 0.98,
        limb * 0.5,
        limb * 0.5,
        &skin,
    );

    let head_y = 6.0 + radius;
    out += &ellipse(256.0, head_y, radius * 0.92, radius, &skin);
    if view == View::Back {
        out += &ellipse(256.0, head_y, radius * 0.96, radius, &hair);
    } else {
        out += &format!(
            "<path d=\"M{:.1} {head_y:.1} A{:.1} {radius:.1} 0 0 1 {:.1} {head_y:.1} L{:.1} {:.1} L{:.1} {:.1} Z\" fill=\"{hair}\"/>",
            256.0 - radius * 0.96,
            radius * 0.96,
            256.0 + radius * 0.96,
            256.0 + radius * 0.6,
            head_y - radius * 0.35,
            256.0 - radius * 0.6,
            head_y - radius * 0.35,
        );
        let shift = radius * facing;
        let eye = (radius * 0.09).max(2.0);
        out += &ellipse(
            256.0 + shift + radius * 0.3,
            head_y + radius * 0.1,
            eye,
            eye * 1.4,
            "#1f1b1b",
        );
        if view != View::Side {
            out += &ellipse(
                256.0 + shift - radius * 0.3,
                head_y + radius * 0.1,
                eye,
                eye * 1.4,
                "#1f1b1b",
            );
        }
    }
    svg(out)
}

fn render_item(asset: &Asset, view: View) -> String {
    let (primary, secondary, accent) = (
        color(asset, 0, "#8a5a2b"),
        color(asset, 1, "#5c3b1a"),
        color(asset, 2, "#d9a441"),
    );
    let profile = asset.item.clone().unwrap_or_default();
    let (width, height, depth) = (
        profile.dimensions.width.max(0.01),
        profile.dimensions.height.max(0.01),
        profile.dimensions.depth.max(0.01),
    );
    // The item box is centred in the square and scaled so its longer side fills it.
    let scale = 504.0 / width.max(height);
    let (w, h) = match view {
        View::Side => (depth * scale, height * scale),
        View::ThreeQuarter => ((width * 0.8 + depth * 0.2) * scale, height * scale),
        View::Top | View::Bottom => (width * scale, (depth * scale).min(504.0)),
        _ => (width * scale, height * scale),
    };
    let w = w.clamp(6.0, 504.0);
    let (x, y) = (256.0 - w / 2.0, 256.0 - h / 2.0);
    let flat = matches!(view, View::Top | View::Bottom);
    let mut out = String::new();
    match profile.category.as_str() {
        "crate" => {
            out += &rect(x, y, w, h, 6.0, &primary);
            let band = (w.min(h) * 0.12).max(4.0);
            out += &rect(x, y, w, band, 3.0, &secondary);
            out += &rect(x, y + h - band, w, band, 3.0, &secondary);
            out += &rect(x, y, band, h, 3.0, &secondary);
            out += &rect(x + w - band, y, band, h, 3.0, &secondary);
            if !flat {
                out += &format!(
                    "<path d=\"M{:.1} {:.1} L{:.1} {:.1}\" stroke=\"{secondary}\" stroke-width=\"{:.1}\"/>",
                    x + band,
                    y + band,
                    x + w - band,
                    y + h - band,
                    band * 0.8
                );
            }
            out += &ellipse(256.0, 256.0, band * 0.5, band * 0.5, &accent);
        }
        "sword" | "staff" if !flat => {
            let grip = h * 0.16;
            out += &rect(
                256.0 - w * 0.22,
                y,
                w * 0.44,
                h - grip,
                w * 0.2,
                if profile.category == "sword" {
                    &secondary
                } else {
                    &primary
                },
            );
            out += &rect(x, y + h - grip - h * 0.03, w, h * 0.03, 3.0, &accent);
            out += &rect(
                256.0 - w * 0.16,
                y + h - grip,
                w * 0.32,
                grip,
                w * 0.14,
                &primary,
            );
            if profile.category == "staff" {
                out += &ellipse(256.0, y + w * 0.5, w * 0.5, w * 0.5, &accent);
            }
        }
        "bottle" if !flat => {
            out += &rect(256.0 - w * 0.2, y, w * 0.4, h * 0.3, w * 0.1, &secondary);
            out += &rect(x, y + h * 0.26, w, h * 0.74, w * 0.3, &primary);
            out += &rect(
                x + w * 0.12,
                y + h * 0.55,
                w * 0.76,
                h * 0.4,
                w * 0.24,
                &accent,
            );
        }
        "shield" if !flat => {
            out += &format!(
                "<path d=\"M{x:.1} {y:.1} H{:.1} V{:.1} Q{:.1} {:.1} 256 {:.1} Q{x:.1} {:.1} {x:.1} {:.1} Z\" fill=\"{primary}\"/>",
                x + w,
                y + h * 0.5,
                x + w,
                y + h * 0.9,
                y + h,
                y + h * 0.9,
                y + h * 0.5
            );
            out += &ellipse(256.0, y + h * 0.42, w * 0.16, w * 0.16, &accent);
        }
        "lamp" if !flat => {
            out += &rect(256.0 - w * 0.12, y, w * 0.24, h * 0.14, 4.0, &secondary);
            out += &rect(
                x + w * 0.1,
                y + h * 0.14,
                w * 0.8,
                h * 0.66,
                w * 0.2,
                &accent,
            );
            out += &rect(x, y + h * 0.8, w, h * 0.2, 6.0, &primary);
        }
        _ => {
            out += &rect(x, y, w, h, w.min(h) * 0.18, &primary);
            out += &ellipse(256.0, 256.0, w.min(h) * 0.2, w.min(h) * 0.2, &accent);
        }
    }
    svg(out)
}

/// A reference image for one view, drawn only from manifest fields (palette, proportions,
/// shape, category, dimensions). A locked palette or silhouette therefore looks the same
/// in every regenerated image.
pub fn render(asset: &Asset, view: View) -> String {
    match asset.asset_type {
        AssetType::Character => render_character(asset, view),
        _ if asset.item.is_some() => render_item(asset, view),
        _ => svg(
            rect(56.0, 56.0, 400.0, 400.0, 48.0, &color(asset, 0, "#5f7f6f"))
                + &ellipse(256.0, 256.0, 90.0, 90.0, &color(asset, 2, "#d9a441")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::assets::new_asset;

    #[test]
    fn same_seed_same_draft_and_image() {
        let base = new_asset("id".into(), AssetType::Character, "Hero", "now");
        let first = propose(&base, "a brave medic", 7);
        assert_eq!(first, propose(&base, "a brave medic", 7));
        assert_ne!(first, propose(&base, "a brave medic", 8));
        assert_eq!(first.character.as_ref().unwrap().archetype, "medic");
        assert_eq!(first.palette.len(), 5);
        for view in View::ALL {
            let image = render(&first, *view);
            assert_eq!(image, render(&first, *view));
            assert!(domain::media::inspect("x.svg", image.as_bytes()).is_ok());
        }
    }

    #[test]
    fn items_get_pivot_and_anchors() {
        let base = new_asset("id".into(), AssetType::Item, "Kotak", "now");
        let proposal = propose(&base, "kotak kayu", 3);
        let profile = proposal.item.unwrap();
        assert_eq!(profile.category, "crate");
        assert!(profile.pivot.is_some() && !profile.grip_anchors.is_empty());
    }
}
