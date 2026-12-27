//! Recipes: the smallest complete description of a new asset, small enough for a
//! language model to write and strict enough to check.
//!
//! "Make from words" only knows the words in the catalogue. For anything else ("a sumo
//! wrestler in army clothes") the studio hands out a prompt that lists every id the
//! catalogue has, and takes back a recipe. The model never writes into the library:
//! its answer is input like any other, validated here before an asset exists.

use crate::assets;
use crate::manifest::{Anchor, Asset, AssetType, Look, Model, PromptRecord, Source, Vec2};
use crate::shapes;
use crate::validation::{Issue, Severity};
use crate::wardrobe::{self, Catalog, Named};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

pub const RECIPE_VERSION: u32 = 1;
pub const MAX_BRIEF_CHARS: usize = 600;
pub const MAX_NAME_CHARS: usize = 120;
pub const MAX_TAGS: usize = 16;
const MAX_TAG_CHARS: usize = 40;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Recipe {
    pub recipe_version: u32,
    #[serde(rename = "type")]
    pub asset_type: String,
    pub name: String,
    pub description: String,
    /// Free tags.
    pub tags: Vec<String>,
    /// Who or what wrote the recipe, such as a model name.
    pub author: String,
    /// The request the recipe answers, kept as provenance.
    pub brief: String,
    /// The figure, for a character.
    pub look: Option<Look>,
    /// The 3D shape, for everything else.
    pub model: Option<Model>,
}

/// A look with the gaps a writer may leave filled from the default figure.
fn completed(look: &Look) -> Look {
    let base = wardrobe::default_look();
    let mut look = look.clone();
    look.catalog_version = base.catalog_version;
    if look.skin.trim().is_empty() {
        look.skin = base.skin;
    }
    if look.expression.trim().is_empty() {
        look.expression = base.expression;
    }
    if look.pose.trim().is_empty() {
        look.pose = base.pose;
    }
    wardrobe::normalize(&mut look);
    look
}

pub(crate) fn issue(code: &'static str, field: &str, detail: &str) -> Issue {
    Issue {
        code,
        severity: Severity::Error,
        field: field.to_string(),
        detail: detail.to_string(),
    }
}

/// Everything wrong with a recipe. An empty list means `build` may run.
pub fn check(recipe: &Recipe) -> Vec<Issue> {
    let mut found = Vec::new();
    if recipe.recipe_version > RECIPE_VERSION {
        let version = recipe.recipe_version.to_string();
        found.push(issue(
            "recipe_version_unsupported",
            "recipe_version",
            &version,
        ));
    }
    let name = recipe.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        found.push(issue("name_required", "name", ""));
    }
    let tags_fit = recipe.tags.len() <= MAX_TAGS
        && recipe
            .tags
            .iter()
            .all(|tag| tag.chars().count() <= MAX_TAG_CHARS);
    if !tags_fit {
        found.push(issue("recipe_tags_invalid", "tags", ""));
    }
    if recipe.brief.chars().count() > MAX_BRIEF_CHARS {
        found.push(issue("recipe_brief_too_long", "brief", ""));
    }
    let Some(asset_type) = AssetType::parse(recipe.asset_type.trim()) else {
        found.push(issue("recipe_type_unknown", "type", &recipe.asset_type));
        return found;
    };
    if asset_type == AssetType::Character {
        match &recipe.look {
            None => found.push(issue("recipe_look_missing", "look", "")),
            Some(look) => {
                for problem in wardrobe::issues(&completed(look)) {
                    if !problem.warning {
                        // Recipe fields start at `look`, not at `character.look`.
                        let field = problem.field.trim_start_matches("character.");
                        found.push(issue(problem.code, field, &problem.detail));
                    }
                }
            }
        }
    } else {
        match &recipe.model {
            None => found.push(issue("recipe_model_missing", "model", "")),
            Some(model) => {
                let mut model = model.clone();
                shapes::normalize(&mut model);
                for problem in shapes::issues(&model) {
                    found.push(issue(problem.code, &problem.field, &problem.detail));
                }
            }
        }
    }
    found
}

