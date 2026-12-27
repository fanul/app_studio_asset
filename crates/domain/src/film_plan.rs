//! Long films, written in parts. One answer from a language model cannot hold twenty
//! minutes of shots, so a long film is planned first (chapters and the facts each one
//! tells), then given one cast for the whole film, then written chapter by chapter
//! against that cast. This module holds the three prompts, the checks for what comes
//! back, and the step that joins the chapters into one script.
//!
//! A long film is usually about real things, so the plan may be given notes: facts the
//! writer has to stay inside. The model arranges and stages them; it does not add to
//! them.

use crate::film::{self, CastOption, FilmScript, STAGING, ScriptCast};
use crate::manifest::{FilmChapter, Shot};
use crate::recipes::{self, issue};
use crate::validation::Issue;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

pub const MIN_LONG_SECONDS: f64 = 120.0;
pub const MAX_LONG_SECONDS: f64 = 1800.0;
pub const MIN_CHAPTER_SECONDS: f64 = 20.0;
pub const MAX_CHAPTER_SECONDS: f64 = 120.0;
/// What a chapter runs when the plan is free to choose.
pub const CHAPTER_SECONDS: f64 = 75.0;
pub const MAX_CHAPTERS: usize = 40;
pub const MIN_POINTS: usize = 2;
pub const MAX_POINTS: usize = 10;
pub const MAX_POINT_CHARS: usize = 260;
pub const MAX_NOTES_CHARS: usize = 16_000;
/// A long film shares one cast, so it is kept small enough to list in every chapter.
pub const MAX_PLAN_CAST: usize = 14;
/// Objects one chapter may bring for itself, when the film's cast has nothing that
/// stands for what the chapter is about.
pub const MAX_CHAPTER_CAST: usize = 3;

/// One part of a long film as it is planned: what it is about and the facts it tells.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PlanChapter {
    pub title: String,
    pub seconds: f64,
    pub summary: String,
    pub points: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub title: String,
    pub logline: String,
    pub chapters: Vec<PlanChapter>,
}

/// The cast of a long film, as its own answer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CastSheet {
    pub cast: Vec<ScriptCast>,
}

/// One chapter as its own answer: its shots, and the few objects only it needs.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ChapterDraft {
    pub cast: Vec<ScriptCast>,
    pub shots: Vec<Shot>,
}

/// One line of the cast a chapter is staged with.
#[derive(Clone, Debug, PartialEq)]
pub struct CastLine {
    pub id: String,
    pub size: f64,
    pub guide: bool,
    /// What it is: a library slug or the name its recipe gave it.
    pub what: String,
    pub note: String,
}

/// The cast of a film being written, as the lines its chapters are told.
pub fn cast_lines(cast: &[ScriptCast]) -> Vec<CastLine> {
    cast.iter()
        .map(|member| CastLine {
            id: member.id.clone(),
            size: member.size,
            guide: member.role == "guide",
            what: match &member.recipe {
                Some(recipe) => recipe.name.clone(),
                None => member.uses.clone(),
            },
            note: member.note.clone(),
        })
        .collect()
}

/// What the writer of one chapter is told about it. `fixed` holds shots whose captions
/// and seconds are already written and checked: the writer then only stages them.
#[derive(Clone, Debug)]
pub struct ChapterBrief<'a> {
    pub film: &'a str,
    pub logline: &'a str,
    pub number: usize,
    pub count: usize,
    pub title: &'a str,
    pub about: &'a str,
    pub seconds: f64,
    pub points: &'a [String],
    pub before: Option<&'a str>,
    pub fixed: Option<&'a [Shot]>,
}

impl Plan {
    /// The brief for chapter `index` of this plan.
    pub fn brief(&self, index: usize) -> ChapterBrief<'_> {
        let chapter = &self.chapters[index];
        ChapterBrief {
            film: &self.title,
            logline: &self.logline,
            number: index + 1,
            count: self.chapters.len(),
            title: &chapter.title,
            about: &chapter.summary,
            seconds: chapter.seconds,
            points: &chapter.points,
            before: index
                .checked_sub(1)
                .map(|before| self.chapters[before].title.as_str()),
            fixed: None,
        }
    }
}

pub fn parse_plan(answer: &str) -> Option<Plan> {
    recipes::object_in(answer)
}

pub fn parse_cast(answer: &str) -> Option<CastSheet> {
    recipes::object_in(answer)
}

pub fn parse_chapter(answer: &str) -> Option<ChapterDraft> {
    recipes::object_in(answer)
}

fn one_line(text: &str, limit: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(limit).collect()
}

/// How many chapters a film of this length is planned in.
pub fn chapter_count(seconds: f64) -> usize {
    ((seconds / CHAPTER_SECONDS).round() as usize).clamp(2, MAX_CHAPTERS)
}

