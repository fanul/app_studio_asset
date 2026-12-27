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
use crate::manifest::{
    Asset, AssetType, CastMember, Cue, Film, FilmChapter, PromptRecord, Shot, Source,
};
use crate::recipes::{self, Recipe, issue};
use crate::validation::Issue;
use crate::wardrobe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

pub const BACKDROPS: [&str; 9] = [
    "day", "dusk", "night", "sea", "sky", "field", "indoor", "arena", "stage",
];
pub const FRAMES: [&str; 3] = ["wide", "medium", "close"];
pub const EASES: [&str; 6] = ["linear", "in", "out", "in_out", "back", "bounce"];
/// Set dressing the player knows how to build.
pub const SCENERY: [&str; 15] = [
    "hills",
    "mountains",
    "trees",
    "palms",
    "bushes",
    "rocks",
    "grass",
    "houses",
    "graves",
    "fence",
    "clouds",
    "birds",
    "sun",
    "moon",
    "stars",
];
pub const EFFECTS: [&str; 7] = [
    "rain",
    "snow",
    "mist",
    "fireflies",
    "leaves",
    "dust",
    "bubbles",
];
pub const TRANSITIONS: [&str; 2] = ["cut", "fade"];
/// Motions that move the whole thing rather than its limbs, so objects can have them.
pub const OBJECT_MOTIONS: [&str; 7] = ["float", "spin", "sway", "pulse", "shake", "hop", "flicker"];
pub const MAX_SCENERY: usize = 6;
pub const MIN_CAST_SIZE: f64 = 0.03;
pub const MAX_CAST_SIZE: f64 = 40.0;
pub const MAX_SHOTS: usize = 480;
pub const MIN_SHOT_SECONDS: f64 = 1.5;
pub const MAX_SHOT_SECONDS: f64 = 12.0;
pub const MAX_FILM_SECONDS: f64 = 1800.0;
pub const MAX_CAST: usize = 72;
/// What a film written in one answer is told to keep its cast to.
pub const SHORT_CAST: usize = 12;
pub const MAX_CUES: usize = 14;
pub const MAX_COPIES: u32 = 24;
/// The stage a camera can see: nothing is placed further out than this.
pub const STAGE_REACH: f64 = 14.0;
pub const MAX_SCALE: f64 = 6.0;
pub const MAX_CAPTION_CHARS: usize = 110;
pub const MAX_IDEA_CHARS: usize = 600;
/// How much a cast member's note may say about what it stands for.
pub const MAX_NOTE_CHARS: usize = 160;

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
        let sized = member.size == 0.0
            || (member.size.is_finite() && (MIN_CAST_SIZE..=MAX_CAST_SIZE).contains(&member.size));
        if !sized {
            report(
                "film_cast_size_invalid",
                format!("film.cast.{index}.size"),
                member.size.to_string(),
            );
        }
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
    let mut after = 0;
    for (index, chapter) in film.chapters.iter().enumerate() {
        // Chapters go forward through the shots, and the first one starts the film.
        let placed = chapter.shot < film.shots.len()
            && (if index == 0 {
                chapter.shot == 0
            } else {
                chapter.shot > after
            });
        if !placed || chapter.title.trim().is_empty() {
            report(
                "film_chapters_invalid",
                format!("film.chapters.{index}"),
                chapter.shot.to_string(),
            );
        }
        after = chapter.shot;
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
        for (at, kind) in shot.scenery.iter().enumerate() {
            if at >= MAX_SCENERY || !SCENERY.contains(&kind.as_str()) {
                report(
                    "film_scenery_unknown",
                    format!("film.shots.{index}.scenery.{at}"),
                    kind.clone(),
                );
            }
        }
        if !shot.effect.is_empty() && !EFFECTS.contains(&shot.effect.as_str()) {
            report("film_effect_unknown", field("effect"), shot.effect.clone());
        }
        if !shot.transition.is_empty() && !TRANSITIONS.contains(&shot.transition.as_str()) {
            report(
                "film_transition_unknown",
                field("transition"),
                shot.transition.clone(),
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
            if !listed(&catalog.motions, &cue.motion)
                && !OBJECT_MOTIONS.contains(&cue.motion.as_str())
            {
                report("look_motion_unknown", field("motion"), cue.motion.clone());
            }
            let timed = cue.start.is_finite()
                && cue.end.is_finite()
                && (0.0..1.0).contains(&cue.start)
                && (cue.end == 0.0 || (cue.end > cue.start && cue.end <= 1.0));
            if !timed {
                report(
                    "film_cue_timing_invalid",
                    field("start"),
                    format!("{} to {}", cue.start, cue.end),
                );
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
    /// Its real size on stage in units: see `CastMember::size`.
    pub size: f64,
    /// What it is for in the film, for whoever writes the shots.
    pub note: String,
    /// `guide` for a presenter; anything else is a subject of the film.
    pub role: String,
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
    /// The parts of a long film; empty for a film written in one piece.
    pub chapters: Vec<FilmChapter>,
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
    if note.chars().count() > 200 {
        note = note.chars().take(200).collect();
    }
    Some(CastOption {
        slug: asset.slug.clone(),
        name: asset.name.clone(),
        kind: asset.asset_type.as_str().to_string(),
        note,
    })
}

/// Whether a cue shows anything happening: it travels, changes size or has a motion.
/// Breathing does not count: everyone breathes, and a shot of people breathing is a
/// still picture.
fn moves(cue: &Cue) -> bool {
    (!cue.motion.is_empty() && cue.motion != "breathe")
        || cue
            .to
            .as_ref()
            .is_some_and(|to| to.at != cue.from.at || to.scale != cue.from.scale)
}

/// Whether two shots put the same cast in the same places against the same backdrop in
/// the same framing: the second then reads as the first one frozen.
fn same_staging(a: &Shot, b: &Shot) -> bool {
    let places = |shot: &Shot| {
        let mut places: Vec<(String, [i64; 3])> = shot
            .cues
            .iter()
            .map(|cue| (cue.cast.clone(), cue.from.at.map(|v| v.round() as i64)))
            .collect();
        places.sort();
        places
    };
    a.backdrop == b.backdrop && a.camera.frame == b.camera.frame && places(a) == places(b)
}

/// Whether a caption is a piece of a sentence rather than a line that reads by itself:
/// one or two words, or a line that starts in lower case because it continues the
/// shot before.
fn fragment(caption: &str) -> bool {
    let caption = caption.trim();
    !caption.is_empty()
        && (caption.split_whitespace().count() < 3
            || caption.chars().next().is_some_and(char::is_lowercase))
}

/// One thing a viewer would trip over in one shot.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub shot: usize,
    /// `no_subject`, `still`, `repeat` or `fragment`.
    pub code: &'static str,
}

/// How a film reads: which shots do not show what they talk about, do not move, repeat
/// the shot before or cut a sentence in two.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    pub shots: usize,
    /// Shots with at least one finding.
    pub flagged: usize,
    pub counts: BTreeMap<&'static str, usize>,
    pub findings: Vec<Finding>,
}

/// Looks at a film the way a viewer would. `guides` are the cast ids of its
/// presenters; a shot that shows nobody else does not show its subject.
pub fn review(film: &Film, guides: &[String]) -> Review {
    let mut findings = Vec::new();
    for (index, shot) in film.shots.iter().enumerate() {
        let mut find = |code| findings.push(Finding { shot: index, code });
        let only_guides = shot.cues.iter().all(|cue| guides.contains(&cue.cast));
        if !guides.is_empty() && only_guides {
            find("no_subject");
        }
        if !shot.cues.iter().any(moves) {
            find("still");
        }
        // A chapter opens on a fade and its title, so it may start where the last one ended.
        let opens_chapter = film.chapters.iter().any(|chapter| chapter.shot == index);
        if index > 0 && !opens_chapter && same_staging(&film.shots[index - 1], shot) {
            find("repeat");
        }
        if fragment(&shot.caption) {
            find("fragment");
        }
    }
    let mut counts = BTreeMap::new();
    let mut flagged: Vec<usize> = Vec::new();
    for finding in &findings {
        *counts.entry(finding.code).or_insert(0) += 1;
        if flagged.last() != Some(&finding.shot) {
            flagged.push(finding.shot);
        }
    }
    Review {
        shots: film.shots.len(),
        flagged: flagged.len(),
        counts,
        findings,
    }
}

/// Everything wrong with a script. `target` is the running time that was asked for;
/// the script may miss it by a tenth (at least two seconds).
pub fn check(script: &FilmScript, library: &[CastOption], target: Option<f64>) -> Vec<Issue> {
    let mut found = Vec::new();
    let title = script.title.trim();
    if title.is_empty() || title.chars().count() > recipes::MAX_NAME_CHARS {
        found.push(issue("name_required", "title", ""));
    }
    let cast = cast_issues(&script.cast, library, &mut found);
    let film = Film {
        logline: script.logline.clone(),
        cast,
        shots: script.shots.clone(),
        chapters: script.chapters.clone(),
    };
    for problem in issues(&film) {
        // Script fields start at the top, not at `film`.
        let field = problem.field.trim_start_matches("film.");
        found.push(issue(problem.code, field, &problem.detail));
    }
    // What a viewer would trip over is not accepted from a writer either.
    let guides: Vec<String> = script
        .cast
        .iter()
        .filter(|member| member.role == "guide")
        .map(|member| member.id.clone())
        .collect();
    for finding in review(&film, &guides).findings {
        let (code, field) = match finding.code {
            "no_subject" => ("film_shot_no_subject", "cues"),
            "still" => ("film_shot_still", "cues"),
            "repeat" => ("film_shot_repeats", "cues"),
            _ => ("film_caption_fragment", "caption"),
        };
        found.push(issue(code, &format!("shots.{}.{field}", finding.shot), ""));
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

/// What is wrong with a cast as a writer gave it, added to `found`; returns the cast
/// with no assets resolved yet, for checking the shots against.
pub(crate) fn cast_issues(
    script_cast: &[ScriptCast],
    library: &[CastOption],
    found: &mut Vec<Issue>,
) -> Vec<CastMember> {
    let mut cast = Vec::new();
    for (index, member) in script_cast.iter().enumerate() {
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
        // A writer has to say how big everything is: sizes left to chance are how a
        // water drop ends up larger than the cloud it belongs to.
        if member.size == 0.0 {
            found.push(issue(
                "film_cast_size_missing",
                &format!("{field}.size"),
                &member.id,
            ));
        }
        cast.push(CastMember {
            id: member.id.clone(),
            asset_id: String::new(),
            size: member.size,
            guide: member.role == "guide",
            note: member.note.trim().chars().take(MAX_NOTE_CHARS).collect(),
        });
    }
    cast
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
                size: member.size,
                guide: member.role == "guide",
                note: member.note.trim().chars().take(MAX_NOTE_CHARS).collect(),
            })
            .collect(),
        shots: script.shots.clone(),
        chapters: script.chapters.clone(),
    });
    assets::normalize(&mut asset);
    asset
}