/// The draft asset a checked recipe describes. Call `check` first; a recipe with issues
/// still builds, but into an asset the quality gate will reject.
pub fn build(recipe: &Recipe, id: String, now: &str) -> Asset {
    let asset_type = AssetType::parse(recipe.asset_type.trim()).unwrap_or_default();
    let mut asset = assets::new_asset(id, asset_type, &recipe.name, now);
    asset.description = recipe.description.trim().to_string();
    asset.free_tags = recipe.tags.clone();
    asset.source = Source::Imported;
    let author = recipe.author.trim();
    asset.author = if author.is_empty() { "recipe" } else { author }.to_string();
    let brief = recipe.brief.trim();
    if !brief.is_empty() {
        asset.prompt_history.push(PromptRecord {
            prompt: brief.to_string(),
            model: asset.author.clone(),
            created_at: now.to_string(),
            ..PromptRecord::default()
        });
    }
    if asset_type == AssetType::Character {
        if let (Some(profile), Some(look)) = (&mut asset.character, &recipe.look) {
            profile.look = Some(completed(look));
        }
    } else if let Some(model) = &recipe.model {
        let mut model = model.clone();
        shapes::normalize(&mut model);
        if let Some(profile) = &mut asset.item {
            fit_item(profile, &model);
        }
        asset.model = Some(model);
    }
    assets::normalize(&mut asset);
    asset
}

/// Gives an item the mechanics its shape implies, so a recipe passes the quality gate
/// without the writer placing a pivot by hand: size from the model, pivot at the foot,
/// one grip in the middle. Values the profile already has are kept.
pub fn fit_item(profile: &mut crate::manifest::ItemProfile, model: &Model) {
    if let Some(size) = shapes::dimensions(model) {
        profile.dimensions = size;
    }
    profile.pivot.get_or_insert(Vec2 { x: 0.5, y: 1.0 });
    if !crate::items::has_anchor(profile) {
        profile.grip_anchors.push(Anchor {
            id: "right-hand".to_string(),
            position: Vec2 { x: 0.5, y: 0.5 },
            rotation: 0.0,
        });
    }
}

/// An existing asset as a recipe, so a model can be asked to change it.
pub fn from_asset(asset: &Asset) -> Recipe {
    Recipe {
        recipe_version: RECIPE_VERSION,
        asset_type: asset.asset_type.as_str().to_string(),
        name: asset.name.clone(),
        description: asset.description.clone(),
        tags: asset.free_tags.clone(),
        author: asset.author.clone(),
        brief: String::new(),
        look: asset
            .character
            .as_ref()
            .and_then(|profile| profile.look.clone()),
        model: asset.model.clone(),
    }
}

fn english(entry: &Named) -> String {
    match entry.name.get("en") {
        Some(name) => format!("{} ({name})", entry.id),
        None => entry.id.clone(),
    }
}

fn id_line(out: &mut String, label: &str, entries: &[Named]) {
    let ids: Vec<String> = entries.iter().map(english).collect();
    let _ = writeln!(out, "{label}: {}", ids.join(", "));
}

pub(crate) fn character_ids(out: &mut String, catalog: &Catalog) {
    id_line(out, "hair", &catalog.hair);
    id_line(out, "face.eyes", &catalog.eyes);
    id_line(out, "face.nose", &catalog.noses);
    id_line(out, "face.mouth", &catalog.mouths);
    id_line(out, "face.marks", &catalog.marks);
    id_line(out, "expression", &catalog.expressions);
    id_line(out, "pose", &catalog.poses);
    id_line(out, "motion", &catalog.motions);
    out.push_str("wear slots and the parts of each:\n");
    for slot in &catalog.slots {
        let parts: Vec<String> = catalog
            .parts
            .iter()
            .filter(|part| part.slot == slot.id)
            .map(|part| match (part.name.get("en"), part.hint.is_empty()) {
                (Some(name), true) => format!("{} ({name})", part.id),
                (Some(name), false) => format!("{} ({name}: {})", part.id, part.hint),
                (None, _) => part.id.clone(),
            })
            .collect();
        let name = slot.name.get("en").cloned().unwrap_or_default();
        let _ = writeln!(out, "  {} ({name}): {}", slot.id, parts.join(", "));
    }
    let _ = writeln!(out, "suggested skin tones: {}", catalog.skins.join(", "));
    let _ = writeln!(
        out,
        "suggested hair colours: {}",
        catalog.hair_colors.join(", ")
    );
}

