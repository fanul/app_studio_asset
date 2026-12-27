---
title: "The character editor is a 3D figure built from one shared part catalogue, following the reference video"
author: Fanul
date: 2026-12-27
branch: character-studio-ui
cost: { minutes: 103, tokens: 1255068 }
id: l-dcbcd5af
scope: repo
status: active
src: agent
touches:
  - crates/application/src/lib.rs
  - crates/application/src/mock_provider.rs
  - crates/application/src/wardrobe.rs
  - crates/domain/catalog/v1.json
  - crates/domain/src/assets.rs
  - crates/domain/src/characters.rs
  - crates/domain/src/generation.rs
  - crates/domain/src/lib.rs
  - crates/domain/src/manifest.rs
  - crates/domain/src/validation.rs
---

## Decided
- The character editor is a 3D stage with tile panels (clothes, motion, face), not the form-driven reference board the build prompt describes. The prompt was written from a screen recording of a toy-like character creator; on 2026-12-27 the user compared the first build with that recording, called it "beda total", and approved rebuilding the editor with three.js. That approval overrides the prompt's line "use a reference board, do not build a custom renderer" for the figure. The board stays as one of the Display shapes.
- The part catalogue is one JSON file in the domain crate. Rust validates looks against it and turns words or a seed into a look; the UI fetches the same file. The reason is the quality gate: a look that names an unknown part must block publish, so the list of ids cannot live only in the browser.
- How a part is drawn is JavaScript only, keyed by the part's `shape` and `params`. No model files: every part is primitive geometry on a small rig.
- For a character, the six reference views and the thumbnail are rendered from the figure when the asset is created and on every Save, unless the `images` component is locked. This is what lets the board, the Stage and exported crates show the same character the editor shows.
- The figure is original art. The prompt forbids copying the reference app's brand, assets or exact layout, so only the interaction pattern is followed. The catalogue has no firearms: "tentara" gives an unarmed outfit.
- The interface language is remembered only when someone picks one. The first build wrote "en" to storage on every visit, which would have kept every earlier visitor on English after Indonesian became the default.
- The studio does not call a language model. It hands out a prompt that lists every catalogue id, and takes a recipe back through one endpoint. The user asked (2026-12-27) how a model could add a character that has no reference, such as a sumo wrestler in army clothes. A copy-and-paste loop was chosen over a built-in provider because it needs no API key, no HTTP client dependency and no network, works with whichever model the user already has, and keeps the model's answer as plain validated input.
- A rejected recipe creates nothing and returns the fields to fix, so the correction loop runs on the model's side, not by the studio guessing what was meant.
- Anything that is not a character gets its form from a model: a palette and a list of primitive pieces. One mechanism covers the prop catalogue, hand-edited shapes and model-written objects, and it is why new objects need no code while new clothes still do.
- Face shapes and marks are identity, kept apart from the expression, so changing mood never changes who the character is. Body build is a number, not a list of presets, so a model or a slider can pick anything between thin and heavy.
- Stage sprites are rendered from the figure or model at draw time instead of read from the saved reference image. A stored picture cannot face the direction of travel or change pose with the clip.
- This round came from the user's correction that the first rebuild copied the recording too closely and dropped the prompt's own enhancements. Check a build against both the recording and the written list.
- A connected mode was added next to the copy-and-paste loop after the user supplied a base URL and key (2026-12-27). The studio now runs the same recipe loop itself against any OpenAI-compatible chat-completions service, with up to three tries: each rejected answer goes back with the fields to fix. Three because more rarely helps and every try is billed to the user.
- The model is a port (`TextModel`), not a third type parameter on `Studio`. The use case takes it as an argument, so nothing that never talks to a model had to change.
- What the model says about itself is not trusted: the asset type is the one asked for and the author is the model that answered.
- The API key is written to `llm.json` in the data folder with owner-only permissions. It is never returned by the API, never logged, never in a URL, and the data folder is git-ignored. Environment variables win over the file so a deployment can keep the key off disk.
- The base URL must be https, or http only for localhost, so a key cannot cross a network in clear text.
- Model choice is a searchable dropdown fed by the service's model list. The gateway the user chose offers dozens of models and some are out of quota at any time; the service's own error text is shown so the user can pick another.