/// What a film is made of, for the log and for the page.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FilmStats {
    pub seconds: f64,
    pub shots: usize,
    pub cast: usize,
    pub cues: usize,
    /// Cues that travel, change size or have a motion.
    pub moving_cues: usize,
    /// Everything on screen at once in the busiest shot, copies counted.
    pub most_performers: u32,
    pub caption_words: usize,
    pub scenery: usize,
    pub effects: usize,
}

pub fn stats(film: &Film) -> FilmStats {
    let performers = |shot: &Shot| shot.cues.iter().map(|cue| cue.copies.max(1)).sum::<u32>();
    FilmStats {
        seconds: duration(film),
        shots: film.shots.len(),
        cast: film.cast.len(),
        cues: film.shots.iter().map(|shot| shot.cues.len()).sum(),
        moving_cues: film
            .shots
            .iter()
            .flat_map(|shot| &shot.cues)
            .filter(|cue| moves(cue))
            .count(),
        most_performers: film.shots.iter().map(performers).max().unwrap_or(0),
        caption_words: film
            .shots
            .iter()
            .map(|shot| shot.caption.split_whitespace().count())
            .sum(),
        scenery: film.shots.iter().map(|shot| shot.scenery.len()).sum(),
        effects: film
            .shots
            .iter()
            .filter(|shot| !shot.effect.is_empty())
            .count(),
    }
}

