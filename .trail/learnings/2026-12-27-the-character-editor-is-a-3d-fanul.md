---
title: "The character editor is a 3D figure built from one shared part catalogue, following the reference video"
author: Fanul
date: 2026-12-27
branch: character-studio-ui
cost: { minutes: 55, tokens: 834968 }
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

## Tried and ruled out
- Reading the held prop's orientation from world quaternions. The paper cut-out is the same figure flattened in z, and a world matrix with that scale is not a pure rotation, so the umbrella vanished on the paper figure. The grip is now computed from the joint rotations alone.
- Detecting a pose change by comparing the previous look object with the new one. Edits mutate the look in place, so both were the same object and the pose never eased. The stage remembers the shown pose id by value.
- Server-side Randomize for the header's Shuffle button. It rewrites description, palette and mock reference renders too; Shuffle only changes the look, locally and undoably, through the wardrobe endpoint.

## Watch out
- A new part needs both a catalogue entry and a builder branch for its `shape`. A part with no builder is accepted by validation and draws nothing.
- `manifest.rs` ships verbatim in exported crates, so `Look` and `Worn` live there and use only serde and std; the catalogue itself is not exported.
- Thumbnails are drawn a few per animation frame. In a background or embedded browser pane frames are throttled and a grid fills slowly; that is not a rendering fault.

In the code: `crates/domain/catalog/v1.json`, `crates/domain/src/wardrobe.rs`, `crates/domain/src/manifest.rs` (`Look`, `Worn`), `crates/server/ui/js/figure.js` (`buildFigure`, `applyPose`), `crates/server/ui/js/studio.js` (`Stage3D.setLook`, `captureViews`), `crates/server/ui/js/viewport.js` (`captureReference`), `crates/server/ui/js/i18n.js` (`STORAGE_KEY`), `crates/server/ui/vendor/three/`.
