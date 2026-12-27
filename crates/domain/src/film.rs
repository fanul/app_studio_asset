//! Films: short silent explainers played from the library's own characters and objects.
//!
//! A film is a list of shots. Each shot runs a few seconds from one camera position,
//! shows one line of text, and moves a few cast members from one placement to another.
//! That is deliberately little: it is enough to explain how a cloud forms, it can be
//! checked field by field, and a language model can write it.
//!
//! The writing method in `prompt` follows the short-form scripting conventions that
//! agent-skill repositories on GitHub agree on (a hook in the first seconds, one idea,
//! a new picture every few seconds, a few words of text per card, a payoff that
//! answers the hook), adapted to a film with captions instead of a voice.

use crate::assets;
use crate::manifest::{Asset, AssetType, CastMember, Film, PromptRecord, Shot, Source};
use crate::recipes::{self, Recipe, issue};
use crate::validation::Issue;
use crate::wardrobe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

pub const BACKDROPS: [&str; 7] = ["day", "dusk", "night", "sea", "sky", "field", "indoor"];
pub const FRAMES: [&str; 3] = ["wide", "medium", "close"];
pub const EASES: [&str; 4] = ["linear", "in", "out", "in_out"];
pub const MAX_SHOTS: usize = 24;
pub const MIN_SHOT_SECONDS: f64 = 1.5;
pub const MAX_SHOT_SECONDS: f64 = 12.0;
pub const MAX_FILM_SECONDS: f64 = 180.0;
pub const MAX_CAST: usize = 12;
pub const MAX_CUES: usize = 10;
pub const MAX_COPIES: u32 = 24;
/// The stage a camera can see: nothing is placed further out than this.
pub const STAGE_REACH: f64 = 14.0;
pub const MAX_SCALE: f64 = 6.0;
pub const MAX_CAPTION_CHARS: usize = 110;
pub const MAX_IDEA_CHARS: usize = 600;

/// A rule the film breaks. `code` doubles as the localization key (`issue.<code>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilmIssue {
    pub code: &'static str,
    pub field: String,
    pub detail: String,
}

/// Total running time in seconds.
pub fn duration(film: &Film) -> f64 {
    film.shots.iter().map(|shot| shot.seconds).sum()
}

/// A silent film is read, so a caption may hold about three words for every second the
/// shot lasts: few enough to finish reading before the cut.
pub fn caption_word_limit(seconds: f64) -> usize {
    ((seconds * 3.0).round() as usize + 1).clamp(4, 16)
}

fn in_reach(at: &[f64; 3]) -> bool {
    at.iter().all(|value| value.is_finite())
        && at[0].abs() <= STAGE_REACH
        && at[2].abs() <= STAGE_REACH
        && (-1.0..=STAGE_REACH).contains(&at[1])
}

fn listed(known: &[wardrobe::Named], id: &str) -> bool {
    id.is_empty() || known.iter().any(|entry| entry.id == id)
}

