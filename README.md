# Asset Studio

A local-first, modular visual asset manager for characters, items, outfits,
accessories, poses, animations, effects and environments. It keeps assets
consistent across images, poses and scenes through structured manifests, namespaced
tags, reference views, seeds, palettes, component locks and version history, and it
exports every asset and stage as a standalone Rust crate.

## Run

```bash
cargo run -p server
```

Then open <http://127.0.0.1:4317>. Data lives in `./data` (SQLite database, media,
exports, imports). The first start seeds three starter templates and the starter
characters of the part catalogue.

## The figure editor

A character is built on a 3D stage from catalogue parts: pick clothes, a pose, a
motion, a face (expression, eye, nose and mouth shape, marks) and a body weight from
tiles, type a few words ("kurir kehujanan, panik") to dress it
in one step, or shuffle. The Display menu switches between the 3D figure, a flat
paper cut-out, both side by side, and the 2D reference board, and sets stage colour,
material, outline and picture quality. Saving renders the six reference views from
the figure, so the board, the Stage and exported crates all show the same character.

The part catalogue is one file, `crates/domain/catalog/v1.json`: slots, parts with
default colours, poses, expressions, motions, the word list and the starters. The
domain validates looks against it and the UI reads it from `GET /api/v1/wardrobe`.
How each part is drawn lives in `crates/server/ui/js/figure.js`, keyed by the part's
`shape` and `params`; a part needs an entry in both.

| Variable | Default | Purpose |
|---|---|---|
| `ASSET_STUDIO_ADDR` | `127.0.0.1:4317` | Listen address |
| `ASSET_STUDIO_DATA_DIR` | `data` | Database, media, exports, imports |
| `ASSET_STUDIO_UI_DIR` | unset | Serve the UI from this folder instead of the embedded copy (UI development) |
| `ASSET_STUDIO_LOG` | unset | `json` for one JSON log object per line |
| `ASSET_STUDIO_LLM_BASE_URL`, `ASSET_STUDIO_LLM_API_KEY`, `ASSET_STUDIO_LLM_MODEL` | unset | Language model connection; each wins over `data/llm.json` |
| `RUST_LOG` | `info` | Log filter |

`GET /health` reports liveness, `GET /ready` reports that storage answers.

## Check

```bash
cargo test --workspace
```

The suite covers manifest validation, deterministic prompt composition, locked-field
preservation, deterministic code generation, the export/import round trip and
deterministic stage replay. `crates/infrastructure/tests/export_codebase.rs` exports
a character, an item and a stage, then runs `cargo check`, `cargo test` and
`cargo run` inside the exported crates.

## Layout

A modular monolith in four crates. Dependencies point one way:
`server -> infrastructure -> application -> domain`.

| Crate | Holds |
|---|---|
| `crates/domain` | The manifest model and every rule: assets and tags, characters, items, relations, the wardrobe (part catalogue, make-from-words, seeded looks), generation (locks, scope, prompt composition), validation, versioning, export templates, and the stage with its fixed-tick simulator. No I/O. |
| `crates/application` | Use cases (`Studio`), the two ports (`Store`, `Files`), the audit trail, and the deterministic mock AI provider. One `Store::commit` per use case. |
| `crates/infrastructure` | SQLite store (SQLx, tracked migrations), filesystem storage (content-addressed media, atomic package writes) and the language model gateway (settings file, OpenAI-compatible client). |
| `crates/server` | Axum HTTP API (`/api/v1`), request context and typed errors, and the embedded UI in `crates/server/ui` (plain HTML, CSS and ES modules, with three.js for the figure; Indonesian and English). |

`crates/domain/src/manifest.rs` and `crates/domain/src/stage.rs` are shipped verbatim
inside exported crates as `src/asset.rs` and `src/stage.rs`. They must stay
self-contained: `serde`, `serde_json` and `std` only.

## Assets that are not characters

A bag, a boat or a flower is an asset with a `model`: a short palette and a list of
primitive pieces. The Shape tab edits it piece by piece; the 3D stage, the Stage
mode sprites and the reference views are all drawn from it. An item attached to a
character's hand, back or head is drawn on the figure. The catalogue seeds twelve
such props as templates.

## Language models

When "Make from words" does not know a word, a language model can write the asset
as a recipe from a prompt the studio hands out; the studio validates the answer and
sends back what to fix. Connect an OpenAI-compatible service in the Library (base
URL, API key, model from a searchable list) and this happens by itself, or carry
the prompt to any model by hand. The key stays in `data/llm.json`, outside the
repository. See [docs/llm-recipes.md](docs/llm-recipes.md).

## Films

The **Film** page turns one idea into a short silent explainer film. Write the idea,
pick a length (15 to 60 seconds) and the connected language model writes a script: a
title, a logline, a cast and a list of timed shots, each with one line of on-screen text.
The script is checked against the film rules (shot lengths, text short enough to read
before the cut, positions on the stage, known poses and backdrops); a rejected script goes
back to the model with the reasons, up to three times.

The cast comes from the library by slug. Anything the library lacks is written by the
model as a character or object recipe in the same answer and saved with the film in one
step. The film itself is an asset of type `animation` whose `film` field holds the shots;
nothing is rendered to video. The browser performs it live with the same 3D figures the
editor draws: Space plays and pauses, the arrow keys step between shots.