/// The prompt that asks for the plan of a long film. `notes` are the facts the film may
/// tell; when they are given, the plan may tell nothing else.
pub fn plan_prompt(idea: &str, seconds: f64, notes: &str) -> String {
    let idea = one_line(idea, film::MAX_IDEA_CHARS);
    let notes: String = notes.trim().chars().take(MAX_NOTES_CHARS).collect();
    let chapters = chapter_count(seconds);
    let mut out = String::new();
    out.push_str("You are planning a long silent explainer film for Asset Studio. The film is played with toy-like 3D characters and simple 3D objects, with one line of text on screen per shot. Another writer will stage each chapter from your plan, so the plan carries everything the film says.\n");
    out.push_str(
        "Answer with one JSON object and nothing else: no explanation, no code fence.\n\n",
    );
    let _ = writeln!(out, "Idea: {idea}");
    let _ = writeln!(
        out,
        "Length: {seconds:.0} seconds in about {chapters} chapters of {MIN_CHAPTER_SECONDS:.0} to {MAX_CHAPTER_SECONDS:.0} seconds each. The chapters' seconds must add up to {seconds:.0}.\n"
    );
    out.push_str("How to plan it:\n");
    out.push_str("- Say the whole film in one sentence first; that is the logline.\n");
    out.push_str("- The first chapter is the opening: the question the film answers and a fast look at what is coming, 30 to 50 seconds. The last chapter is the closing: what to remember, 30 to 50 seconds.\n");
    out.push_str("- Every other chapter has one subject. Put them in an order that carries the viewer: by time, or from cause to effect. Give each a short title in the language of the idea.\n");
    let _ = writeln!(
        out,
        "- \"points\" are what the chapter tells, {MIN_POINTS} to {MAX_POINTS} of them, in the order they are told. Each point is one fact in one short sentence, in the language of the idea, with its date and its number when it has them. A chapter gets about one point for every 10 seconds."
    );
    out.push_str(
        "- \"summary\" says in one sentence what the chapter is about and how it should feel.\n",
    );
    out.push_str("- Keep a neutral voice: tell what happened, do not blame or praise. Real, named people are never shown as characters; a point may name a person when the facts do.\n");
    if notes.is_empty() {
        out.push_str("- No notes were given. Stay with what is generally known, and leave out exact numbers, dates and names you are not sure of.\n");
    } else {
        out.push_str("- Use only the notes below. Every point must be a fact from the notes, kept exact: the same numbers, names, places and dates. Do not add events, causes, reasons or opinions the notes do not state, and do not join two facts into a cause and effect the notes do not give. Where the notes say who said something, the point says so too. A fact may be left out; it may not be changed.\n");
    }
    out.push_str("\nPlan format:\n");
    out.push_str(
        r#"{
  "title": "<short title, in the language of the idea>",
  "logline": "<the whole film in one sentence>",
  "chapters": [
    { "title": "<chapter title>", "seconds": 75, "summary": "<one sentence>", "points": ["<one fact>", "<one fact>"] }
  ]
}
"#,
    );
    if !notes.is_empty() {
        let _ = writeln!(out, "\nNotes (the only facts the film may tell):\n{notes}");
    }
    out.push_str("\nBefore you answer, check: the seconds add up; every chapter has its points; every point can be found in the notes; the last chapter answers the first.\n");
    out
}

/// Everything wrong with a plan. `target` is the running time that was asked for; the
/// plan may miss it by a twentieth (at least ten seconds).
pub fn check_plan(plan: &Plan, target: f64) -> Vec<Issue> {
    let mut found = Vec::new();
    let title = plan.title.trim();
    if title.is_empty() || title.chars().count() > recipes::MAX_NAME_CHARS {
        found.push(issue("name_required", "title", ""));
    }
    if plan.chapters.len() < 2 || plan.chapters.len() > MAX_CHAPTERS {
        found.push(issue(
            "plan_chapters_invalid",
            "chapters",
            &plan.chapters.len().to_string(),
        ));
    }
    let mut total = 0.0;
    for (index, chapter) in plan.chapters.iter().take(MAX_CHAPTERS).enumerate() {
        let field = |name: &str| format!("chapters.{index}.{name}");
        if chapter.title.trim().is_empty()
            || chapter.title.chars().count() > recipes::MAX_NAME_CHARS
        {
            found.push(issue("name_required", &field("title"), ""));
        }
        let timed = chapter.seconds.is_finite()
            && (MIN_CHAPTER_SECONDS..=MAX_CHAPTER_SECONDS).contains(&chapter.seconds);
        if !timed {
            found.push(issue(
                "plan_chapter_seconds_invalid",
                &field("seconds"),
                &chapter.seconds.to_string(),
            ));
        } else {
            total += chapter.seconds;
        }
        let points_ok = (MIN_POINTS..=MAX_POINTS).contains(&chapter.points.len())
            && chapter
                .points
                .iter()
                .all(|point| !point.trim().is_empty() && point.chars().count() <= MAX_POINT_CHARS);
        if !points_ok {
            found.push(issue(
                "plan_points_invalid",
                &field("points"),
                &chapter.points.len().to_string(),
            ));
        }
    }
    if (total - target).abs() > (target * 0.05).max(10.0) {
        found.push(issue(
            "film_length_off",
            "chapters",
            &format!("{total:.1} of {target:.0} seconds"),
        ));
    }
    found
}