pub fn issues(film: &Film) -> Vec<FilmIssue> {
    let catalog = wardrobe::catalog();
    let mut found = Vec::new();
    let mut report = |code: &'static str, field: String, detail: String| {
        found.push(FilmIssue {
            code,
            field,
            detail,
        });
    };

    if film.cast.len() > MAX_CAST {
        report(
            "film_cast_too_large",
            "film.cast".into(),
            film.cast.len().to_string(),
        );
    }
    let mut ids: Vec<&str> = Vec::new();
    for (index, member) in film.cast.iter().enumerate() {
        if !assets::is_safe_slug(&member.id) || ids.contains(&member.id.as_str()) {
            report(
                "film_cast_id_invalid",
                format!("film.cast.{index}.id"),
                member.id.clone(),
            );
        }
        ids.push(&member.id);
    }

    if film.shots.is_empty() || film.shots.len() > MAX_SHOTS {
        report(
            "film_shots_invalid",
            "film.shots".into(),
            film.shots.len().to_string(),
        );
    }
    if duration(film) > MAX_FILM_SECONDS {
        report(
            "film_too_long",
            "film.shots".into(),
            format!("{:.1}", duration(film)),
        );
    }
    for (index, shot) in film.shots.iter().take(MAX_SHOTS).enumerate() {
        let field = |name: &str| format!("film.shots.{index}.{name}");
        let seconds_ok = shot.seconds.is_finite()
            && (MIN_SHOT_SECONDS..=MAX_SHOT_SECONDS).contains(&shot.seconds);
        if !seconds_ok {
            report(
                "film_shot_seconds_invalid",
                field("seconds"),
                shot.seconds.to_string(),
            );
        }
        let words = shot.caption.split_whitespace().count();
        let limit = caption_word_limit(shot.seconds);
        if words > limit || shot.caption.chars().count() > MAX_CAPTION_CHARS {
            report(
                "film_caption_too_long",
                field("caption"),
                format!("{words} words, at most {limit}"),
            );
        }
        if !shot.backdrop.is_empty() && !BACKDROPS.contains(&shot.backdrop.as_str()) {
            report(
                "film_backdrop_unknown",
                field("backdrop"),
                shot.backdrop.clone(),
            );
        }
        let camera = &shot.camera;
        if !camera.frame.is_empty() && !FRAMES.contains(&camera.frame.as_str()) {
            report(
                "film_frame_unknown",
                field("camera.frame"),
                camera.frame.clone(),
            );
        }
        let camera_ok = in_reach(&camera.at)
            && camera.to.as_ref().is_none_or(in_reach)
            && camera.angle.is_finite()
            && camera.angle.abs() <= 180.0;
        if !camera_ok {
            report("film_position_invalid", field("camera"), String::new());
        }
        if shot.cues.len() > MAX_CUES {
            report(
                "film_cues_too_many",
                field("cues"),
                shot.cues.len().to_string(),
            );
        }
        for (at, cue) in shot.cues.iter().take(MAX_CUES).enumerate() {
            let field = |name: &str| format!("film.shots.{index}.cues.{at}.{name}");
            if !ids.contains(&cue.cast.as_str()) {
                report("film_cast_unknown", field("cast"), cue.cast.clone());
            }
            let placed = |placement: &crate::manifest::Placement| {
                in_reach(&placement.at)
                    && placement.scale.is_finite()
                    && (0.0..=MAX_SCALE).contains(&placement.scale)
            };
            if !placed(&cue.from) || !cue.to.as_ref().is_none_or(placed) {
                report("film_position_invalid", field("from"), String::new());
            }
            let spread_ok = cue
                .spread
                .iter()
                .all(|v| v.is_finite() && v.abs() <= STAGE_REACH);
            if cue.copies > MAX_COPIES || !spread_ok || !cue.turn.is_finite() {
                report(
                    "film_copies_invalid",
                    field("copies"),
                    cue.copies.to_string(),
                );
            }
            if !listed(&catalog.poses, &cue.pose) {
                report("look_pose_unknown", field("pose"), cue.pose.clone());
            }
            if !listed(&catalog.expressions, &cue.expression) {
                report(
                    "look_expression_unknown",
                    field("expression"),
                    cue.expression.clone(),
                );
            }
            if !listed(&catalog.motions, &cue.motion) {
                report("look_motion_unknown", field("motion"), cue.motion.clone());
            }
            if !cue.ease.is_empty() && !EASES.contains(&cue.ease.as_str()) {
                report("film_ease_unknown", field("ease"), cue.ease.clone());
            }
        }
    }
    found
}

/// One entry of the cast as a writer gives it: an asset the library already has, named
/// by its slug, or a recipe for a new one.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ScriptCast {
    pub id: String,
    #[serde(rename = "use")]
    pub uses: String,
    pub recipe: Option<Recipe>,
}

/// A film as it is written, before its cast is resolved to library assets.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FilmScript {
    pub title: String,
    pub logline: String,
    pub author: String,
    /// The idea the script answers, kept as provenance.
    pub brief: String,
    pub cast: Vec<ScriptCast>,
    pub shots: Vec<Shot>,
}

/// A library asset a film may cast.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct CastOption {
    pub slug: String,
    pub name: String,
    pub kind: String,
    pub note: String,
}