**Sizes are real.** Every cast member has a `size` in stage units (a character's height,
an object's longest side; an adult is 2) and the player rescales each asset to it, whatever
size its recipe was drawn at. A script that leaves a size out is sent back, and so is a
shot in which nothing moves.

**The stage is built, not painted.** Each backdrop sets a sky that fades to the horizon,
haze, a sun or moon that casts shadows, and textured ground or moving water. A shot can ask
for set dressing the player builds itself (`hills`, `mountains`, `trees`, `palms`, `bushes`,
`rocks`, `grass`, `houses`, `graves`, `fence`, `clouds`, `birds`, `sun`, `moon`, `stars`),
for weather (`rain`, `snow`, `mist`, `fireflies`, `leaves`, `dust`, `bubbles`) and for a
fade from dark. Cues have a start and an end inside the shot, eases that overshoot or
bounce, and motions any object can have (`float`, `spin`, `sway`, `pulse`, `shake`, `hop`,
`flicker`). The camera is never locked off.

**Long films are written in chapters.** One answer from a model cannot hold twenty minutes
of shots, so a film of 2 to 30 minutes is planned first (chapters, and the facts each one
tells), given one cast for the whole film, and then written chapter by chapter against
that cast, three chapters at a time. Each step is checked and corrected like a short
script, and nothing is stored until every chapter has passed. The work runs in the
background: `POST /api/v1/llm/films/long` with `{"idea", "seconds", "notes"}` answers at once
with a job id and `GET /api/v1/jobs/{id}` says how far it has got.

`notes` are the facts the film may tell. With notes the model is held to them: it arranges
and stages the facts and may not add events, numbers, names or causes of its own. A film
about real things should always be given notes, and its captions read against them
afterwards; `docs/rekap-indonesia-2026-fakta.md` is an example of such a sheet with its
sources. Real, named people are never shown as characters.

**A film is reviewed the way a viewer sees it.** `GET /api/v1/films/{id}/review` (and
**Mutu film** on the page) names the shots that show only the presenters and not their
subject, shots in which nothing moves, shots that repeat the staging of the one before,
and captions that are a piece of a sentence. The same four findings are rules for new
scripts, so a writer is sent back for them. The **storyboard** shows every shot as a
small picture with its caption and its findings, chapter by chapter.

Two things put a finished film right without touching what it says:

- `POST /api/v1/films/{id}/mend` joins sentences that were cut across shots. The whole
  line is then held while the pictures change; no word is added or dropped.
- `POST /api/v1/llm/films/{id}/chapters/{n}/restage` has the model stage one chapter
  again. It is given the chapter's captions and may bring up to three objects of its own
  (a flame for the fire chapter, a motorbike for the race); the studio puts the captions
  and their seconds back on whatever it answers, so the pictures change and the words
  cannot. Each cast member carries a note on what it stands for, so a later restage does
  not mistake a ballot box for a loudspeaker.

Backdrops include an `arena` (a court and full stands) and a concert `stage` with moving
lights, and presenters who stand still look at what the shot is about.

Without a connected model, the page offers the screenwriter's prompt to copy and a box to
paste the answer into. Over HTTP: `GET /api/v1/films/prompt?idea=&seconds=`,
`POST /api/v1/films?seconds=` with a script, and `POST /api/v1/llm/films` with
`{"idea": "...", "seconds": 30}`.

## Telemetry

The server writes one JSON object per line to `data/logs/telemetry.jsonl` (it starts a new
file at 16 MB and keeps one old one) and repeats each event on the tracing log. Events
never hold the model key or a prompt's text, only sizes and counts.

| Event | What it records |
|---|---|
| `server.start`, `process.sample` | memory now and at most, processor time, threads, the machine's cores, memory and load, and the data directory's size by part; sampled every minute |
| `http.request` | method, path, status, milliseconds, request and response bytes for every API call |
| `llm.call` | model, HTTP status, time to the first byte and in all, prompt and answer sizes, tokens in, out, thinking and cached as the service counted them (worked out from the text when it does not say), tokens a second, finish reason, rate-limit headers |
| `film.create`, `film.rejected` | the idea, attempts with the issues that sent each one back, total tokens and time, what the film is made of, how many bytes it takes to store, and a budget for rendering it at four formats |
| `film.play` | sent by the page: frames a second, time between frames, the page's own work per frame, draw calls, triangles, picture size, graphics card, page memory |
| `film.render_measure` | sent by the page: the film drawn at 1920 x 1080 and run through the browser's video encoder, with the bytes it came to |

`GET /api/v1/telemetry?limit=&kind=&asset=` returns the newest events with what the server
is using right now; with `asset` naming a film it adds the film's statistics and render
budget. The Film page shows all of it under **Telemetri**, and its "measure" button encodes
every frame without saving anything, so the size of a rendered film is a measurement and
not a guess.

## Import

Copy an exported asset crate into `data/imports/`, then choose it under
Library > Import a crate. The package is verified as a whole (checksums, schema
version, media content) before anything is stored, and the source folder is only read.

## Bundled third-party files

- Bricolage Grotesque and Inter, SIL Open Font License 1.1. Texts in
  `crates/server/ui/fonts/`.
- three.js 0.188.0, MIT, unmodified in `crates/server/ui/vendor/three/` with its
  license and update notes. Nothing is loaded from a CDN at run time.
