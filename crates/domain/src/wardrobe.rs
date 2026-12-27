//! The wardrobe: the versioned catalogue of figure parts, and the rules that turn a few
//! words or a seed into a [`Look`]. Everything here is pure and deterministic.
//!
//! The catalogue is data (`catalog/v1.json`), embedded at build time. The UI receives
//! the same JSON, so part ids, slots and names have one source. How a part is drawn is
//! the renderer's business; this module only knows which ids exist and where they fit.

use crate::manifest::{Face, Look, Model, Worn};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const CATALOG_JSON: &str = include_str!("../catalog/v1.json");
/// Longest text `compose` reads; anything longer is rejected at the boundary.
pub const MAX_WORDS_CHARS: usize = 200;
pub const MAX_COLORS: usize = 2;
/// Body build runs from very thin to very heavy around an average of 0.
pub const MIN_BUILD: i8 = -50;
pub const MAX_BUILD: i8 = 50;

/// Lock keys (see `generation::COMPONENTS`) that own a part of the look.
pub const LOCK_IDENTITY: &str = "identity";
pub const LOCK_OUTFIT: &str = "outfit";
pub const LOCK_POSE: &str = "pose";

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Named {
    pub id: String,
    pub name: BTreeMap<String, String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct SlotDef {
    pub id: String,
    pub name: BTreeMap<String, String>,
    /// Chance (0..1) that a random look leaves this slot empty.
    pub empty: f64,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct PartDef {
    pub id: String,
    pub slot: String,
    pub name: BTreeMap<String, String>,
    pub colors: Vec<String>,
    pub tags: Vec<String>,
    /// What a writer has to know before choosing the part, when its name is not
    /// enough: what it covers, or the one thing it is for.
    pub hint: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Word {
    pub id: String,
    /// `role` words describe a whole outfit and start from an empty wardrobe.
    pub kind: String,
    pub name: BTreeMap<String, String>,
    pub keys: Vec<String>,
    /// Slot id, `pose` or `expression` to a part id, or `[part id, colour, colour]`.
    pub set: BTreeMap<String, Value>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Starter {
    pub slug: String,
    pub name: String,
    pub words: String,
    /// What the character is, for someone choosing a cast. Empty means the words say it.
    pub note: String,
    pub skin: String,
    pub hair: Vec<String>,
    pub build: i8,
    pub eyes: String,
    pub nose: String,
    pub mouth: String,
    pub marks: Vec<String>,
}

/// A ready-made asset that is not a character: a bag, a boat, a flower.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct PropDef {
    pub slug: String,
    #[serde(rename = "type")]
    pub asset_type: String,
    pub name: String,
    pub category: String,
    pub tags: Vec<String>,
    pub model: Model,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Defaults {
    pub skin: String,
    pub hair: String,
    pub expression: String,
    pub pose: String,
    pub wear: BTreeMap<String, String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Catalog {
    pub version: u32,
    pub skins: Vec<String>,
    pub hair_colors: Vec<String>,
    pub swatches: Vec<String>,
    pub default: Defaults,
    pub slots: Vec<SlotDef>,
    pub parts: Vec<PartDef>,
    pub hair: Vec<Named>,
    pub eyes: Vec<Named>,
    pub noses: Vec<Named>,
    pub mouths: Vec<Named>,
    pub marks: Vec<Named>,
    pub poses: Vec<Named>,
    pub expressions: Vec<Named>,
    pub motions: Vec<Named>,
    pub words: Vec<Word>,
    pub starters: Vec<Starter>,
    pub props: Vec<PropDef>,
}

impl Catalog {
    pub fn part(&self, id: &str) -> Option<&PartDef> {
        self.parts.iter().find(|part| part.id == id)
    }

    pub fn has_slot(&self, id: &str) -> bool {
        self.slots.iter().any(|slot| slot.id == id)
    }
}

fn has(list: &[Named], id: &str) -> bool {
    list.iter().any(|entry| entry.id == id)
}

/// The embedded catalogue. A unit test proves the file parses and is self-consistent,
/// so a broken catalogue can never reach a release build.
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(CATALOG_JSON).unwrap_or_default())
}

pub fn is_hex_color(text: &str) -> bool {
    text.len() == 7
        && text.starts_with('#')
        && text[1..].chars().all(|digit| digit.is_ascii_hexdigit())
}

fn worn(part: &str, colors: &[String]) -> Worn {
    Worn {
        part: part.to_string(),
        colors: colors.to_vec(),
    }
}

/// Reads a catalogue reference: `"tee"` or `["tee", "#112233", "#445566"]`.
fn worn_from(value: &Value) -> Option<Worn> {
    match value {
        Value::String(id) => Some(worn(id, &[])),
        Value::Array(items) => {
            let mut texts = items.iter().filter_map(Value::as_str);
            let id = texts.next()?;
            let colors: Vec<String> = texts.map(str::to_string).collect();
            Some(worn(id, &colors))
        }
        _ => None,
    }
}

pub fn default_look() -> Look {
    let catalog = catalog();
    let defaults = &catalog.default;
    Look {
        catalog_version: catalog.version,
        skin: defaults.skin.clone(),
        hair: (!defaults.hair.is_empty()).then(|| worn(&defaults.hair, &[])),
        face: Face::default(),
        build: 0,
        expression: defaults.expression.clone(),
        wear: defaults
            .wear
            .iter()
            .map(|(slot, part)| (slot.clone(), worn(part, &[])))
            .collect(),
        pose: defaults.pose.clone(),
        motion: String::new(),
    }
}

fn tidy(entry: &mut Worn) {
    entry.part = entry.part.trim().to_string();
    entry.colors = entry
        .colors
        .iter()
        .map(|color| color.trim().to_uppercase())
        .take(MAX_COLORS)
        .collect();
}

/// Canonical form: trimmed ids, upper-case colours, no empty entries.
pub fn normalize(look: &mut Look) {
    if look.catalog_version == 0 {
        look.catalog_version = catalog().version;
    }
    look.skin = look.skin.trim().to_uppercase();
    look.expression = look.expression.trim().to_string();
    look.pose = look.pose.trim().to_string();
    look.motion = look.motion.trim().to_string();
    if let Some(hair) = &mut look.hair {
        tidy(hair);
    }
    if look.hair.as_ref().is_some_and(|hair| hair.part.is_empty()) {
        look.hair = None;
    }
    look.wear.values_mut().for_each(tidy);
    look.wear.retain(|_, entry| !entry.part.is_empty());
    let face = &mut look.face;
    for id in [&mut face.eyes, &mut face.nose, &mut face.mouth] {
        *id = id.trim().to_string();
    }
    let mut marks: Vec<String> = Vec::new();
    for mark in face.marks.iter().map(|mark| mark.trim()) {
        if !mark.is_empty() && !marks.iter().any(|known| known == mark) {
            marks.push(mark.to_string());
        }
    }
    face.marks = marks;
}

/// A rule the look breaks. `code` doubles as the localization key (`issue.<code>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookIssue {
    pub code: &'static str,
    pub field: String,
    pub detail: String,
    /// A warning does not block release.
    pub warning: bool,
}

pub fn issues(look: &Look) -> Vec<LookIssue> {
    let catalog = catalog();
    let mut found = Vec::new();
    let mut report = |code: &'static str, field: &str, detail: &str, warning: bool| {
        found.push(LookIssue {
            code,
            field: format!("character.look.{field}"),
            detail: detail.to_string(),
            warning,
        });
    };
    if look.catalog_version > catalog.version {
        let detail = look.catalog_version.to_string();
        report("look_catalog_newer", "catalog_version", &detail, true);
    }
    if !is_hex_color(&look.skin) {
        report("look_color_invalid", "skin", &look.skin, false);
    }
    if let Some(hair) = &look.hair {
        if !has(&catalog.hair, &hair.part) {
            report("look_part_unknown", "hair", &hair.part, false);
        }
        for color in hair.colors.iter().filter(|color| !is_hex_color(color)) {
            report("look_color_invalid", "hair", color, false);
        }
    }
    if !has(&catalog.expressions, &look.expression) {
        report(
            "look_expression_unknown",
            "expression",
            &look.expression,
            false,
        );
    }
    let shapes = [
        ("face.eyes", &look.face.eyes, &catalog.eyes),
        ("face.nose", &look.face.nose, &catalog.noses),
        ("face.mouth", &look.face.mouth, &catalog.mouths),
    ];
    for (field, id, known) in shapes {
        if !id.is_empty() && !has(known, id) {
            report("look_feature_unknown", field, id, false);
        }
    }
    for mark in &look.face.marks {
        if !has(&catalog.marks, mark) {
            report("look_feature_unknown", "face.marks", mark, false);
        }
    }
    if !(MIN_BUILD..=MAX_BUILD).contains(&look.build) {
        let detail = look.build.to_string();
        report("look_build_invalid", "build", &detail, false);
    }
    if !has(&catalog.poses, &look.pose) {
        report("look_pose_unknown", "pose", &look.pose, false);
    }
    if !look.motion.is_empty() && !has(&catalog.motions, &look.motion) {
        report("look_motion_unknown", "motion", &look.motion, false);
    }
    for (slot, entry) in &look.wear {
        let field = format!("wear.{slot}");
        if !catalog.has_slot(slot) {
            report("look_slot_unknown", &field, slot, false);
            continue;
        }
        match catalog.part(&entry.part) {
            None => report("look_part_unknown", &field, &entry.part, false),
            Some(part) if part.slot != *slot => {
                report("look_slot_mismatch", &field, &entry.part, false)
            }
            Some(_) => {}
        }
        for color in entry.colors.iter().filter(|color| !is_hex_color(color)) {
            report("look_color_invalid", &field, color, false);
        }
    }
    found
}

/// One slot a composition filled, for the "applied" summary shown to the user.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub slot: String,
    pub part: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Composition {
    pub look: Look,
    /// Ids of the catalogue words that matched, in catalogue order.
    pub matched: Vec<String>,
    pub applied: Vec<Applied>,
}

/// Lower-case letters and digits; everything else becomes a space.
fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A key matches a whole token, or sits inside a longer one when the key is long enough
/// to be unambiguous ("kehujanan" contains "hujan"). Phrases match as phrases.
fn key_matches(key: &str, text: &str, tokens: &[&str]) -> bool {
    if key.contains(' ') {
        return format!(" {text} ").contains(&format!(" {key} "));
    }
    let long = key.chars().count() >= 4;
    tokens
        .iter()
        .any(|token| *token == key || (long && token.contains(key)))
}

/// "Make from words": every catalogue word found in `text` applies its parts on top of
/// `base`. A role word ("kurir") describes a whole outfit, so it starts from an empty
/// wardrobe; body, weather, activity and feeling words only adjust what is there. Skin
/// is never touched, and nothing is invented: no match means no change.
pub fn compose(text: &str, base: &Look) -> Composition {
    let catalog = catalog();
    let text = plain(text);
    let tokens: Vec<&str> = text.split(' ').filter(|token| !token.is_empty()).collect();
    let hits: Vec<&Word> = catalog
        .words
        .iter()
        .filter(|word| word.keys.iter().any(|key| key_matches(key, &text, &tokens)))
        .collect();

    let mut look = base.clone();
    look.catalog_version = catalog.version;
    let mut touched: Vec<String> = Vec::new();
    if hits.iter().any(|word| word.kind == "role") {
        look.wear.clear();
        look.motion.clear();
    }
    for word in &hits {
        for (key, value) in &word.set {
            match (key.as_str(), value.as_str()) {
                ("pose", Some(id)) => look.pose = id.to_string(),
                ("expression", Some(id)) => look.expression = id.to_string(),
                ("motion", Some(id)) => look.motion = id.to_string(),
                ("eyes", Some(id)) => look.face.eyes = id.to_string(),
                ("nose", Some(id)) => look.face.nose = id.to_string(),
                ("mouth", Some(id)) => look.face.mouth = id.to_string(),
                ("build", _) => {
                    if let Some(build) = value.as_i64() {
                        look.build = build.clamp(MIN_BUILD.into(), MAX_BUILD.into()) as i8;
                    }
                }
                ("hair", _) => look.hair = worn_from(value),
                ("marks", _) => {
                    for mark in value.as_array().into_iter().flatten() {
                        if let Some(mark) = mark.as_str()
                            && !look.face.marks.iter().any(|known| known == mark)
                        {
                            look.face.marks.push(mark.to_string());
                        }
                    }
                }
                _ => {
                    if let Some(entry) = worn_from(value)
                        && catalog.has_slot(key)
                    {
                        look.wear.insert(key.clone(), entry);
                        if !touched.contains(key) {
                            touched.push(key.clone());
                        }
                    }
                }
            }
        }
    }
    let applied = catalog
        .slots
        .iter()
        .filter(|slot| touched.contains(&slot.id))
        .filter_map(|slot| {
            look.wear.get(&slot.id).map(|entry| Applied {
                slot: slot.id.clone(),
                part: entry.part.clone(),
            })
        })
        .collect();
    Composition {
        look,
        matched: hits.iter().map(|word| word.id.clone()).collect(),
        applied,
    }
}

/// splitmix64: small, fast and identical on every platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in 0..1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            return None;
        }
        items.get((self.next() % items.len() as u64) as usize)
    }
}