/// Which library assets can appear in a film: anything with a figure or a 3D shape.
pub fn cast_option(asset: &Asset) -> Option<CastOption> {
    let figure = asset
        .character
        .as_ref()
        .is_some_and(|profile| profile.look.is_some());
    let shaped = asset
        .model
        .as_ref()
        .is_some_and(|model| !model.pieces.is_empty());
    if !(figure || shaped) || asset.film.is_some() {
        return None;
    }
    let mut note: String = asset
        .description
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if note.chars().count() > 90 {
        note = note.chars().take(90).collect();
    }
    Some(CastOption {
        slug: asset.slug.clone(),
        name: asset.name.clone(),
        kind: asset.asset_type.as_str().to_string(),
        note,
    })
}

/// Everything wrong with a script. `target` is the running time that was asked for;
/// the script may miss it by a tenth (at least two seconds).
pub fn check(script: &FilmScript, library: &[CastOption], target: Option<f64>) -> Vec<Issue> {
    let mut found = Vec::new();
    let title = script.title.trim();
    if title.is_empty() || title.chars().count() > recipes::MAX_NAME_CHARS {
        found.push(issue("name_required", "title", ""));
    }
    let mut cast = Vec::new();
    for (index, member) in script.cast.iter().enumerate() {
        let field = format!("cast.{index}");
        let uses = member.uses.trim();
        match (&member.recipe, uses.is_empty()) {
            (None, false) => {
                if !library.iter().any(|option| option.slug == uses) {
                    found.push(issue("film_cast_missing", &format!("{field}.use"), uses));
                }
            }
            (Some(recipe), true) => {
                for problem in recipes::check(recipe) {
                    let at = format!("{field}.recipe.{}", problem.field);
                    found.push(issue(problem.code, &at, &problem.detail));
                }
            }
            _ => found.push(issue("film_cast_source_invalid", &field, &member.id)),
        }
        cast.push(CastMember {
            id: member.id.clone(),
            asset_id: String::new(),
        });
    }
    let film = Film {
        logline: script.logline.clone(),
        cast,
        shots: script.shots.clone(),
    };
    for problem in issues(&film) {
        // Script fields start at the top, not at `film`.
        let field = problem.field.trim_start_matches("film.");
        found.push(issue(problem.code, field, &problem.detail));
    }
    if let Some(target) = target {
        let total = duration(&film);
        if (total - target).abs() > (target * 0.1).max(2.0) {
            found.push(issue(
                "film_length_off",
                "shots",
                &format!("{total:.1} of {target:.0} seconds"),
            ));
        }
    }
    found
}

/// The animation asset for a checked script. `cast_assets` maps each cast id to the
/// library asset that plays it.
pub fn build(
    script: &FilmScript,
    cast_assets: &BTreeMap<String, String>,
    id: String,
    now: &str,
) -> Asset {
    let mut asset = assets::new_asset(id, AssetType::Animation, &script.title, now);
    asset.description = script.logline.trim().to_string();
    asset.source = Source::Imported;
    let author = script.author.trim();
    asset.author = if author.is_empty() { "script" } else { author }.to_string();
    let brief = script.brief.trim();
    if !brief.is_empty() {
        asset.prompt_history.push(PromptRecord {
            prompt: brief.to_string(),
            model: asset.author.clone(),
            created_at: now.to_string(),
            ..PromptRecord::default()
        });
    }
    asset.film = Some(Film {
        logline: script.logline.trim().to_string(),
        cast: script
            .cast
            .iter()
            .map(|member| CastMember {
                id: member.id.clone(),
                asset_id: cast_assets.get(&member.id).cloned().unwrap_or_default(),
            })
            .collect(),
        shots: script.shots.clone(),
    });
    assets::normalize(&mut asset);
    asset
}

pub fn parse(answer: &str) -> Option<FilmScript> {
    recipes::object_in(answer)
}

