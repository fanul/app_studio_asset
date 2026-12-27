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
exports, imports). The first start seeds three starter templates.

| Variable | Default | Purpose |
|---|---|---|
| `ASSET_STUDIO_ADDR` | `127.0.0.1:4317` | Listen address |
| `ASSET_STUDIO_DATA_DIR` | `data` | Database, media, exports, imports |
| `ASSET_STUDIO_UI_DIR` | unset | Serve the UI from this folder instead of the embedded copy (UI development) |
| `ASSET_STUDIO_LOG` | unset | `json` for one JSON log object per line |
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
| `crates/domain` | The manifest model and every rule: assets and tags, characters, items, relations, generation (locks, scope, prompt composition), validation, versioning, export templates, and the stage with its fixed-tick simulator. No I/O. |
| `crates/application` | Use cases (`Studio`), the two ports (`Store`, `Files`), the audit trail, and the deterministic mock AI provider. One `Store::commit` per use case. |
| `crates/infrastructure` | SQLite store (SQLx, tracked migrations) and filesystem storage (content-addressed media, atomic package writes). |
| `crates/server` | Axum HTTP API (`/api/v1`), request context and typed errors, and the embedded UI in `crates/server/ui` (plain HTML, CSS and ES modules; English and Indonesian). |

`crates/domain/src/manifest.rs` and `crates/domain/src/stage.rs` are shipped verbatim
inside exported crates as `src/asset.rs` and `src/stage.rs`. They must stay
self-contained: `serde`, `serde_json` and `std` only.

## Import

Copy an exported asset crate into `data/imports/`, then choose it under
Library > Import a crate. The package is verified as a whole (checksums, schema
version, media content) before anything is stored, and the source folder is only read.

## Fonts

The UI bundles Bricolage Grotesque and Inter under the SIL Open Font License 1.1.
The license texts are in `crates/server/ui/fonts/`.