/// How large a film would be as a video file. These are budgets worked out from
/// bitrates, not measurements: `low` is what flat-colour animation usually needs at
/// constant quality, `high` the upload bitrate video sites recommend for the format.
/// `raw` is every frame uncompressed at 3 bytes a pixel.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct RenderEstimate {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: u64,
    pub raw_bytes: u64,
    pub low_bytes: u64,
    pub high_bytes: u64,
}

/// (name, width, height, frames a second, low and high megabits a second).
const RENDER_FORMATS: [(&str, u32, u32, u32, f64, f64); 4] = [
    ("720p30", 1280, 720, 30, 1.0, 5.0),
    ("1080p30", 1920, 1080, 30, 2.0, 8.0),
    ("1080p60", 1920, 1080, 60, 3.0, 12.0),
    ("2160p30", 3840, 2160, 30, 8.0, 40.0),
];

pub fn render_estimates(seconds: f64) -> Vec<RenderEstimate> {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    RENDER_FORMATS
        .iter()
        .map(|&(name, width, height, fps, low, high)| {
            let frames = (seconds * f64::from(fps)).round() as u64;
            let bytes = |megabits: f64| (megabits * 1_000_000.0 / 8.0 * seconds).round() as u64;
            RenderEstimate {
                name,
                width,
                height,
                fps,
                frames,
                raw_bytes: frames * u64::from(width) * u64::from(height) * 3,
                low_bytes: bytes(low),
                high_bytes: bytes(high),
            }
        })
        .collect()
}