const CHARACTER_FORMAT: &str = r##"{
  "recipe_version": 1,
  "type": "character",
  "name": "<short name, in the language of the request>",
  "description": "<one or two sentences; say here what the catalogue could not express>",
  "tags": ["<free tag>"],
  "author": "<your model name>",
  "brief": "<the request, word for word>",
  "look": {
    "skin": "#RRGGBB",
    "hair": { "part": "<hair id>", "colors": ["#RRGGBB"] },
    "face": { "eyes": "<id>", "nose": "<id>", "mouth": "<id>", "marks": ["<id>"] },
    "build": 0,
    "expression": "<id>",
    "pose": "<id>",
    "motion": "",
    "wear": { "<slot id>": { "part": "<part id of that slot>", "colors": ["#RRGGBB", "#RRGGBB"] } }
  }
}"##;

pub(crate) const CHARACTER_RULES: &str = "\
- Use only the ids listed below. Any other id is rejected.
- A slot holds one part and a part fits only its own slot. Leave a slot out to keep it empty.
- \"hair\" may be null for a bald head. \"motion\" may be \"\" for a figure that stands still.
- \"build\" is a whole number from -50 (very thin) to 50 (very heavy); 0 is average.
- \"colors\" is optional: main colour, then accent. Without it a part keeps its own colours.
- Describe the person, not only the clothes: choose build, face shapes and marks that fit.
- When the request names something the catalogue lacks, say so in \"description\" and choose what keeps the character recognisable as what was asked. A nearby part is fine when it only looks a little different (a cardigan for a shawl). A part that would turn the character into something else is not: leave that slot empty instead. Build, face, marks, hair and its colour, pose and expression say a great deal by themselves.";