/// A new look from a seed. The same seed, base and locks always give the same look, and
/// a locked area (`identity`, `outfit`, `pose`) comes back exactly as it was in `base`.
pub fn random(seed: u32, base: &Look, locked: &[String]) -> Look {
    let catalog = catalog();
    let mut rng = Rng(u64::from(seed) ^ 0x5741_5244_524F_4245);
    let is_locked = |key: &str| locked.iter().any(|lock| lock == key);
    let mut look = base.clone();
    look.catalog_version = catalog.version;

    if !is_locked(LOCK_IDENTITY) {
        if let Some(skin) = rng.pick(&catalog.skins) {
            look.skin = skin.clone();
        }
        look.hair = None;
        if rng.unit() >= 0.1
            && let Some(hair) = rng.pick(&catalog.hair)
        {
            let color = rng.pick(&catalog.hair_colors).cloned();
            look.hair = Some(worn(&hair.id, color.as_slice()));
        }
        if let Some(expression) = rng.pick(&catalog.expressions) {
            look.expression = expression.id.clone();
        }
        let id = |entry: Option<&Named>| entry.map(|e| e.id.clone()).unwrap_or_default();
        look.face = Face {
            eyes: id(rng.pick(&catalog.eyes)),
            nose: id(rng.pick(&catalog.noses)),
            mouth: id(rng.pick(&catalog.mouths)),
            marks: Vec::new(),
        };
        if rng.unit() < 0.45 {
            look.face.marks.push(id(rng.pick(&catalog.marks)));
        }
        // Most people are near average; the extremes are there but rarer.
        const BUILDS: [i8; 9] = [-32, -16, -6, 0, 0, 8, 18, 30, 44];
        look.build = rng.pick(&BUILDS).copied().unwrap_or(0);
    }
    if !is_locked(LOCK_OUTFIT) {
        look.wear.clear();
        for slot in &catalog.slots {
            if rng.unit() < slot.empty {
                continue;
            }
            let options: Vec<&PartDef> = catalog
                .parts
                .iter()
                .filter(|part| part.slot == slot.id)
                .collect();
            let Some(part) = rng.pick(&options) else {
                continue;
            };
            // Most parts keep the colours they were designed with; some get a new main colour.
            let mut colors = Vec::new();
            if rng.unit() < 0.4
                && let Some(swatch) = rng.pick(&catalog.swatches)
            {
                colors.push(swatch.clone());
                colors.extend(part.colors.iter().skip(1).cloned());
            }
            look.wear.insert(slot.id.clone(), worn(&part.id, &colors));
        }
    }
    if !is_locked(LOCK_POSE) {
        if let Some(pose) = rng.pick(&catalog.poses) {
            look.pose = pose.id.clone();
        }
        look.motion.clear();
    }
    look
}

