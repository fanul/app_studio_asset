---
title: "Exported crates reuse the domain model files as they are, so those two files must stay self-contained"
author: Fanul
date: 2026-12-27
branch: main
cost: { minutes: 92, tokens: 908433 }
id: l-2518dc0a
scope: repo
status: active
src: agent
touches:
  - Cargo.lock
  - crates/application/Cargo.toml
  - crates/application/src/assets.rs
  - crates/application/src/error.rs
  - crates/application/src/export.rs
  - crates/application/src/generation.rs
  - crates/application/src/lib.rs
  - crates/application/src/mock_provider.rs
  - crates/application/src/ports.rs
  - crates/application/src/relations.rs
---

## Decided
- An exported asset or stage crate gets its typed API by shipping two domain files unchanged, so the export can never drift from the model the studio uses and a replay outside the studio runs the same simulator the editor previews with.
- Because of that, those two files may use only `serde`, `serde_json` and `std`, and nothing from the rest of the domain crate. Rules that need other modules live next to them instead (tags and normalization in `assets.rs`, asset-to-stage glue in `staging.rs`).
- The stage simulator rounds every value to 1/1000 after each tick and uses only polynomial easing, so the replay digest is the same in the studio and in an exported crate.

## Tried and ruled out
- Keeping stage-capability glue inside `export.rs`: the application layer needs it too for live simulation, so it moved to `staging.rs`.
- Rendering the asset canvas again on every store event: a redraw replaces the SVG node that holds the pointer capture and silently ends the drag. Renders are held back while a drag is in progress.

## Watch out
- The manifest serializes the asset type as `type`, not `asset_type` (serde rename). UI code that read `asset.asset_type` showed `type.undefined` on every card.
- `cargo remove` prunes entries from `[workspace.dependencies]` that no member uses yet, which broke the next crate that inherited them.
- The unit tests inside `stage.rs` travel with it and run in every exported stage crate.

In the code:
- `crates/domain/src/manifest.rs` is written out as `src/asset.rs`, `crates/domain/src/stage.rs` as `src/stage.rs`, by `include_str!` in `crates/domain/src/export.rs`.
- `crates/domain/src/templates/v1/` holds the versioned templates; `TEMPLATE_VERSION` in `export.rs`.
- Drag guard: `pointer.dragging` in `crates/server/ui/js/dom.js`, checked in `crates/server/ui/js/canvas.js`.