pub(crate) const MODEL_RULES: &str = "\
- One unit is half a person: a character stands 2 units tall.
- The ground is y = 0, +y is up, +z faces the viewer, +x is to the viewer's right.
- Stand the object on the ground and centre it on x = 0, z = 0.
- Every piece fills a box of \"size\" [x, y, z] centred at \"at\", then turns by \"turn\" degrees about x, y and z.
- \"color\" is an index into \"palette\". Use at most 8 colours and at most 64 pieces; 5 to 25 pieces is usual.
- Shapes: ball (ellipsoid), box (\"round\" rounds its edges), cylinder (upright along y), cone (base down, tip up), capsule (upright pill), torus (a ring standing in the x-y plane; size z is its thickness).
- Build the recognisable silhouette first, then a few details. Do not add text.";

/// The prompt that asks a language model for a recipe. Deterministic: the same brief
/// and catalogue always give the same text, and nothing but the catalogue is disclosed.
pub fn prompt(brief: &str, asset_type: AssetType) -> String {
    let catalog = wardrobe::catalog();
    let brief: String = brief.split_whitespace().collect::<Vec<_>>().join(" ");
    let brief: String = brief.chars().take(MAX_BRIEF_CHARS).collect();
    let mut out = String::new();
    out.push_str("You are writing a recipe for Asset Studio. ");
    if asset_type == AssetType::Character {
        out.push_str("It builds toy-like 3D characters from a fixed catalogue of parts.\n");
    } else {
        out.push_str("It builds simple 3D objects from a handful of primitive shapes.\n");
    }
    out.push_str(
        "Answer with one JSON object and nothing else: no explanation, no code fence.\n\n",
    );
    let _ = writeln!(out, "Request: {brief}\n");
    out.push_str("Recipe format:\n");
    if asset_type == AssetType::Character {
        out.push_str(CHARACTER_FORMAT);
        let _ = write!(out, "\n\nRules:\n{CHARACTER_RULES}\n\nIds:\n");
        character_ids(&mut out, catalog);
        let example = catalog.starters.first().map(|starter| Recipe {
            recipe_version: RECIPE_VERSION,
            asset_type: "character".to_string(),
            name: starter.name.clone(),
            description: "A courier on a delivery round.".to_string(),
            tags: vec!["kerja".to_string()],
            author: "example".to_string(),
            brief: "kurir".to_string(),
            look: Some(wardrobe::starter_look(starter)),
            model: None,
        });
        if let Some(text) = example.and_then(|recipe| serde_json::to_string(&recipe).ok()) {
            let _ = write!(out, "\nExample:\n{text}\n");
        }
    } else {
        let kind = asset_type.as_str();
        let _ = writeln!(
            out,
            "{{\n  \"recipe_version\": 1,\n  \"type\": \"{kind}\",\n  \"name\": \"<short name, in the language of the request>\",\n  \"description\": \"<one or two sentences>\",\n  \"tags\": [\"<free tag>\"],\n  \"author\": \"<your model name>\",\n  \"brief\": \"<the request, word for word>\",\n  \"model\": {{\n    \"palette\": [\"#RRGGBB\"],\n    \"pieces\": [ {{ \"shape\": \"box\", \"size\": [1, 1, 1], \"at\": [0, 0.5, 0], \"turn\": [0, 0, 0], \"color\": 0, \"round\": 0.05 }} ]\n  }}\n}}"
        );
        let _ = write!(out, "\nRules:\n{MODEL_RULES}\n");
        let example = catalog
            .props
            .iter()
            .find(|prop| prop.slug == "bunga")
            .map(|prop| Recipe {
                recipe_version: RECIPE_VERSION,
                asset_type: prop.asset_type.clone(),
                name: prop.name.clone(),
                description: "A flower in a pot.".to_string(),
                tags: prop.tags.clone(),
                author: "example".to_string(),
                brief: "bunga dalam pot".to_string(),
                look: None,
                model: Some(prop.model.clone()),
            });
        if let Some(text) = example.and_then(|recipe| serde_json::to_string(&recipe).ok()) {
            let _ = write!(out, "\nExample:\n{text}\n");
        }
    }
    out
}

/// Largest answer `parse` reads; a recipe is a few kilobytes.
pub const MAX_ANSWER_BYTES: usize = 200_000;

/// Finds the recipe in a model's answer. Models wrap JSON in prose and code fences
/// however they are asked not to, so the object is taken from the first `{` to the
/// last `}` and everything around it is ignored.
pub fn parse(answer: &str) -> Option<Recipe> {
    object_in(answer)
}

/// The JSON object inside a model's answer, read as `T`.
pub(crate) fn object_in<T: serde::de::DeserializeOwned>(answer: &str) -> Option<T> {
    if answer.len() > MAX_ANSWER_BYTES {
        return None;
    }
    let from = answer.find('{')?;
    let to = answer.rfind('}')?;
    serde_json::from_str(answer.get(from..=to)?).ok()
}

/// The follow-up for a rejected answer: the original prompt, what the model said, and
/// what was wrong with it, field by field. An unreadable answer has no issues to list.
pub fn correction(prompt: &str, answer: &str, issues: &[Issue]) -> String {
    let mut out = String::from(prompt);
    let said: String = answer.chars().take(6000).collect();
    let _ = write!(
        out,
        "\nYour previous answer was:\n{said}\n\nIt was rejected"
    );
    if issues.is_empty() {
        out.push_str(" because it did not contain one valid JSON object.\n");
    } else {
        out.push_str(" for these reasons:\n");
        for issue in issues {
            let _ = write!(out, "- {}: {}", issue.field, issue.code);
            if !issue.detail.is_empty() {
                let _ = write!(out, " ({})", issue.detail);
            }
            out.push('\n');
        }
    }
    out.push_str(
        "Answer again with the complete corrected recipe: one JSON object and nothing else.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Face, Piece, Worn};

    const NOW: &str = "2026-01-01T00:00:00Z";
    const ID: &str = "00000000-0000-4000-8000-000000000009";

    #[test]
    fn a_part_that_changes_what_someone_is_says_so_in_the_prompt() {
        // Every model asked for a ghost or a witch chose the burial shroud, because the
        // rule said to use the nearest part and nothing said what the shroud does.
        let text = prompt("nenek lampir", AssetType::Character);
        assert!(text.contains("kafan (Burial shroud: wraps the whole body"));
        assert!(text.contains("only for a pocong"));
        assert!(text.contains("leave that slot empty instead"));
        assert!(!text.contains("use the nearest parts"));
        // Parts without a hint are listed as before.
        assert!(text.contains("jacket (Jacket)"));
    }

    fn sumo_soldier() -> Recipe {
        let worn = |part: &str| Worn {
            part: part.to_string(),
            colors: vec![],
        };
        Recipe {
            asset_type: "character".into(),
            name: "Pesumo tentara".into(),
            brief: "pesumo dengan baju tentara".into(),
            author: "test-model".into(),
            look: Some(Look {
                build: 46,
                hair: Some(worn("hair-topknot")),
                face: Face {
                    eyes: "almond".into(),
                    marks: vec!["thick-brows".into()],
                    ..Face::default()
                },
                wear: [
                    ("top", "field-shirt"),
                    ("bottom", "cargo"),
                    ("shoes", "boots"),
                    ("hat", "beret"),
                ]
                .into_iter()
                .map(|(slot, part)| (slot.to_string(), worn(part)))
                .collect(),
                ..Look::default()
            }),
            ..Recipe::default()
        }
    }

    #[test]
    fn a_character_recipe_becomes_a_valid_draft() {
        let recipe = sumo_soldier();
        assert_eq!(check(&recipe), []);
        let asset = build(&recipe, ID.to_string(), NOW);
        assert_eq!(
            (asset.asset_type, asset.source),
            (AssetType::Character, Source::Imported)
        );
        assert_eq!(asset.prompt_history[0].prompt, "pesumo dengan baju tentara");
        let look = asset.character.as_ref().unwrap().look.as_ref().unwrap();
        // Fields the writer left out come from the default figure.
        assert_eq!(
            (look.pose.as_str(), look.expression.as_str()),
            ("idle", "neutral")
        );
        assert!(wardrobe::is_hex_color(&look.skin) && look.build == 46);
        assert_eq!(from_asset(&asset).look.as_ref(), Some(look));

        let gate = crate::validation::validate(&asset, &Default::default());
        assert!(
            gate.iter().all(|issue| !issue.code.starts_with("look_")),
            "{gate:?}"
        );
    }

    #[test]
    fn wrong_recipes_are_rejected_with_the_field_to_fix() {
        let mut recipe = sumo_soldier();
        recipe.name = " ".into();
        let look = recipe.look.as_mut().unwrap();
        look.wear.insert(
            "hat".into(),
            Worn {
                part: "kabuto".into(),
                colors: vec![],
            },
        );
        look.build = 90;
        let found: Vec<(&str, String)> = check(&recipe)
            .into_iter()
            .map(|i| (i.code, i.field))
            .collect();
        assert_eq!(
            found,
            [
                ("name_required", "name".to_string()),
                ("look_build_invalid", "look.build".to_string()),
                ("look_part_unknown", "look.wear.hat".to_string()),
            ]
        );

        let unknown = Recipe {
            asset_type: "vehicle".into(),
            name: "Car".into(),
            ..Recipe::default()
        };
        assert_eq!(check(&unknown)[0].code, "recipe_type_unknown");
        let no_model = Recipe {
            asset_type: "item".into(),
            name: "Car".into(),
            ..Recipe::default()
        };
        assert_eq!(check(&no_model)[0].code, "recipe_model_missing");
        let no_look = Recipe {
            asset_type: "character".into(),
            name: "X".into(),
            ..Recipe::default()
        };
        assert_eq!(check(&no_look)[0].code, "recipe_look_missing");
    }

    #[test]
    fn an_item_recipe_gets_size_pivot_and_a_grip() {
        let recipe = Recipe {
            asset_type: "item".into(),
            name: "Drum".into(),
            model: Some(Model {
                palette: vec!["#c8433b".into()],
                pieces: vec![Piece {
                    shape: "Cylinder".into(),
                    size: [0.6, 0.8, 0.6],
                    at: [0.0, 0.4, 0.0],
                    ..Piece::default()
                }],
            }),
            ..Recipe::default()
        };
        assert_eq!(check(&recipe), []);
        let asset = build(&recipe, ID.to_string(), NOW);
        let model = asset.model.as_ref().unwrap();
        assert_eq!(
            (model.palette[0].as_str(), model.pieces[0].shape.as_str()),
            ("#C8433B", "cylinder")
        );
        let item = asset.item.as_ref().unwrap();
        assert_eq!(
            (item.dimensions.width, item.dimensions.height),
            (0.51, 0.68)
        );
        assert!(item.pivot.is_some() && item.grip_anchors.len() == 1);
        let gate = crate::validation::validate(&asset, &Default::default());
        assert!(
            gate.iter()
                .all(|issue| !issue.code.starts_with("item_") && !issue.code.starts_with("model_")),
            "{gate:?}"
        );
    }

    #[test]
    fn answers_are_read_whatever_surrounds_the_json() {
        let json = serde_json::to_string(&sumo_soldier()).unwrap();
        assert_eq!(parse(&json), Some(sumo_soldier()));
        let chatty = format!("Sure! Here is the recipe:\n```json\n{json}\n```\nLet me know.");
        assert_eq!(parse(&chatty), Some(sumo_soldier()));
        assert_eq!(parse("I cannot help with that."), None);
        assert_eq!(parse("{ not json }"), None);
        assert_eq!(parse(&"{".repeat(MAX_ANSWER_BYTES + 1)), None);

        let issues = [issue("look_part_unknown", "look.wear.hat", "kabuto")];
        let follow_up = correction("PROMPT\n", "old answer", &issues);
        assert!(follow_up.starts_with("PROMPT\n"));
        assert!(
            follow_up.contains("old answer")
                && follow_up.contains("- look.wear.hat: look_part_unknown (kabuto)")
        );
        assert!(
            correction("P", "gibberish", &[]).contains("did not contain one valid JSON object")
        );
    }

    #[test]
    fn the_prompt_is_deterministic_and_lists_what_the_catalogue_has() {
        let text = prompt("  pesumo  dengan\nbaju tentara ", AssetType::Character);
        assert_eq!(
            text,
            prompt("pesumo dengan baju tentara", AssetType::Character)
        );
        assert!(text.contains("Request: pesumo dengan baju tentara\n"));
        for id in [
            "hair-topknot",
            "mawashi",
            "field-shirt",
            "thick-brows",
            "salute",
            "\"build\"",
        ] {
            assert!(text.contains(id), "prompt lacks {id}");
        }
        // The example in the prompt is itself a recipe the studio accepts.
        let example: Recipe =
            serde_json::from_str(text.rsplit("Example:\n").next().unwrap().trim()).unwrap();
        assert_eq!(check(&example), []);

        let item = prompt("perahu nelayan", AssetType::Item);
        assert!(
            item.contains("\"type\": \"item\"")
                && item.contains("torus")
                && !item.contains("hair-topknot")
        );
        let example: Recipe =
            serde_json::from_str(item.rsplit("Example:\n").next().unwrap().trim()).unwrap();
        assert_eq!(check(&example), []);
        assert!(
            prompt(&"x".repeat(5000), AssetType::Item).len() < item.len() + MAX_BRIEF_CHARS + 16
        );
    }
}