/// The look of a starter character: its words on a clean base, then its own skin and hair.
pub fn starter_look(starter: &Starter) -> Look {
    let mut look = compose(&starter.words, &default_look()).look;
    if !starter.skin.is_empty() {
        look.skin = starter.skin.clone();
    }
    if let Some((id, colors)) = starter.hair.split_first() {
        look.hair = Some(worn(id, colors));
    }
    if starter.build != 0 {
        look.build = starter.build;
    }
    for (shape, own) in [
        (&mut look.face.eyes, &starter.eyes),
        (&mut look.face.nose, &starter.nose),
        (&mut look.face.mouth, &starter.mouth),
    ] {
        if !own.is_empty() {
            *shape = own.clone();
        }
    }
    look.face.marks.extend(starter.marks.iter().cloned());
    normalize(&mut look);
    look
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(look: &Look) -> bool {
        issues(look).is_empty()
    }

    #[test]
    fn catalogue_parses_and_is_self_consistent() {
        let catalog: Catalog = serde_json::from_str(CATALOG_JSON).expect("catalogue is valid JSON");
        assert_eq!(catalog.version, 1);
        assert!(catalog.parts.len() > 60 && catalog.slots.len() == 10);
        assert!(
            !catalog.eyes.is_empty()
                && !catalog.noses.is_empty()
                && !catalog.mouths.is_empty()
                && !catalog.marks.is_empty()
        );

        let mut ids = std::collections::BTreeSet::new();
        for part in &catalog.parts {
            assert!(ids.insert(&part.id), "duplicate part {}", part.id);
            assert!(catalog.has_slot(&part.slot), "{} has no slot", part.id);
            assert!(
                !part.colors.is_empty() && part.colors.len() <= MAX_COLORS,
                "{}",
                part.id
            );
            assert!(part.colors.iter().all(|c| is_hex_color(c)), "{}", part.id);
            assert!(
                part.name.contains_key("id") && part.name.contains_key("en"),
                "{}",
                part.id
            );
        }
        for slot in &catalog.slots {
            assert!(
                catalog.parts.iter().any(|part| part.slot == slot.id),
                "{} is empty",
                slot.id
            );
        }
        for prop in &catalog.props {
            let found = crate::shapes::issues(&prop.model);
            assert!(found.is_empty(), "{}: {found:?}", prop.slug);
            let kind = crate::manifest::AssetType::parse(&prop.asset_type);
            assert!(
                kind.is_some_and(|kind| kind != crate::manifest::AssetType::Character),
                "{}",
                prop.slug
            );
        }
        assert!(catalog.props.len() >= 12);
        let palette = catalog
            .skins
            .iter()
            .chain(&catalog.hair_colors)
            .chain(&catalog.swatches);
        assert!(palette.into_iter().all(|color| is_hex_color(color)));
        assert!(clean(&default_look()), "{:?}", issues(&default_look()));

        // Every word and starter must produce a look the quality gate accepts.
        for word in &catalog.words {
            assert!(!word.keys.is_empty(), "{}", word.id);
            let composed = compose(&word.keys[0], &default_look());
            assert!(
                composed.matched.contains(&word.id),
                "{} does not match itself",
                word.id
            );
            assert!(
                clean(&composed.look),
                "{}: {:?}",
                word.id,
                issues(&composed.look)
            );
        }
        for starter in &catalog.starters {
            let look = starter_look(starter);
            assert!(clean(&look), "{}: {:?}", starter.slug, issues(&look));
            assert!(!look.wear.is_empty(), "{} wears nothing", starter.slug);
        }
    }

    #[test]
    fn words_combine_and_a_role_starts_a_fresh_outfit() {
        let mut base = default_look();
        base.wear.insert("neck".to_string(), worn("scarf", &[]));
        base.skin = "#5F3B24".to_string();

        let composed = compose("Kurir kehujanan, panik!", &base);
        assert_eq!(composed.matched, ["courier", "rain", "feel-panic"]);
        let look = &composed.look;
        assert_eq!(look.wear["outer"].part, "raincoat");
        assert_eq!(
            look.wear["prop"].part, "umbrella",
            "weather overrides the role's parcel"
        );
        assert_eq!(look.wear["bag"].part, "delivery-bag");
        assert!(
            !look.wear.contains_key("neck"),
            "the role cleared the old scarf"
        );
        assert_eq!(
            (look.expression.as_str(), look.pose.as_str()),
            ("panic", "surprised")
        );
        assert_eq!(look.skin, "#5F3B24", "skin is never touched");
        assert_eq!(look.wear["top"].colors, ["#2F8F5B", "#FAFAF7"]);
        let slots: Vec<&str> = composed.applied.iter().map(|a| a.slot.as_str()).collect();
        assert_eq!(
            slots,
            ["top", "outer", "bottom", "shoes", "hat", "bag", "prop"]
        );
    }

    #[test]
    fn a_feeling_only_adjusts_and_unknown_words_change_nothing() {
        let base = default_look();
        let sad = compose("sedih", &base);
        assert_eq!(sad.look.wear, base.wear);
        assert_eq!(sad.look.expression, "sad");
        assert!(sad.applied.is_empty());

        let nothing = compose("xyzzy 123", &base);
        assert!(nothing.matched.is_empty());
        assert_eq!(nothing.look, base);
        // Short keys only match whole words.
        assert!(compose("antnia", &base).matched.is_empty());
        assert_eq!(compose("anggota TNI", &base).matched, ["soldier"]);
        assert_eq!(compose("pesta ulang tahun", &base).matched, ["party"]);
    }

    #[test]
    fn random_is_deterministic_valid_and_respects_locks() {
        let base = starter_look(&catalog().starters[0]);
        for seed in 0..200 {
            let look = random(seed, &base, &[]);
            assert!(clean(&look), "seed {seed}: {:?}", issues(&look));
            assert!(look.wear.contains_key("top") && look.wear.contains_key("bottom"));
            assert_eq!(look, random(seed, &base, &[]));
        }
        assert_ne!(random(1, &base, &[]), random(2, &base, &[]));

        let locked = [LOCK_OUTFIT.to_string(), LOCK_IDENTITY.to_string()];
        let look = random(7, &base, &locked);
        assert_eq!(look.wear, base.wear);
        assert_eq!(
            (&look.skin, &look.hair, &look.expression),
            (&base.skin, &base.hair, &base.expression)
        );
        let all = [
            LOCK_OUTFIT.to_string(),
            LOCK_IDENTITY.to_string(),
            LOCK_POSE.to_string(),
        ];
        assert_eq!(random(7, &base, &all), base);
    }

    #[test]
    fn body_words_shape_the_figure_and_roles_dress_it() {
        let base = default_look();
        // "A sumo wrestler in army clothes": the sumo word gives the body and the topknot,
        // the soldier word, later in the catalogue, puts its clothes over the belt.
        let composed = compose("pesumo dengan baju tentara", &base);
        assert_eq!(composed.matched, ["sumo", "soldier"]);
        let look = &composed.look;
        assert!(look.build >= 40);
        assert_eq!(look.hair.as_ref().unwrap().part, "hair-topknot");
        assert_eq!(look.wear["top"].part, "field-shirt");
        assert_eq!(look.wear["bottom"].part, "cargo");
        assert!(clean(look), "{:?}", issues(look));

        let alone = compose("sumo", &base).look;
        assert_eq!(alone.wear["bottom"].part, "mawashi");
        assert!(!alone.wear.contains_key("top"));

        let thin = compose("kurus berkumis", &base);
        assert_eq!(thin.matched, ["thin", "moustached"]);
        assert!(thin.look.build < 0 && thin.look.face.marks == ["moustache"]);
        assert_eq!(
            thin.look.wear, base.wear,
            "body words leave the clothes alone"
        );
    }

    #[test]
    fn face_shapes_and_build_are_checked() {
        let mut look = default_look();
        look.face.eyes = "almond".to_string();
        look.face.marks = vec![" mole ".into(), "mole".into(), "".into(), "scar".into()];
        look.build = 50;
        normalize(&mut look);
        assert_eq!(look.face.marks, ["mole", "scar"]);
        assert!(clean(&look));

        look.face.nose = "trunk".to_string();
        look.face.marks.push("third-eye".to_string());
        look.build = 77;
        let found: Vec<(&str, String)> = issues(&look)
            .into_iter()
            .map(|issue| (issue.code, issue.field))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "look_feature_unknown",
                    "character.look.face.nose".to_string()
                ),
                (
                    "look_feature_unknown",
                    "character.look.face.marks".to_string()
                ),
                ("look_build_invalid", "character.look.build".to_string()),
            ]
        );
    }

    #[test]
    fn normalize_and_issues_guard_the_boundary() {
        let mut look = default_look();
        look.skin = " #edc29b ".to_string();
        look.wear.insert("hat".to_string(), worn("  ", &[]));
        look.wear.insert(
            "top".to_string(),
            worn(
                "tee",
                &["#abcdef".into(), "#111111".into(), "#222222".into()],
            ),
        );
        normalize(&mut look);
        assert_eq!(look.skin, "#EDC29B");
        assert!(!look.wear.contains_key("hat"));
        assert_eq!(look.wear["top"].colors, ["#ABCDEF", "#111111"]);
        assert!(clean(&look));

        look.wear.insert("hat".to_string(), worn("tee", &[]));
        look.wear.insert("tail".to_string(), worn("tee", &[]));
        look.wear
            .insert("shoes".to_string(), worn("glass-slippers", &["red".into()]));
        look.pose = "moonwalk".to_string();
        let codes: Vec<&str> = issues(&look).iter().map(|issue| issue.code).collect();
        assert_eq!(
            codes,
            [
                "look_pose_unknown",
                "look_slot_mismatch",
                "look_part_unknown",
                "look_color_invalid",
                "look_slot_unknown"
            ]
        );
    }
}