## Tried and ruled out
- Reading the held prop's orientation from world quaternions. The paper cut-out is the same figure flattened in z, and a world matrix with that scale is not a pure rotation, so the umbrella vanished on the paper figure. The grip is now computed from the joint rotations alone.
- Detecting a pose change by comparing the previous look object with the new one. Edits mutate the look in place, so both were the same object and the pose never eased. The stage remembers the shown pose id by value.
- Server-side Randomize for the header's Shuffle button. It rewrites description, palette and mock reference renders too; Shuffle only changes the look, locally and undoably, through the wardrobe endpoint.
- Module-level constants for body measures. A build-dependent body needs every clothing shell to follow, and threading a body object through sixty builder calls was a large rewrite, so the measures are module variables set by `shapeBody` at the start of each synchronous build. Anything read later, at pose time, must be stored on the rig instead (`rig.limits`), because another figure may have been built in between.
- Creating the character before asking for words. Words nobody knows then left an empty "Karakter baru" behind every time; the compose call now runs first.
- A long data URL per sprite. The Stage sets the address on every redraw, so sprites are short blob addresses, released when the cache evicts them.
- `reqwest` with the feature name `rustls-tls`: version 0.13 renamed it to `rustls`.
- Asserting that the first prompt lacks the word "rejected": the rules in the prompt themselves say unknown ids are rejected. The marker of a correction round is "Your previous answer".
- Putting the label on the combobox wrapper: the accessible name then came from the placeholder. The label must point at the input.

## Watch out
- A new part needs both a catalogue entry and a builder branch for its `shape`. A part with no builder is accepted by validation and draws nothing.
- `manifest.rs` ships verbatim in exported crates, so `Look` and `Worn` live there and use only serde and std; the catalogue itself is not exported.
- Thumbnails are drawn a few per animation frame. In a background or embedded browser pane frames are throttled and a grid fills slowly; that is not a rendering fault.

In the code: `crates/domain/catalog/v1.json`, `crates/domain/src/wardrobe.rs`, `crates/domain/src/manifest.rs` (`Look`, `Worn`), `crates/server/ui/js/figure.js` (`buildFigure`, `applyPose`), `crates/server/ui/js/studio.js` (`Stage3D.setLook`, `captureViews`), `crates/server/ui/js/viewport.js` (`captureReference`), `crates/server/ui/js/i18n.js` (`STORAGE_KEY`), `crates/server/ui/vendor/three/`.
- `Look` grew `face` and `build`, `Asset` grew `model`; all three sit in `manifest.rs`, which ships in exported crates and may use only serde and std.
- The word list is ordered on purpose: the sumo role comes before the other roles, so "pesumo dengan baju tentara" keeps the body and gets the later role's clothes.
- An item created from a recipe gets its pivot, one grip and its dimensions from the model's extent. Without that it would fail the quality gate on rules its writer cannot see.

In the code: `crates/domain/src/recipes.rs` (`prompt`, `check`, `build`), `crates/domain/src/shapes.rs`, `crates/domain/src/wardrobe.rs` (`compose`, body words), `crates/domain/catalog/v1.json` (`eyes`, `noses`, `mouths`, `marks`, `props`), `crates/server/ui/js/figure.js` (`shapeBody`, `drawFace`, `buildModel`, `attachModel`), `crates/server/ui/js/studio.js` (`spriteUrl`), `crates/server/ui/js/stage.js` (`spriteHref`), `docs/llm-recipes.md`.
- Never commit `data/llm.json` or paste its key into code, tests, logs or a pull request. Tests use a scripted model and a made-up key.
- A hat brim can hide the whole face from the default camera; the bucket hat's brim had to stop above the eyes after a model combined it with a bandana.

In the code: `crates/application/src/ports.rs` (`TextModel`), `crates/application/src/recipes.rs` (`create_with_model`), `crates/domain/src/recipes.rs` (`parse`, `correction`), `crates/infrastructure/src/llm.rs` (`LlmGateway`, `ChatModel`), `crates/server/src/http.rs` (`llm_recipe`), `crates/server/ui/js/panels.js` (`combobox`, `connection`), `crates/server/ui/js/wardrobe.js` (`llm.create`).