fn library_lines(out: &mut String, library: &[CastOption]) {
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
}

/// The prompt that asks for the one cast a planned film is told with.
pub fn cast_prompt(plan: &Plan, library: &[CastOption]) -> String {
    let catalog = crate::wardrobe::catalog();
    let mut out = String::new();
    out.push_str("You are casting a long silent explainer film for Asset Studio. It is played with toy-like 3D characters and simple 3D objects. Every chapter is staged with the same cast, so choose a cast the whole film can be told with.\n");
    out.push_str(
        "Answer with one JSON object and nothing else: no explanation, no code fence.\n\n",
    );
    let _ = writeln!(
        out,
        "Film: {} — {}",
        plan.title.trim(),
        one_line(&plan.logline, 300)
    );
    out.push_str("Chapters:\n");
    for (index, chapter) in plan.chapters.iter().enumerate() {
        let _ = writeln!(
            out,
            "  {}. {} — {}",
            index + 1,
            chapter.title.trim(),
            one_line(&chapter.summary, 200)
        );
    }
    let _ = writeln!(
        out,
        "\nHow to cast it:\n- 8 to {MAX_PLAN_CAST} cast members.\n- One or two guide characters who present the film: they point, react and walk on and off. Take them from the library and mark them with \"role\": \"guide\".\n- Everything else is an object that stands for a subject of the film, plain enough to read at a glance: an arrow for a number going up or down, a coin, a building, a ballot box, a ball, a mountain. Prefer the library; write a recipe for what it lacks. Choose objects that several chapters can use; a chapter can still bring a few objects of its own later.\n- Real, named people are never cast members.\n- \"size\" is the real size on stage in units (a character's height, an object's longest side; an adult is 2). Something a character holds is under 1; a building is 5 or more.\n- \"note\" says in a few words what the cast member stands for, for the writers of the chapters."
    );
    out.push_str("\nCast format:\n");
    out.push_str(
        r#"{
  "cast": [
    { "id": "<short-lowercase-id>", "size": 2, "use": "<slug of a library asset>", "role": "guide", "note": "<what it is for>" },
    { "id": "<short-lowercase-id>", "size": 1.2, "recipe": { <a recipe for something the library lacks> }, "note": "<what it is for>" }
  ]
}
"#,
    );
    out.push_str("\nCast from the library (prefer these; give the slug in \"use\"). A note says what an asset already has.\n");
    library_lines(&mut out, library);
    out.push_str("\nObject recipe: { \"type\": \"item\", \"name\": \"...\", \"model\": { \"palette\": [\"#RRGGBB\"], \"pieces\": [ { \"shape\": \"ball\", \"size\": [1, 1, 1], \"at\": [0, 0.5, 0], \"turn\": [0, 0, 0], \"color\": 0, \"round\": 0 } ] } }\n");
    let _ = writeln!(out, "{}", recipes::MODEL_RULES);
    out.push_str("- Build an object around x = 0, z = 0, resting on y = 0. The player rescales it to its size.\n");
    out.push_str("\nCharacter recipe (only when the library has no fitting guide): { \"type\": \"character\", \"name\": \"...\", \"look\": { \"skin\": \"#RRGGBB\", \"hair\": { \"part\": \"<hair id>\" }, \"face\": { \"eyes\": \"<id>\", \"nose\": \"<id>\", \"mouth\": \"<id>\", \"marks\": [] }, \"build\": 0, \"expression\": \"<id>\", \"pose\": \"<id>\", \"wear\": { \"<slot id>\": { \"part\": \"<part id>\" } } } }\n");
    let _ = writeln!(out, "{}", recipes::CHARACTER_RULES);
    out.push_str("Character ids:\n");
    recipes::character_ids(&mut out, catalog);
    out.push_str("\nBefore you answer, check: every cast member has an id, a size and either \"use\" or \"recipe\"; every \"use\" is a slug from the list; no id is used twice.\n");
    out
}

/// Everything wrong with a cast sheet.
pub fn check_cast(sheet: &CastSheet, library: &[CastOption]) -> Vec<Issue> {
    let mut found = Vec::new();
    if sheet.cast.is_empty() || sheet.cast.len() > MAX_PLAN_CAST {
        found.push(issue(
            "film_cast_too_large",
            "cast",
            &sheet.cast.len().to_string(),
        ));
    }
    let cast = film::cast_issues(&sheet.cast, library, &mut found);
    let mut seen: Vec<&str> = Vec::new();
    for (index, member) in cast.iter().enumerate() {
        if !crate::assets::is_safe_slug(&member.id) || seen.contains(&member.id.as_str()) {
            found.push(issue(
                "film_cast_id_invalid",
                &format!("cast.{index}.id"),
                &member.id,
            ));
        }
        seen.push(&member.id);
    }
    found
}