const METHOD: &str = "\
How to write it:
- One idea. Say it to yourself in one sentence first; that sentence is the logline.
- Decide the last shot before the middle: it states the one thing to remember.
- The first shot is a hook: a question or a surprising picture that the last shot answers. Three seconds at most.
- Every shot adds one new fact and follows from the one before it (\"so\", \"but\"), never \"and then\".
- A new picture every 3 to 6 seconds. Each shot must look different from its neighbours: change the framing, the place or who is on screen.
- Show it happening. If the caption says water rises, something on screen rises.
- The film is silent. The caption is all the viewer reads, so keep it to about 3 words per second of the shot, plain words, no exclamation marks, in the language of the idea.
- A guide character may point, react and look on, but the thing being explained does the acting.";

const STAGING: &str = "\
Staging:
- The stage is seen from the front. x runs left (-) to right (+), y is height above the ground, z comes towards the viewer. Keep everything within x -6..6, y 0..7, z -3..3.
- A character is 2 units tall and stands at y = 0. Objects stand on y = 0 unless they fly.
- A cue puts one cast member in the shot. \"from\" is where it is when the shot starts; \"to\", when given, is where it has moved by the end. Scale 1 is natural size; scale 0 is invisible, so from scale 0 to scale 1 makes it appear and the reverse makes it vanish.
- \"copies\" repeats a cast member (drops, bubbles, birds) and \"spread\" [x, y, z] scatters the copies around the placement. Copies start one after another, so rising drops look like a stream.
- \"turn\" is in degrees: 0 faces the viewer, 90 faces right, -90 faces left. A character that moves sideways walks by itself.
- Camera \"frame\": wide shows the whole stage, medium a group, close one face or thing. \"at\" is the point it looks at and \"to\" where that point drifts to. Use \"angle\" (-40..40) sparingly.
- Shots are cuts: a cast member that should stay must be given a cue again in the next shot, at the place it had reached.";

/// The prompt that asks a language model for a film script. Deterministic for the same
/// idea, length and library.
pub fn prompt(idea: &str, seconds: f64, library: &[CastOption]) -> String {
    let catalog = wardrobe::catalog();
    let idea: String = idea.split_whitespace().collect::<Vec<_>>().join(" ");
    let idea: String = idea.chars().take(MAX_IDEA_CHARS).collect();
    let shots = ((seconds / 5.0).round() as usize).clamp(3, MAX_SHOTS);
    let mut out = String::new();
    out.push_str(
        "You are the screenwriter and director of a short silent explainer film for Asset Studio. ",
    );
    out.push_str("The film is played with toy-like 3D characters and simple 3D objects, with one line of text on screen per shot.\n");
    out.push_str(
        "Answer with one JSON object and nothing else: no explanation, no code fence.\n\n",
    );
    let _ = writeln!(out, "Idea: {idea}");
    let _ = writeln!(
        out,
        "Length: {seconds:.0} seconds in about {shots} shots. The shots' seconds must add up to {seconds:.0}.\n"
    );
    let _ = writeln!(out, "{METHOD}\n");
    let _ = writeln!(out, "{STAGING}\n");

    out.push_str("Script format:\n");
    out.push_str(r##"{
  "title": "<short title, in the language of the idea>",
  "logline": "<the one idea, in one sentence>",
  "cast": [
    { "id": "<short-lowercase-id>", "use": "<slug of a library asset>" },
    { "id": "<short-lowercase-id>", "recipe": { <a recipe for something the library lacks> } }
  ],
  "shots": [
    {
      "seconds": 4,
      "caption": "<the words on screen>",
      "picture": "<what we see, one sentence>",
      "backdrop": "<backdrop id>",
      "camera": { "frame": "wide", "at": [0, 1.5, 0], "to": [0, 2.5, 0], "angle": 0 },
      "cues": [
        { "cast": "<cast id>", "from": { "at": [-2, 0, 0], "scale": 1 }, "to": { "at": [0, 0, 0], "scale": 1 },
          "pose": "<pose id>", "expression": "<expression id>", "motion": "", "turn": 0, "copies": 1, "spread": [0, 0, 0], "ease": "in_out" }
      ]
    }
  ]
}
"##);
    let _ = writeln!(out, "\nbackdrop: {}", BACKDROPS.join(", "));
    let _ = writeln!(out, "camera.frame: {}", FRAMES.join(", "));
    let _ = writeln!(out, "ease: {}", EASES.join(", "));
    let ids = |entries: &[wardrobe::Named]| {
        entries
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(out, "pose (characters only): {}", ids(&catalog.poses));
    let _ = writeln!(
        out,
        "expression (characters only): {}",
        ids(&catalog.expressions)
    );
    let _ = writeln!(
        out,
        "motion (characters only, or \"\"): {}",
        ids(&catalog.motions)
    );
    let _ = writeln!(
        out,
        "Limits: at most {MAX_CAST} cast members, {MAX_CUES} cues per shot, {MAX_COPIES} copies per cue, shots of {MIN_SHOT_SECONDS} to {MAX_SHOT_SECONDS:.0} seconds."
    );

    out.push_str("\nCast from the library (prefer these; give the slug in \"use\"):\n");
    if library.is_empty() {
        out.push_str("  (the library is empty: write a recipe for every cast member)\n");
    }
    for option in library {
        let note = if option.note.is_empty() {
            String::new()
        } else {
            format!(": {}", option.note)
        };
        let _ = writeln!(
            out,
            "  {} ({}, {}){note}",
            option.slug, option.kind, option.name
        );
    }

    out.push_str("\nA cast member the library lacks is written as a recipe. A sun, a drop, a mountain or an arrow is an object; only people are characters.\n");
    out.push_str("Object recipe: { \"type\": \"item\", \"name\": \"...\", \"model\": { \"palette\": [\"#RRGGBB\"], \"pieces\": [ { \"shape\": \"ball\", \"size\": [1, 1, 1], \"at\": [0, 0.5, 0], \"turn\": [0, 0, 0], \"color\": 0, \"round\": 0 } ] } }\n");
    let _ = writeln!(out, "{}", recipes::MODEL_RULES);
    out.push_str("- In a film an object's own \"at\" is relative to where its cue places it: build it around x = 0, z = 0, resting on y = 0.\n");
    out.push_str("\nCharacter recipe: { \"type\": \"character\", \"name\": \"...\", \"look\": { \"skin\": \"#RRGGBB\", \"hair\": { \"part\": \"<hair id>\" }, \"face\": { \"eyes\": \"<id>\", \"nose\": \"<id>\", \"mouth\": \"<id>\", \"marks\": [] }, \"build\": 0, \"expression\": \"<id>\", \"pose\": \"<id>\", \"wear\": { \"<slot id>\": { \"part\": \"<part id>\" } } } }\n");
    let _ = writeln!(out, "{}", recipes::CHARACTER_RULES);
    out.push_str("Character ids:\n");
    recipes::character_ids(&mut out, catalog);

    out.push_str("\nBefore you answer, check: the seconds add up; every caption fits its shot; every cue names a cast id; every \"use\" is a slug from the list; the last shot answers the first.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Cue, FilmCamera, Model, Piece, Placement};

    fn library() -> Vec<CastOption> {
        vec![CastOption {
            slug: "guru".into(),
            name: "Guru".into(),
            kind: "character".into(),
            note: String::new(),
        }]
    }

    fn drop_recipe() -> Recipe {
        Recipe {
            asset_type: "item".into(),
            name: "Tetes air".into(),
            model: Some(Model {
                palette: vec!["#6FBDE6".into()],
                pieces: vec![Piece {
                    shape: "ball".into(),
                    size: [0.2, 0.26, 0.2],
                    at: [0.0, 0.13, 0.0],
                    ..Piece::default()
                }],
            }),
            ..Recipe::default()
        }
    }

    fn cue(cast: &str, from: [f64; 3], to: Option<[f64; 3]>) -> Cue {
        Cue {
            cast: cast.into(),
            from: Placement {
                at: from,
                scale: 1.0,
            },
            to: to.map(|at| Placement { at, scale: 1.0 }),
            ..Cue::default()
        }
    }

    fn script() -> FilmScript {
        let shot = |seconds: f64, caption: &str, cues: Vec<Cue>| Shot {
            seconds,
            caption: caption.into(),
            picture: "x".into(),
            backdrop: "sea".into(),
            camera: FilmCamera {
                frame: "wide".into(),
                at: [0.0, 1.5, 0.0],
                ..FilmCamera::default()
            },
            cues,
        };
        let mut rising = cue("tetes", [0.0, 0.2, 0.0], Some([0.0, 5.0, 0.0]));
        rising.copies = 12;
        rising.spread = [3.0, 0.5, 1.0];
        let mut guide = cue("guru", [-4.0, 0.0, 0.0], None);
        guide.pose = "point".into();
        guide.expression = "happy".into();
        FilmScript {
            title: "Terjadinya awan".into(),
            logline: "Air laut menguap, naik, mendingin, lalu menjadi awan.".into(),
            brief: "terjadinya awan".into(),
            cast: vec![
                ScriptCast {
                    id: "guru".into(),
                    uses: "guru".into(),
                    recipe: None,
                },
                ScriptCast {
                    id: "tetes".into(),
                    uses: String::new(),
                    recipe: Some(drop_recipe()),
                },
            ],
            shots: vec![
                shot(3.0, "Dari mana awan datang?", vec![guide.clone()]),
                shot(5.0, "Matahari memanaskan air laut", vec![guide, rising]),
            ],
            ..FilmScript::default()
        }
    }

    #[test]
    fn a_sound_script_passes_and_builds_an_animation_asset() {
        let script = script();
        assert_eq!(check(&script, &library(), Some(8.0)), []);
        let cast: BTreeMap<String, String> = [("guru", "id-guru"), ("tetes", "id-tetes")]
            .into_iter()
            .map(|(id, asset)| (id.to_string(), asset.to_string()))
            .collect();
        let asset = build(
            &script,
            &cast,
            "00000000-0000-4000-8000-00000000000a".into(),
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(asset.asset_type, AssetType::Animation);
        let film = asset.film.as_ref().unwrap();
        assert_eq!(duration(film), 8.0);
        assert_eq!(film.cast[1].asset_id, "id-tetes");
        assert_eq!(
            crate::relations::referenced_ids(&asset),
            ["id-guru", "id-tetes"]
        );
        assert_eq!(issues(film), []);
    }

    #[test]
    fn wrong_scripts_name_the_field_to_fix() {
        let mut script = script();
        script.cast[0].uses = "profesor".into();
        script.cast[1]
            .recipe
            .as_mut()
            .unwrap()
            .model
            .as_mut()
            .unwrap()
            .pieces[0]
            .shape = "blob".into();
        script.shots[0].caption =
            "Awan itu datang dari uap air laut yang naik tinggi sekali ke langit biru".into();
        script.shots[1].cues[1].cast = "uap".into();
        script.shots[1].cues[0].pose = "moonwalk".into();
        script.shots[1].backdrop = "mars".into();
        script.shots[1].cues[1].copies = 500;
        let found: Vec<(&str, String)> = check(&script, &library(), Some(30.0))
            .into_iter()
            .map(|i| (i.code, i.field))
            .collect();
        assert_eq!(
            found,
            [
                ("film_cast_missing", "cast.0.use".to_string()),
                (
                    "model_shape_unknown",
                    "cast.1.recipe.model.pieces.0".to_string()
                ),
                ("film_caption_too_long", "shots.0.caption".to_string()),
                ("film_backdrop_unknown", "shots.1.backdrop".to_string()),
                ("look_pose_unknown", "shots.1.cues.0.pose".to_string()),
                ("film_cast_unknown", "shots.1.cues.1.cast".to_string()),
                ("film_copies_invalid", "shots.1.cues.1.copies".to_string()),
                ("film_length_off", "shots".to_string()),
            ]
        );
        let both = ScriptCast {
            id: "x".into(),
            uses: "guru".into(),
            recipe: Some(drop_recipe()),
        };
        let bad = FilmScript {
            title: "T".into(),
            cast: vec![both],
            ..FilmScript::default()
        };
        let codes: Vec<&str> = check(&bad, &library(), None)
            .iter()
            .map(|i| i.code)
            .collect();
        assert_eq!(codes, ["film_cast_source_invalid", "film_shots_invalid"]);
    }

    #[test]
    fn captions_get_about_three_words_a_second() {
        assert_eq!(caption_word_limit(1.5), 6);
        assert_eq!(caption_word_limit(4.0), 13);
        assert_eq!(caption_word_limit(12.0), 16);
    }

    #[test]
    fn the_prompt_carries_the_method_the_library_and_the_ids() {
        let text = prompt(" terjadinya   awan ", 30.0, &library());
        assert_eq!(text, prompt("terjadinya awan", 30.0, &library()));
        for needle in [
            "Idea: terjadinya awan",
            "Length: 30 seconds in about 6 shots",
            "guru (character, Guru)",
            "hair-topknot",
            "torus",
            "backdrop: day",
            "The film is silent",
        ] {
            assert!(text.contains(needle), "prompt lacks {needle}");
        }
        assert!(prompt("x", 30.0, &[]).contains("the library is empty"));
        let json = serde_json::to_string(&script()).unwrap();
        assert_eq!(parse(&format!("```json\n{json}\n```")), Some(script()));
    }
}