/// Puts sentences back together that were cut across shots. A run of shots whose
/// captions are pieces of one sentence all get the whole sentence, so the line stays
/// on screen while the pictures change. No word is added or dropped; a run whose
/// sentence is too long to read in one of its shots is left as it was. Returns how many
/// captions changed.
pub fn mend_captions(film: &mut Film) -> usize {
    let starts: Vec<usize> = film.chapters.iter().map(|chapter| chapter.shot).collect();
    // A caption carries on from the one before when it starts in lower case, or when the
    // one before ends on a colon or a comma.
    let carries_on = |before: &str, after: &str| {
        let (before, after) = (before.trim(), after.trim());
        !before.is_empty()
            && !after.is_empty()
            && (after.chars().next().is_some_and(char::is_lowercase)
                || before.ends_with(':')
                || before.ends_with(','))
    };
    let mut changed = 0;
    let mut first = 0;
    while first < film.shots.len() {
        let mut last = first;
        while last + 1 < film.shots.len()
            && !starts.contains(&(last + 1))
            && carries_on(&film.shots[last].caption, &film.shots[last + 1].caption)
        {
            last += 1;
        }
        if last > first {
            // A piece sometimes starts by saying again how the piece before it ended
            // ("...ditutup di level 9.134" then "di level 9.134"): those words are
            // taken once.
            let mut joined: Vec<&str> = Vec::new();
            for shot in &film.shots[first..=last] {
                let piece: Vec<&str> = shot.caption.split_whitespace().collect();
                let overlap = (1..=piece.len().min(joined.len()))
                    .rev()
                    .find(|&n| joined[joined.len() - n..] == piece[..n])
                    .unwrap_or(0);
                joined.extend(&piece[overlap..]);
            }
            let whole = joined.join(" ");
            let words = joined.len();
            let fits = film.shots[first..=last]
                .iter()
                .all(|shot| words <= caption_word_limit(shot.seconds))
                && whole.chars().count() <= MAX_CAPTION_CHARS;
            if fits {
                for shot in &mut film.shots[first..=last] {
                    if shot.caption != whole {
                        shot.caption = whole.clone();
                        changed += 1;
                    }
                }
            }
        }
        first = last + 1;
    }
    changed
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
- Show it happening. If the caption says water rises, something on screen rises. Every shot needs something that moves: it travels, grows, appears or has a motion. A shot where nothing moves is rejected.
- Give each shot a beat: something enters or changes in the first half, and the picture has settled before the cut.
- The film is silent. The caption is all the viewer reads, so keep it to about 3 words per second of the shot, plain words, no exclamation marks, in the language of the idea.
- A guide character may point, react and look on, but the thing being explained does the acting. Mark a presenter with \"role\": \"guide\"; every shot must also show a cast member that is not a guide, the thing its caption is about.
- A caption is a whole line that reads by itself, three words or more: never cut one sentence across two shots.
- No shot repeats the staging of the shot before it: move the camera, change the framing or bring something in.
- Real, named people are never cast members: no president, minister, athlete or artist as a character. A narrator and objects that stand for the subject tell it; a caption may name a person when the facts do.";

pub(crate) const STAGING: &str = "\
Staging:
- The stage is seen from the front. x runs left (-) to right (+), y is height above the ground, z comes towards the viewer. Keep the action within x -6..6, y 0..7, z -3..3.
- Sizes are real. Every cast member has a \"size\" in stage units: a character's height, an object's longest side. One unit is about 0.85 m, so an adult is 2. The player rescales every asset to its size, whatever size its recipe was drawn at. Rough guide: raindrop or spark 0.08, coin or leaf 0.2, cat or bag 0.7, child 1.3, adult 2, door 2.4, car 4, tree 5, cloud 5, house 6, hill 12. Something a character wears or holds is sized against that character: a hat 0.5, a rope or belt around the body 0.6, a bag 0.7. When the film is about something tiny or huge, scale the whole cast together but keep the order of sizes true: a part is never larger than the thing it belongs to.
- \"scale\" in a cue is only for change: 0 is invisible and 1 is the cast member's size. From 0 to 1 it appears, from 1 to 0 it vanishes. Never use scale to make one thing bigger than another; that is what size is for.
- A cue puts one cast member in the shot. \"from\" is where it starts and \"to\" where it ends up. \"start\" and \"end\" (fractions of the shot, 0 to 1) say when the move happens: a character can walk in during 0 to 0.5 and then hold its pose, and a second thing can appear from 0.5. A character that travels walks by itself and takes its \"pose\" when it arrives.
- \"motion\" keeps a cast member alive while it stays in place. Anything, objects included, can float, spin, sway, pulse, shake, hop or flicker: a sun pulses, a cloud floats, a flame flickers, a ghost floats or hops. Characters have more, listed below.
- \"ease\": in_out for travel, out for arriving, back for popping in with a little overshoot, bounce for landing.
- \"copies\" repeats a cast member (drops, birds, a crowd) and \"spread\" [x, y, z] scatters the copies. Copies set off one after another, so rising drops look like a stream.
- \"turn\" is in degrees: 0 faces the viewer, 90 faces right, -90 faces left.
- The backdrop is the place: day, field, dusk and night are open land at that hour; sea is open water; sky is high in the air with no ground; indoor is a room in a house; arena is a sports hall with a court and full stands; stage is a concert stage at night with moving lights.
- Dress the set. \"scenery\" lists what the player builds around the action by itself, up to 6 kinds. Use it for the place and keep the cast for what the story is about. Leave out scenery the story says is not there yet.
- \"effect\" fills the air for the whole shot (mist, rain, fireflies...) or is \"\".
- \"transition\" is \"fade\" when the shot starts a new place or time and \"cut\" otherwise.
- Camera \"frame\": wide shows about 13 by 7.5 units, medium 9 by 5, close 5 by 3. Frame so the subject fills at least a third of the picture's height: a lone character needs medium or close. \"at\" is the point the camera looks at (a character's chest is y 1.2) and \"to\" where that point drifts to by the end; give most shots a small drift. \"angle\" (-40..40) moves the camera to the side.
- Shots are cuts: a cast member that should stay must be given a cue again in the next shot, at the place it had reached.";

/// The ids a script may use for places, set dressing, weather, poses and the rest.
pub(crate) fn vocabulary(out: &mut String) {
    let catalog = wardrobe::catalog();
    let _ = writeln!(out, "\nbackdrop: {}", BACKDROPS.join(", "));
    let _ = writeln!(out, "camera.frame: {}", FRAMES.join(", "));
    let _ = writeln!(out, "scenery: {}", SCENERY.join(", "));
    let _ = writeln!(out, "effect: {}", EFFECTS.join(", "));
    let _ = writeln!(out, "transition: {}", TRANSITIONS.join(", "));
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
        "motion (anything, or \"\"): {}",
        OBJECT_MOTIONS.join(", ")
    );
    let _ = writeln!(out, "motion (characters only): {}", ids(&catalog.motions));
    let _ = writeln!(
        out,
        "Limits: at most {SHORT_CAST} cast members, {MAX_CUES} cues per shot, {MAX_COPIES} copies per cue, shots of {MIN_SHOT_SECONDS} to {MAX_SHOT_SECONDS:.0} seconds."
    );
}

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
    { "id": "<short-lowercase-id>", "size": 2, "use": "<slug of a library asset>", "role": "guide" },
    { "id": "<short-lowercase-id>", "size": 0.1, "recipe": { <a recipe for something the library lacks> } }
  ],
  "shots": [
    {
      "seconds": 4,
      "caption": "<the words on screen>",
      "picture": "<what we see, one sentence>",
      "backdrop": "<backdrop id>",
      "scenery": ["<scenery id>"],
      "effect": "",
      "transition": "cut",
      "camera": { "frame": "medium", "at": [0, 1.2, 0], "to": [0.5, 1.4, 0], "angle": 0 },
      "cues": [
        { "cast": "<cast id>", "from": { "at": [-5, 0, 0], "scale": 1 }, "to": { "at": [-1, 0, 0], "scale": 1 },
          "start": 0, "end": 0.6, "pose": "<pose id>", "expression": "<expression id>", "motion": "", "turn": 0,
          "copies": 1, "spread": [0, 0, 0], "ease": "in_out" }
      ]
    }
  ]
}
"##);
    vocabulary(&mut out);

    out.push_str("\nCast from the library (prefer these; give the slug in \"use\"). A note says what an asset already has: do not build that again as a separate cast member.\n");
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

    out.push_str("\nBefore you answer, check: the seconds add up; every caption fits its shot; every cue names a cast id; every \"use\" is a slug from the list; every cast member has a size and the sizes are in their true order; every shot has something that moves and a dressed set; the last shot answers the first.\n");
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
            ..Shot::default()
        };
        let mut rising = cue("tetes", [0.0, 0.2, 0.0], Some([0.0, 5.0, 0.0]));
        rising.copies = 12;
        rising.spread = [3.0, 0.5, 1.0];
        let mut guide = cue("guru", [-4.0, 0.0, 0.0], None);
        guide.pose = "point".into();
        guide.expression = "happy".into();
        guide.motion = "nod".into();
        FilmScript {
            title: "Terjadinya awan".into(),
            logline: "Air laut menguap, naik, mendingin, lalu menjadi awan.".into(),
            brief: "terjadinya awan".into(),
            cast: vec![
                ScriptCast {
                    id: "guru".into(),
                    uses: "guru".into(),
                    recipe: None,
                    size: 2.0,
                    ..ScriptCast::default()
                },
                ScriptCast {
                    id: "tetes".into(),
                    uses: String::new(),
                    recipe: Some(drop_recipe()),
                    size: 0.1,
                    ..ScriptCast::default()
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
            ..ScriptCast::default()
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
        assert_eq!(
            codes,
            [
                "film_cast_source_invalid",
                "film_cast_size_missing",
                "film_shots_invalid"
            ]
        );
    }

    #[test]
    fn a_script_must_size_its_cast_and_keep_every_shot_moving() {
        let mut script = script();
        script.cast[1].size = 0.0;
        script.shots[0].cues[0].motion = String::new();
        script.shots[0].scenery = vec!["graves".into(), "volcano".into()];
        script.shots[0].effect = "confetti".into();
        script.shots[1].transition = "wipe".into();
        script.shots[1].cues[1].start = 0.7;
        script.shots[1].cues[1].end = 0.4;
        script.shots[1].cues[1].motion = "float".into();
        let found: Vec<(&str, String)> = check(&script, &library(), None)
            .into_iter()
            .map(|i| (i.code, i.field))
            .collect();
        assert_eq!(
            found,
            [
                ("film_cast_size_missing", "cast.1.size".to_string()),
                ("film_scenery_unknown", "shots.0.scenery.1".to_string()),
                ("film_effect_unknown", "shots.0.effect".to_string()),
                ("film_transition_unknown", "shots.1.transition".to_string()),
                (
                    "film_cue_timing_invalid",
                    "shots.1.cues.1.start".to_string()
                ),
                ("film_shot_still", "shots.0.cues".to_string()),
            ]
        );
        let mut huge = self::script();
        huge.cast[0].size = 400.0;
        assert_eq!(
            check(&huge, &library(), None)[0].code,
            "film_cast_size_invalid"
        );
    }

    #[test]
    fn a_film_is_counted_and_its_render_size_budgeted() {
        let script = script();
        let cast = BTreeMap::new();
        let asset = build(&script, &cast, "id".into(), "2026-01-01T00:00:00Z");
        let counted = stats(asset.film.as_ref().unwrap());
        assert_eq!(
            (counted.seconds, counted.shots, counted.cast, counted.cues),
            (8.0, 2, 2, 3)
        );
        assert_eq!((counted.moving_cues, counted.most_performers), (3, 13));
        let budget = render_estimates(30.0);
        let full_hd = budget.iter().find(|entry| entry.name == "1080p30").unwrap();
        assert_eq!(full_hd.frames, 900);
        assert_eq!(full_hd.raw_bytes, 900 * 1920 * 1080 * 3);
        assert_eq!(
            (full_hd.low_bytes, full_hd.high_bytes),
            (7_500_000, 30_000_000)
        );
    }

    #[test]
    fn a_film_is_reviewed_the_way_a_viewer_sees_it() {
        let cast = BTreeMap::new();
        let mut asset = build(&script(), &cast, "id".into(), "2026-01-01T00:00:00Z");
        let film = asset.film.as_mut().unwrap();
        let guides = vec!["guru".to_string()];
        // Shot 0 shows only the guide; shot 1 shows the drops rising.
        let seen = review(film, &guides);
        assert_eq!((seen.shots, seen.flagged), (2, 1));
        assert_eq!(
            seen.findings,
            [Finding {
                shot: 0,
                code: "no_subject"
            }]
        );
        // Without presenters named, nobody is "only a guide".
        assert_eq!(review(film, &[]).flagged, 0);

        // The second shot loses its drops and so repeats the first; a third repeats it
        // again, only breathes, and cuts a sentence.
        let mut third = film.shots[1].clone();
        third.caption = "naik ke langit".into();
        third.cues.truncate(1);
        third.cues[0].motion = "breathe".into();
        film.shots[1].cues.truncate(1);
        film.shots.push(third);
        let seen = review(film, &guides);
        let codes: Vec<(usize, &str)> = seen.findings.iter().map(|f| (f.shot, f.code)).collect();
        assert_eq!(
            codes,
            [
                (0, "no_subject"),
                (1, "no_subject"),
                (1, "repeat"),
                (2, "no_subject"),
                (2, "still"),
                (2, "repeat"),
                (2, "fragment"),
            ]
        );
        assert_eq!(seen.flagged, 3);
        assert_eq!(seen.counts["no_subject"], 3);
    }

    #[test]
    fn cut_sentences_are_put_back_together_without_changing_a_word() {
        let cast = BTreeMap::new();
        let mut asset = build(&script(), &cast, "id".into(), "2026-01-01T00:00:00Z");
        let film = asset.film.as_mut().unwrap();
        let shot = film.shots[1].clone();
        let captions = [
            "28 Januari 2026:",
            "IHSG sempat anjlok hingga 8 persen",
            "ke level 8.261,79",
            "Perdagangan dihentikan sementara.",
        ];
        film.shots = captions
            .iter()
            .map(|caption| Shot {
                caption: caption.to_string(),
                seconds: 5.0,
                ..shot.clone()
            })
            .collect();
        assert_eq!(mend_captions(film), 3);
        let whole = "28 Januari 2026: IHSG sempat anjlok hingga 8 persen ke level 8.261,79";
        assert_eq!(film.shots[0].caption, whole);
        assert_eq!(film.shots[2].caption, whole);
        assert_eq!(film.shots[3].caption, "Perdagangan dihentikan sementara.");
        // Done once, there is nothing left to mend.
        assert_eq!(mend_captions(film), 0);

        // A piece that says again how the one before it ended is not said twice.
        film.shots[0].caption = "IHSG ditutup di level 9.134,70".into();
        film.shots[1].caption = "di level 9.134,70".into();
        film.shots[2].caption = "Lalu pasar tenang.".into();
        assert_eq!(mend_captions(film), 1);
        assert_eq!(film.shots[1].caption, "IHSG ditutup di level 9.134,70");
        assert_eq!(film.shots[0].caption, "IHSG ditutup di level 9.134,70");

        // A sentence too long for its shortest shot is left in its pieces, and a chapter
        // never runs into the next.
        film.shots[0].caption = "Awal tahun ini,".into();
        film.shots[1].caption = "harga naik".into();
        film.shots[1].seconds = 1.5;
        film.shots[0].seconds = 1.5;
        film.shots[2].caption = "Lalu turun:".into();
        film.shots[3].caption = "dan bab baru dimulai di sini".into();
        film.chapters = vec![
            FilmChapter {
                title: "Satu".into(),
                shot: 0,
            },
            FilmChapter {
                title: "Dua".into(),
                shot: 3,
            },
        ];
        film.shots[0].caption = "Awal tahun ini, kata mereka semua,".into();
        assert_eq!(mend_captions(film), 0);
        assert_eq!(film.shots[3].caption, "dan bab baru dimulai di sini");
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
            "scenery: hills",
            "Sizes are real",
            "The film is silent",
        ] {
            assert!(text.contains(needle), "prompt lacks {needle}");
        }
        assert!(prompt("x", 30.0, &[]).contains("the library is empty"));
        let json = serde_json::to_string(&script()).unwrap();
        assert_eq!(parse(&format!("```json\n{json}\n```")), Some(script()));
    }
}