const CHAPTER_METHOD: &str = "\
How to write it:
- The chapter tells its points, in their order, and nothing else. Do not add names, numbers, dates, causes or opinions that are not in the points.
- A caption is a whole line that reads by itself, three words or more, starting with a capital letter: never cut one sentence across two shots. A long point becomes two whole lines, not one line in two pieces.
- A new picture every 4 to 7 seconds. No shot repeats the staging of the shot before it: change the framing, the place or who is on screen.
- Show it happening. If the caption says a number fell, something on screen falls. Every shot needs something that moves: it travels, grows, appears or has a motion other than breathing. A shot where nothing moves is rejected.
- Give each shot a beat: something enters or changes in the first half, and the picture has settled before the cut.
- The film is silent. The caption is all the viewer reads, so keep it to about 3 words per second of the shot, plain words, no exclamation marks, in the language of the points. Write numbers the way the points write them.";

const STAGING_METHOD: &str = "\
How to stage it:
- The captions and their seconds are already written and checked. Answer with exactly as many shots as there are captions, in the same order. Give every shot its \"picture\", \"backdrop\", \"scenery\", \"effect\", \"transition\", \"camera\" and \"cues\"; leave \"caption\" and \"seconds\" out.
- The picture shows what its caption says. Read each caption and ask what a viewer should see: a plane for a plane crash, rain and rising water for a flood, a flame for a fire, a stage for a concert, a plate for a meal programme.
- A line held over several shots is told in pictures: picture 1 shows the first thing the line names, picture 2 the next, in the line's own order. A list of five things held over five shots gets one thing per shot.
- No shot repeats the staging of the shot before it: change the framing, the place or who is on screen.
- Show it happening. Every shot needs something that moves: it travels, grows, appears or has a motion other than breathing.
- Give each shot a beat: something enters or changes in the first half, and the picture has settled before the cut.";

const SUBJECT_RULE: &str = "\
- A guide presents; it is never the picture by itself. Every shot must show at least one cast member that is not a guide: the thing its caption is about.";

/// The prompt that asks for one chapter of a planned and cast film: its shots, or with
/// `brief.fixed` only the staging of shots already written.
pub fn chapter_prompt(brief: &ChapterBrief, cast: &[CastLine]) -> String {
    let shots = match brief.fixed {
        Some(fixed) => fixed.len(),
        None => ((brief.seconds / 5.5).round() as usize).clamp(3, 24),
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "You are the screenwriter and director of chapter {} of {} of a long silent explainer film for Asset Studio: \"{}\" — {}",
        brief.number,
        brief.count,
        brief.film.trim(),
        one_line(brief.logline, 300)
    );
    out.push_str("The film is played with toy-like 3D characters and simple 3D objects, with one line of text on screen per shot.\n");
    out.push_str(
        "Answer with one JSON object and nothing else: no explanation, no code fence.\n\n",
    );
    let _ = writeln!(out, "Chapter: {}", brief.title.trim());
    if !brief.about.trim().is_empty() {
        let _ = writeln!(out, "About: {}", one_line(brief.about, 300));
    }
    match brief.fixed {
        Some(fixed) => {
            let _ = writeln!(
                out,
                "The chapter's {shots} captions, in order, each with the seconds it is on screen:"
            );
            for (index, shot) in fixed.iter().enumerate() {
                // A line may be held over several shots while the pictures change.
                let first = (0..=index)
                    .rev()
                    .take_while(|&at| fixed[at].caption == shot.caption)
                    .last()
                    .unwrap_or(index);
                let held = fixed[first..]
                    .iter()
                    .take_while(|other| other.caption == shot.caption)
                    .count();
                let part = if held > 1 {
                    format!(
                        "  [one line held over {held} shots: this is picture {} of {held}]",
                        index - first + 1
                    )
                } else {
                    String::new()
                };
                let _ = writeln!(
                    out,
                    "{}. ({} s) {}{part}",
                    index + 1,
                    shot.seconds,
                    one_line(&shot.caption, 200)
                );
            }
            let _ = writeln!(out, "\n{STAGING_METHOD}\n{SUBJECT_RULE}\n");
        }
        None => {
            let _ = writeln!(
                out,
                "Length: {:.0} seconds in about {shots} shots. The shots' seconds must add up to {:.0}.",
                brief.seconds, brief.seconds
            );
            out.push_str("Points this chapter tells (the only things it may say):\n");
            for point in brief.points {
                let _ = writeln!(out, "- {}", one_line(point, MAX_POINT_CHARS));
            }
            match brief.before {
                None => out.push_str("This is the opening: the first shot is a hook, a question or a surprising picture, three seconds at most.\n"),
                Some(before) => {
                    let _ = writeln!(
                        out,
                        "The chapter before this one was \"{}\". The viewer has just seen this chapter's title on screen, so start with its first point.",
                        before.trim()
                    );
                }
            }
            if brief.number == brief.count {
                out.push_str("This is the closing: the last shot states the one thing to remember and holds for a moment.\n");
            }
            let _ = writeln!(out, "\n{CHAPTER_METHOD}\n{SUBJECT_RULE}\n");
        }
    }
    let _ = writeln!(out, "{STAGING}\n");

    out.push_str("Chapter format (leave a field out to get its default: start 0, end 1, turn 0, copies 1, spread [0, 0, 0], motion \"\", ease in_out):\n");
    out.push_str(
        r#"{
  "cast": [
    { "id": "<short-lowercase-id>", "size": 1.5, "note": "<what it stands for>", "recipe": { <an object recipe> } }
  ],
  "shots": [
    {
      "seconds": 5,
      "caption": "<the words on screen>",
      "picture": "<what we see, one sentence>",
      "backdrop": "<backdrop id>",
      "scenery": ["<scenery id>"],
      "effect": "",
      "transition": "cut",
      "camera": { "frame": "medium", "at": [0, 1.2, 0], "to": [0.5, 1.4, 0] },
      "cues": [
        { "cast": "<cast id>", "from": { "at": [-5, 0, 0], "scale": 1 }, "to": { "at": [-1, 0, 0], "scale": 1 },
          "start": 0, "end": 0.6, "pose": "<pose id>", "expression": "<expression id>", "motion": "" }
      ]
    }
  ]
}
"#,
    );
    film::vocabulary(&mut out);
    out.push_str("\nCast of this film. Each is already at its size.\n");
    for member in cast {
        let _ = writeln!(
            out,
            "  {} — size {} — {} ({}) — {}",
            member.id,
            member.size,
            if member.guide { "guide" } else { "subject" },
            one_line(&member.what, 60),
            one_line(&member.note, 120)
        );
    }
    let _ = writeln!(
        out,
        "\nThis chapter may bring up to {MAX_CHAPTER_CAST} objects of its own under \"cast\", when nothing in the list stands for what a caption is about. Give each an id that is not in the list, a size and a note; the shots of this chapter may then use it. Leave \"cast\" empty when the list is enough."
    );
    out.push_str("Object recipe: { \"type\": \"item\", \"name\": \"...\", \"model\": { \"palette\": [\"#RRGGBB\"], \"pieces\": [ { \"shape\": \"ball\", \"size\": [1, 1, 1], \"at\": [0, 0.5, 0], \"turn\": [0, 0, 0], \"color\": 0, \"round\": 0 } ] } }\n");
    let _ = writeln!(out, "{}", recipes::MODEL_RULES);
    out.push_str("- Build an object around x = 0, z = 0, resting on y = 0. The player rescales it to its size.\n");
    out.push_str("\nBefore you answer, check: every cue names a cast id from the list or from your own \"cast\"; every shot shows something that is not a guide; every shot has something that moves and a dressed set; no shot repeats the one before it.\n");
    out
}

/// Puts the captions and seconds a chapter was given back on its shots: a stager does
/// not get to change what the film says. Returns an issue when the count is off.
pub fn hold_to(draft: &mut ChapterDraft, fixed: &[Shot]) -> Option<Issue> {
    if draft.shots.len() != fixed.len() {
        return Some(issue(
            "film_shots_invalid",
            "shots",
            &format!("{} of {}", draft.shots.len(), fixed.len()),
        ));
    }
    for (shot, written) in draft.shots.iter_mut().zip(fixed) {
        shot.caption = written.caption.clone();
        shot.seconds = written.seconds;
    }
    None
}

/// Everything wrong with one chapter, checked against the film's cast. `cast` is the
/// film's own cast; what the chapter brings is checked with it.
pub fn check_chapter(
    brief: &ChapterBrief,
    cast: &[ScriptCast],
    draft: &ChapterDraft,
    library: &[CastOption],
) -> Vec<Issue> {
    let mut found = Vec::new();
    if draft.cast.len() > MAX_CHAPTER_CAST {
        found.push(issue(
            "film_cast_too_large",
            "cast",
            &draft.cast.len().to_string(),
        ));
    }
    // The chapter's own objects are subjects, whatever role they were written with.
    let own = draft.cast.iter().cloned().map(|mut member| {
        member.role = String::new();
        member
    });
    let script = FilmScript {
        title: brief.film.to_string(),
        cast: cast.iter().cloned().chain(own).collect(),
        shots: draft.shots.clone(),
        ..FilmScript::default()
    };
    let shared = cast.len();
    let own_cast = |field: &str| {
        // `cast.7.size`: is 7 one of the chapter's own?
        field
            .strip_prefix("cast.")
            .and_then(|rest| rest.split('.').next())
            .and_then(|index| index.parse::<usize>().ok())
            .is_none_or(|index| index >= shared)
    };
    found.extend(
        film::check(&script, library, Some(brief.seconds))
            .into_iter()
            // The film's cast was checked when it was written, and captions that were
            // handed over are not the stager's to answer for.
            .filter(|problem| own_cast(&problem.field))
            .filter(|problem| brief.fixed.is_none() || problem.code != "film_caption_fragment"),
    );
    found
}

/// The id a chapter's own object gets in the whole film: chapters choose their ids
/// without knowing of each other, so two may both have brought a `flame`.
pub fn chapter_cast_id(chapter: usize, id: &str) -> String {
    format!("c{}-{id}", chapter + 1)
}

/// A chapter with its own objects renamed for the whole film, in its cues too.
pub fn chapter_for_film(chapter: usize, mut draft: ChapterDraft) -> ChapterDraft {
    for index in 0..draft.cast.len() {
        let old = draft.cast[index].id.clone();
        let new = chapter_cast_id(chapter, &old);
        for cue in draft.shots.iter_mut().flat_map(|shot| &mut shot.cues) {
            if cue.cast == old {
                cue.cast = new.clone();
            }
        }
        draft.cast[index].id = new;
        draft.cast[index].role = String::new();
    }
    draft
}

/// Joins the chapters into one script. Every chapter opens on a fade, so a new part of
/// the film reads as one, and what a chapter brought joins the film's cast.
pub fn assemble(
    plan: &Plan,
    mut cast: Vec<ScriptCast>,
    drafts: Vec<ChapterDraft>,
    author: &str,
    brief: &str,
) -> FilmScript {
    let mut shots = Vec::new();
    let mut chapters = Vec::new();
    for (index, (chapter, draft)) in plan.chapters.iter().zip(drafts).enumerate() {
        if draft.shots.is_empty() {
            continue;
        }
        let draft = chapter_for_film(index, draft);
        chapters.push(FilmChapter {
            title: chapter.title.trim().to_string(),
            shot: shots.len(),
        });
        let first = shots.len();
        shots.extend(draft.shots);
        shots[first].transition = "fade".to_string();
        cast.extend(draft.cast);
    }
    FilmScript {
        title: plan.title.trim().to_string(),
        logline: plan.logline.trim().to_string(),
        author: author.to_string(),
        brief: brief.to_string(),
        cast,
        shots,
        chapters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Cue, Model, Piece, Placement};
    use crate::recipes::Recipe;

    fn library() -> Vec<CastOption> {
        vec![CastOption {
            slug: "guru".into(),
            name: "Guru".into(),
            kind: "character".into(),
            note: String::new(),
        }]
    }

    fn plan() -> Plan {
        let chapter = |title: &str, seconds: f64| PlanChapter {
            title: title.into(),
            seconds,
            summary: "Tentang hal itu.".into(),
            points: vec![
                "IHSG turun 8 persen pada 28 Januari 2026.".into(),
                "Perdagangan dihentikan 30 menit.".into(),
            ],
        };
        Plan {
            title: "Rekap 2026".into(),
            logline: "Setahun dalam beberapa menit.".into(),
            chapters: vec![
                chapter("Pembuka", 40.0),
                chapter("Pasar saham", 80.0),
                chapter("Penutup", 40.0),
            ],
        }
    }

    fn cast() -> Vec<ScriptCast> {
        vec![
            ScriptCast {
                id: "guru".into(),
                uses: "guru".into(),
                size: 2.0,
                note: "pemandu".into(),
                role: "guide".into(),
                ..ScriptCast::default()
            },
            ScriptCast {
                id: "panah".into(),
                size: 1.5,
                note: "angka naik atau turun".into(),
                recipe: Some(Recipe {
                    asset_type: "item".into(),
                    name: "Panah".into(),
                    model: Some(Model {
                        palette: vec!["#C0392B".into()],
                        pieces: vec![Piece {
                            shape: "box".into(),
                            size: [0.3, 1.0, 0.1],
                            at: [0.0, 0.5, 0.0],
                            ..Piece::default()
                        }],
                    }),
                    ..Recipe::default()
                }),
                ..ScriptCast::default()
            },
        ]
    }

    fn draft(seconds: &[f64]) -> ChapterDraft {
        ChapterDraft {
            cast: Vec::new(),
            shots: seconds
                .iter()
                .enumerate()
                .map(|(index, &seconds)| Shot {
                    seconds,
                    caption: "IHSG turun 8 persen".into(),
                    backdrop: "day".into(),
                    camera: crate::manifest::FilmCamera {
                        frame: ["medium", "wide", "close"][index % 3].into(),
                        ..Default::default()
                    },
                    cues: vec![Cue {
                        cast: "panah".into(),
                        from: Placement {
                            at: [0.0, 4.0, 0.0],
                            scale: 1.0,
                        },
                        to: Some(Placement {
                            at: [0.0, 1.0, 0.0],
                            scale: 1.0,
                        }),
                        ..Cue::default()
                    }],
                    ..Shot::default()
                })
                .collect(),
        }
    }

    #[test]
    fn a_plan_must_add_up_and_give_every_chapter_its_points() {
        assert_eq!(check_plan(&plan(), 160.0), []);
        assert_eq!(chapter_count(1200.0), 16);

        let mut wrong = plan();
        wrong.title = " ".into();
        wrong.chapters[1].seconds = 300.0;
        wrong.chapters[2].points = vec!["satu".into()];
        let found: Vec<(&str, String)> = check_plan(&wrong, 160.0)
            .into_iter()
            .map(|i| (i.code, i.field))
            .collect();
        assert_eq!(
            found,
            [
                ("name_required", "title".to_string()),
                (
                    "plan_chapter_seconds_invalid",
                    "chapters.1.seconds".to_string()
                ),
                ("plan_points_invalid", "chapters.2.points".to_string()),
                ("film_length_off", "chapters".to_string()),
            ]
        );
        let lone = Plan {
            title: "T".into(),
            chapters: vec![plan().chapters[0].clone()],
            ..Plan::default()
        };
        assert_eq!(check_plan(&lone, 40.0)[0].code, "plan_chapters_invalid");
    }

    #[test]
    fn the_plan_prompt_binds_the_writer_to_the_notes() {
        let with = plan_prompt(
            " rekap   2026 ",
            1200.0,
            "- IHSG turun 8 persen (sumber: A)",
        );
        for needle in [
            "Idea: rekap 2026",
            "1200 seconds in about 16 chapters",
            "Use only the notes below",
            "- IHSG turun 8 persen (sumber: A)",
        ] {
            assert!(with.contains(needle), "prompt lacks {needle}");
        }
        let without = plan_prompt("rekap", 300.0, " ");
        assert!(without.contains("No notes were given") && !without.contains("Notes (the only"));
        let json = serde_json::to_string(&plan()).unwrap();
        assert_eq!(parse_plan(&format!("Here: {json}")), Some(plan()));
    }

    #[test]
    fn a_cast_sheet_is_checked_once_for_the_whole_film() {
        let sheet = CastSheet { cast: cast() };
        assert_eq!(check_cast(&sheet, &library()), []);
        let text = cast_prompt(&plan(), &library());
        assert!(text.contains("2. Pasar saham") && text.contains("guru (character, Guru)"));

        let mut wrong = sheet.clone();
        wrong.cast[0].uses = "profesor".into();
        wrong.cast[1].id = "guru".into();
        wrong.cast[1].size = 0.0;
        let codes: Vec<&str> = check_cast(&wrong, &library())
            .iter()
            .map(|i| i.code)
            .collect();
        assert_eq!(
            codes,
            [
                "film_cast_missing",
                "film_cast_size_missing",
                "film_cast_id_invalid"
            ]
        );
        assert_eq!(
            check_cast(&CastSheet::default(), &library())[0].code,
            "film_cast_too_large"
        );
    }

    fn flame() -> ScriptCast {
        ScriptCast {
            id: "api".into(),
            size: 1.0,
            note: "kebakaran".into(),
            recipe: Some(Recipe {
                asset_type: "item".into(),
                name: "Api".into(),
                model: Some(Model {
                    palette: vec!["#E67E22".into()],
                    pieces: vec![Piece {
                        shape: "cone".into(),
                        size: [0.5, 1.0, 0.5],
                        at: [0.0, 0.5, 0.0],
                        ..Piece::default()
                    }],
                }),
                ..Recipe::default()
            }),
            ..ScriptCast::default()
        }
    }

    #[test]
    fn chapters_are_checked_against_the_cast_and_joined_in_order() {
        let (plan, cast) = (plan(), cast());
        let lines = cast_lines(&cast);
        let text = chapter_prompt(&plan.brief(1), &lines);
        for needle in [
            "chapter 2 of 3",
            "Chapter: Pasar saham",
            "Length: 80 seconds in about 15 shots",
            "- IHSG turun 8 persen pada 28 Januari 2026.",
            "panah — size 1.5 — subject (Panah) — angka naik atau turun",
            "guru — size 2 — guide (guru) — pemandu",
            "The chapter before this one was \"Pembuka\"",
            "never cut one sentence across two shots",
            "may bring up to 3 objects of its own",
        ] {
            assert!(text.contains(needle), "prompt lacks {needle}");
        }
        assert!(chapter_prompt(&plan.brief(0), &lines).contains("This is the opening"));
        assert!(chapter_prompt(&plan.brief(2), &lines).contains("This is the closing"));

        let good = draft(&[10.0, 10.0, 10.0, 10.0]);
        assert_eq!(check_chapter(&plan.brief(0), &cast, &good, &library()), []);
        let mut bad = draft(&[10.0, 10.0]);
        bad.shots[1].cues[0].cast = "koin".into();
        let found: Vec<(&str, String)> = check_chapter(&plan.brief(0), &cast, &bad, &library())
            .into_iter()
            .map(|i| (i.code, i.field))
            .collect();
        assert_eq!(
            found,
            [
                ("film_cast_unknown", "shots.1.cues.0.cast".to_string()),
                ("film_length_off", "shots".to_string()),
            ]
        );

        // What a viewer would trip over sends a chapter back: a shot with only the guide,
        // a shot that repeats the one before, a caption that is a piece of a sentence.
        let mut dull = draft(&[10.0, 10.0, 10.0, 10.0]);
        dull.shots[1].cues[0].cast = "guru".into();
        dull.shots[3].camera.frame = dull.shots[2].camera.frame.clone();
        dull.shots[2].caption = "ke level 8.261,79".into();
        let codes: Vec<&str> = check_chapter(&plan.brief(0), &cast, &dull, &library())
            .iter()
            .map(|i| i.code)
            .collect();
        assert_eq!(
            codes,
            [
                "film_shot_no_subject",
                "film_caption_fragment",
                "film_shot_repeats"
            ]
        );

        let drafts = vec![
            draft(&[10.0, 10.0, 10.0, 10.0]),
            draft(&[10.0; 8]),
            draft(&[10.0; 4]),
        ];
        let script = assemble(&plan, cast, drafts, "model-x", "rekap 2026");
        assert_eq!(script.shots.len(), 16);
        assert_eq!(
            script
                .chapters
                .iter()
                .map(|c| (c.title.as_str(), c.shot))
                .collect::<Vec<_>>(),
            [("Pembuka", 0), ("Pasar saham", 4), ("Penutup", 12)]
        );
        assert_eq!(script.shots[4].transition, "fade");
        assert_eq!(script.shots[5].transition, "");
        assert_eq!(film::check(&script, &library(), Some(160.0)), []);

        // A chapter list that goes backwards is caught by the film's own rules.
        let mut tangled = script.clone();
        tangled.chapters[2].shot = 2;
        assert!(
            film::check(&tangled, &library(), None)
                .iter()
                .any(|i| i.code == "film_chapters_invalid")
        );
    }

    #[test]
    fn a_chapter_can_bring_its_own_objects_and_they_join_the_film() {
        let (plan, cast) = (plan(), cast());
        let mut fiery = draft(&[10.0, 10.0, 10.0, 10.0]);
        fiery.cast = vec![flame()];
        fiery.shots[2].cues[0].cast = "api".into();
        assert_eq!(check_chapter(&plan.brief(0), &cast, &fiery, &library()), []);

        // Its own objects are checked like any cast: this one has no size and takes an id
        // the film already uses. The film's own cast is not checked again.
        let mut wrong = fiery.clone();
        wrong.cast[0].size = 0.0;
        wrong.cast.push(ScriptCast {
            id: "panah".into(),
            ..flame()
        });
        let found: Vec<(&str, String)> = check_chapter(&plan.brief(0), &cast, &wrong, &library())
            .into_iter()
            .map(|i| (i.code, i.field))
            .collect();
        assert_eq!(
            found,
            [
                ("film_cast_size_missing", "cast.2.size".to_string()),
                ("film_cast_id_invalid", "cast.3.id".to_string()),
            ]
        );
        let mut crowd = fiery.clone();
        crowd.cast = vec![flame(); 4];
        assert_eq!(
            check_chapter(&plan.brief(0), &cast, &crowd, &library())[0].code,
            "film_cast_too_large"
        );

        // Two chapters may both have brought an `api`: in the film each has its own id.
        let mut second = draft(&[10.0; 8]);
        second.cast = vec![flame()];
        second.shots[0].cues[0].cast = "api".into();
        let drafts = vec![fiery, second, draft(&[10.0; 4])];
        let script = assemble(&plan, cast, drafts, "model-x", "rekap");
        let ids: Vec<&str> = script
            .cast
            .iter()
            .map(|member| member.id.as_str())
            .collect();
        assert_eq!(ids, ["guru", "panah", "c1-api", "c2-api"]);
        assert_eq!(script.shots[2].cues[0].cast, "c1-api");
        assert_eq!(script.shots[4].cues[0].cast, "c2-api");
        assert_eq!(film::check(&script, &library(), Some(160.0)), []);
    }

    #[test]
    fn staging_a_written_chapter_keeps_its_words() {
        let (plan, cast) = (plan(), cast());
        let written = draft(&[10.0, 10.0, 10.0, 10.0]).shots;
        let mut brief = plan.brief(0);
        brief.fixed = Some(&written);
        let text = chapter_prompt(&brief, &cast_lines(&cast));
        for needle in [
            "The chapter's 4 captions, in order",
            "1. (10 s) IHSG turun 8 persen  [one line held over 4 shots: this is picture 1 of 4]",
            "4. (10 s) IHSG turun 8 persen  [one line held over 4 shots: this is picture 4 of 4]",
            "leave \"caption\" and \"seconds\" out",
            "Every shot must show at least one cast member that is not a guide",
        ] {
            assert!(text.contains(needle), "prompt lacks {needle}");
        }
        assert!(!text.contains("Points this chapter tells"));

        // The stager changed the words and the timing: both are put back.
        let mut staged = draft(&[3.0, 3.0, 3.0, 3.0]);
        for shot in &mut staged.shots {
            shot.caption = "Pasar saham runtuh total".into();
        }
        assert_eq!(hold_to(&mut staged, &written), None);
        assert!(staged.shots.iter().all(|shot| shot.seconds == 10.0));
        assert_eq!(staged.shots[0].caption, "IHSG turun 8 persen");
        assert_eq!(check_chapter(&brief, &cast, &staged, &library()), []);

        // A different number of shots cannot be matched to the captions.
        let mut short = draft(&[10.0, 10.0]);
        assert_eq!(
            hold_to(&mut short, &written).map(|i| (i.code, i.detail)),
            Some(("film_shots_invalid", "2 of 4".to_string()))
        );

        // Captions handed over as pieces of a sentence are not the stager's fault.
        let mut pieces = written.clone();
        pieces[1].caption = "ke level 8.261,79".into();
        brief.fixed = Some(&pieces);
        let mut staged = draft(&[10.0, 10.0, 10.0, 10.0]);
        assert_eq!(hold_to(&mut staged, &pieces), None);
        assert_eq!(check_chapter(&brief, &cast, &staged, &library()), []);
    }
}
