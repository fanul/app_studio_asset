//! Export as a standalone Cargo codebase, and the matching import.
//!
//! One generator serves every asset type: a Character and an Item export differ only by
//! what their manifest contains. Output is a pure function of its input (same manifest and
//! media in, byte-identical files out), built from small versioned templates.

use crate::assets::is_safe_slug;
use crate::manifest::{Asset, MediaFile, SCHEMA_VERSION, Source};
use crate::media::{self, sha256_hex};
use crate::stage::{self, Stage};
use crate::staging;
use crate::versioning::{canonical_json, checksum};
use std::collections::BTreeMap;

/// Bump when a template changes shape; old exports stay importable by `SCHEMA_VERSION`.
pub const TEMPLATE_VERSION: u32 = 1;
pub const CHECKSUM_FILE: &str = "checksums.sha256";
const MANIFEST_PATH: &str = "asset/manifest.json";

const MANIFEST_SOURCE: &str = include_str!("manifest.rs");
const STAGE_SOURCE: &str = include_str!("stage.rs");
const CARGO_TOML: &str = include_str!("templates/v1/cargo.toml.tmpl");
const LICENSES: &str = include_str!("templates/v1/licenses.md.tmpl");
const ASSET_LIB: &str = include_str!("templates/v1/asset_lib.rs.tmpl");
const ASSET_TEST: &str = include_str!("templates/v1/asset_test.rs.tmpl");
const ASSET_README: &str = include_str!("templates/v1/asset_readme.md.tmpl");
const STAGE_LIB: &str = include_str!("templates/v1/stage_lib.rs.tmpl");
const STAGE_MAIN: &str = include_str!("templates/v1/stage_main.rs.tmpl");
const STAGE_TEST: &str = include_str!("templates/v1/stage_test.rs.tmpl");
const STAGE_README: &str = include_str!("templates/v1/stage_readme.md.tmpl");

/// Relative path (forward slashes) to file content.
pub type Files = BTreeMap<String, Vec<u8>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaBlob {
    pub file: MediaFile,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// Directory (and crate) name, safe on every target file system.
    pub dir_name: String,
    pub files: Files,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub asset: Asset,
    pub media: Vec<MediaBlob>,
}

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum ExportError {
    #[error("slug `{0}` is not a safe directory name")]
    UnsafeSlug(String),
    #[error("two assets share the slug `{0}`")]
    DuplicateSlug(String),
    #[error("media file `{0}` is missing")]
    MissingMedia(String),
    #[error("stage refers to asset `{0}`, which was not provided")]
    MissingAsset(String),
    #[error("`{0}` does not match its checksum")]
    ChecksumMismatch(String),
    #[error("`{0}` is not a safe relative path")]
    UnsafePath(String),
    #[error("`{0}` is missing from the package")]
    MissingFile(String),
    #[error("`{0}` is not listed in checksums.sha256")]
    UnlistedFile(String),
    #[error("manifest is invalid: {0}")]
    InvalidManifest(String),
    #[error("manifest schema v{0} is newer than this studio supports")]
    UnsupportedSchema(u32),
    #[error("media `{name}` was rejected: {reason}")]
    InvalidMedia { name: String, reason: String },
    #[error("stage is invalid: {0}")]
    InvalidStage(String),
}

fn render(template: &str, values: &[(&str, String)]) -> Vec<u8> {
    let mut text = template.to_string();
    for (key, value) in values {
        text = text.replace(&format!("{{{{{key}}}}}"), value);
    }
    text.into_bytes()
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Relative, forward-slash, no `.`/`..`, portable characters only. Rejects anything that
/// could leave the package directory or break on Windows.
pub fn is_safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 200
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.ends_with('.')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
}

fn checksum_listing(files: &Files) -> Vec<u8> {
    let mut listing = String::new();
    for (path, bytes) in files {
        listing.push_str(&format!("{}  {path}\n", sha256_hex(bytes)));
    }
    listing.into_bytes()
}

/// `(path below the asset directory, file)` for every media file, by role.
fn placements(asset: &Asset) -> Vec<(String, &MediaFile)> {
    let variant_images = asset
        .variants
        .iter()
        .flat_map(|variant| &variant.reference_images);
    let mut placed: Vec<(String, &MediaFile)> = Vec::new();
    placed.extend(
        asset
            .thumbnail
            .iter()
            .map(|file| (format!("thumbnail/{}", file.file_name()), file)),
    );
    placed.extend(
        asset
            .reference_images
            .iter()
            .chain(variant_images)
            .map(|image| {
                (
                    format!("references/{}", image.file.file_name()),
                    &image.file,
                )
            }),
    );
    placed.extend(
        asset
            .files
            .iter()
            .map(|file| (format!("media/{}", file.file_name()), file)),
    );
    placed.sort_by(|a, b| a.0.cmp(&b.0));
    placed.dedup_by(|a, b| a.0 == b.0);
    placed
}

fn add_media(
    files: &mut Files,
    prefix: &str,
    asset: &Asset,
    media: &[MediaBlob],
    flat: bool,
) -> Result<Vec<String>, ExportError> {
    let mut paths = Vec::new();
    for (path, file) in placements(asset) {
        if !is_sha256(&file.sha256) {
            return Err(ExportError::InvalidManifest(format!(
                "media `{}` has no valid SHA-256",
                file.name
            )));
        }
        let blob = media
            .iter()
            .find(|blob| blob.file.sha256 == file.sha256)
            .ok_or_else(|| ExportError::MissingMedia(file.name.clone()))?;
        if sha256_hex(&blob.bytes) != file.sha256 {
            return Err(ExportError::ChecksumMismatch(file.name.clone()));
        }
        let path = if flat {
            format!("media/{}", file.file_name())
        } else {
            path
        };
        if files
            .insert(format!("{prefix}/{path}"), blob.bytes.clone())
            .is_none()
        {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn include_entries(paths: &[String], source_dir: &str) -> String {
    paths
        .iter()
        .map(|path| format!("    ({path:?}, include_bytes!(\"../{source_dir}/{path}\")),\n"))
        .collect()
}

fn license_entry(asset: &Asset) -> String {
    let mut entry = format!(
        "## {}\n\n- Asset ID: `{}`\n- Version: {}\n",
        asset.name, asset.id, asset.version
    );
    let or_unspecified = |text: &str| {
        if text.trim().is_empty() {
            "unspecified".to_string()
        } else {
            text.trim().to_string()
        }
    };
    entry.push_str(&format!(
        "- License: {}\n- Author: {}\n",
        or_unspecified(&asset.license),
        or_unspecified(&asset.author)
    ));
    entry.push_str(&format!("- Source: {}\n", asset.source.as_str()));
    if asset.source == Source::Generated {
        if let Some(seed) = asset.seed {
            entry.push_str(&format!("- Seed: {seed}\n"));
        }
        if let Some(provider) = &asset.model_provider_metadata {
            entry.push_str(&format!(
                "- Model: {} / {}\n",
                provider.provider, provider.model
            ));
        }
        if let Some(record) = asset.prompt_history.last() {
            entry.push_str(&format!("- Prompt: {}\n", record.prompt.replace('\n', " ")));
        }
    }
    entry.push('\n');
    entry
}

fn finish(dir_name: String, mut files: Files) -> Package {
    let listing = checksum_listing(&files);
    files.insert(CHECKSUM_FILE.to_string(), listing);
    Package { dir_name, files }
}

/// Builds the standalone crate for one asset. `media` must hold every file the manifest
/// points at.
pub fn asset_package(asset: &Asset, media: &[MediaBlob]) -> Result<Package, ExportError> {
    if !is_safe_slug(&asset.slug) {
        return Err(ExportError::UnsafeSlug(asset.slug.clone()));
    }
    let mut files = Files::new();
    let media_paths = add_media(&mut files, "asset", asset, media, false)?;
    let crate_name = format!("asset-{}", asset.slug);
    let dependencies = if asset.dependencies.is_empty() {
        "None.\n".to_string()
    } else {
        let line = |d: &crate::manifest::Dependency| {
            format!("- `{}` v{} ({})\n", d.asset_id, d.version, d.kind.as_str())
        };
        let note = "\nThese assets are referenced by ID and version, not bundled. Export them as well if you need them.\n";
        asset.dependencies.iter().map(line).collect::<String>() + note
    };
    let values = [
        ("name", asset.name.clone()),
        ("type", asset.asset_type.as_str().to_string()),
        ("id", asset.id.clone()),
        ("id_literal", format!("{:?}", asset.id)),
        ("slug", asset.slug.clone()),
        ("version", asset.version.to_string()),
        ("schema_version", SCHEMA_VERSION.to_string()),
        ("template_version", TEMPLATE_VERSION.to_string()),
        ("checksum", checksum(asset)),
        ("crate_name", crate_name.clone()),
        ("crate_ident", crate_name.replace('-', "_")),
        ("media_entries", include_entries(&media_paths, "asset")),
        ("dependencies", dependencies),
        ("entries", license_entry(asset)),
    ];
    files.insert(
        MANIFEST_PATH.to_string(),
        canonical_json(asset).into_bytes(),
    );
    files.insert("Cargo.toml".to_string(), render(CARGO_TOML, &values));
    files.insert("README.md".to_string(), render(ASSET_README, &values));
    files.insert("LICENSES.md".to_string(), render(LICENSES, &values));
    files.insert("src/lib.rs".to_string(), render(ASSET_LIB, &values));
    files.insert(
        "src/asset.rs".to_string(),
        MANIFEST_SOURCE.as_bytes().to_vec(),
    );
    files.insert(
        "tests/manifest_test.rs".to_string(),
        render(ASSET_TEST, &values),
    );
    Ok(finish(asset.slug.clone(), files))
}

/// Reads an exported asset crate back. Verifies every checksum, the schema version and
/// every media file before anything is returned; a package is accepted whole or not at all.
pub fn parse_asset_package(files: &Files) -> Result<Imported, ExportError> {
    let listing = files
        .get(CHECKSUM_FILE)
        .ok_or_else(|| ExportError::MissingFile(CHECKSUM_FILE.to_string()))?;
    let listing = String::from_utf8(listing.clone())
        .map_err(|_| ExportError::InvalidManifest("checksums.sha256 is not UTF-8".into()))?;
    let mut listed = Vec::new();
    for line in listing.lines() {
        let (expected, path) = line
            .split_once("  ")
            .ok_or_else(|| ExportError::InvalidManifest("malformed checksum line".into()))?;
        if !is_safe_relative_path(path) {
            return Err(ExportError::UnsafePath(path.to_string()));
        }
        let bytes = files
            .get(path)
            .ok_or_else(|| ExportError::MissingFile(path.to_string()))?;
        if sha256_hex(bytes) != expected {
            return Err(ExportError::ChecksumMismatch(path.to_string()));
        }
        listed.push(path);
    }
    if let Some(extra) = files
        .keys()
        .find(|path| *path != CHECKSUM_FILE && !listed.contains(&path.as_str()))
    {
        return Err(ExportError::UnlistedFile(extra.clone()));
    }

    let manifest = files
        .get(MANIFEST_PATH)
        .ok_or_else(|| ExportError::MissingFile(MANIFEST_PATH.to_string()))?;
    let asset: Asset = serde_json::from_slice(manifest)
        .map_err(|error| ExportError::InvalidManifest(error.to_string()))?;
    if asset.schema_version > SCHEMA_VERSION {
        return Err(ExportError::UnsupportedSchema(asset.schema_version));
    }
    let mut blobs = Vec::new();
    for (path, file) in placements(&asset) {
        let bytes = files
            .get(&format!("asset/{path}"))
            .ok_or_else(|| ExportError::MissingMedia(file.name.clone()))?;
        // Re-inspect the content: the manifest's own claims about type and size are not trusted.
        let inspected = media::inspect(&file.file_name(), bytes).map_err(|error| {
            ExportError::InvalidMedia {
                name: file.name.clone(),
                reason: error.to_string(),
            }
        })?;
        if inspected.sha256 != file.sha256 || inspected.mime != file.mime {
            return Err(ExportError::ChecksumMismatch(format!("asset/{path}")));
        }
        if !blobs
            .iter()
            .any(|blob: &MediaBlob| blob.file.sha256 == file.sha256)
        {
            blobs.push(MediaBlob {
                file: file.clone(),
                bytes: bytes.clone(),
            });
        }
    }
    Ok(Imported {
        asset,
        media: blobs,
    })
}

/// Builds the standalone crate for a stage: its manifest, the assets it uses, and the
/// playback library. The recorded final state is what the exported replay test asserts.
pub fn stage_package(
    stage: &Stage,
    assets: &[(Asset, Vec<MediaBlob>)],
) -> Result<Package, ExportError> {
    let slug = crate::assets::slugify(&stage.name);
    let manifests: Vec<Asset> = assets.iter().map(|(asset, _)| asset.clone()).collect();
    for asset_id in stage
        .actors
        .iter()
        .map(|a| &a.asset_id)
        .chain(stage.obstacles.iter().map(|o| &o.asset_id))
    {
        if !manifests.iter().any(|asset| &asset.id == asset_id) {
            return Err(ExportError::MissingAsset(asset_id.clone()));
        }
    }
    let simulation = stage::simulate(stage, &staging::capabilities(stage, &manifests))
        .map_err(|error| ExportError::InvalidStage(error.to_string()))?;
    let mut recorded = stage.clone();
    recorded.final_state = Some(simulation.final_state());

    let mut files = Files::new();
    let mut media_paths = Vec::new();
    let mut asset_entries = String::new();
    let mut asset_list = String::new();
    let mut licenses = String::new();
    let mut ordered: Vec<&(Asset, Vec<MediaBlob>)> = assets.iter().collect();
    ordered.sort_by(|a, b| a.0.slug.cmp(&b.0.slug));
    for (asset, media) in ordered {
        if !is_safe_slug(&asset.slug) {
            return Err(ExportError::UnsafeSlug(asset.slug.clone()));
        }
        let manifest_path = format!("assets/{}/manifest.json", asset.slug);
        if files
            .insert(manifest_path.clone(), canonical_json(asset).into_bytes())
            .is_some()
        {
            return Err(ExportError::DuplicateSlug(asset.slug.clone()));
        }
        let paths = add_media(
            &mut files,
            &format!("assets/{}", asset.slug),
            asset,
            media,
            true,
        )?;
        media_paths.extend(
            paths
                .into_iter()
                .map(|path| format!("{}/{path}", asset.slug)),
        );
        asset_entries.push_str(&format!("    include_str!(\"../{manifest_path}\"),\n"));
        asset_list.push_str(&format!(
            "- {} (`{}` v{}, {})\n",
            asset.name,
            asset.id,
            asset.version,
            asset.asset_type.as_str()
        ));
        licenses.push_str(&license_entry(asset));
    }

    let crate_name = format!("stage-{slug}");
    let values = [
        ("name", stage.name.clone()),
        ("id", stage.id.clone()),
        ("id_literal", format!("{:?}", stage.id)),
        ("slug", slug.clone()),
        ("version", stage.version.to_string()),
        ("template_version", TEMPLATE_VERSION.to_string()),
        ("tick_rate", stage.tick_rate.to_string()),
        ("seed", stage.seed.to_string()),
        ("total_ticks", simulation.total_ticks.to_string()),
        ("digest", simulation.digest.clone()),
        ("crate_name", crate_name.clone()),
        ("crate_ident", crate_name.replace('-', "_")),
        ("asset_entries", asset_entries),
        ("media_entries", include_entries(&media_paths, "assets")),
        (
            "assets",
            if asset_list.is_empty() {
                "None.\n".to_string()
            } else {
                asset_list
            },
        ),
        ("entries", licenses),
    ];
    files.insert(
        "stage/manifest.json".to_string(),
        canonical_json(&recorded).into_bytes(),
    );
    files.insert("Cargo.toml".to_string(), render(CARGO_TOML, &values));
    files.insert("README.md".to_string(), render(STAGE_README, &values));
    files.insert("LICENSES.md".to_string(), render(LICENSES, &values));
    files.insert("src/lib.rs".to_string(), render(STAGE_LIB, &values));
    files.insert("src/main.rs".to_string(), render(STAGE_MAIN, &values));
    files.insert(
        "src/asset.rs".to_string(),
        MANIFEST_SOURCE.as_bytes().to_vec(),
    );
    files.insert("src/stage.rs".to_string(), STAGE_SOURCE.as_bytes().to_vec());
    files.insert(
        "tests/replay_test.rs".to_string(),
        render(STAGE_TEST, &values),
    );
    Ok(finish(crate_name, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{new_asset, normalize};
    use crate::manifest::{Anchor, AssetType, ReferenceImage, Variant, Vec2, View};
    use serde_json::json;

    const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

    fn item_with_media() -> (Asset, Vec<MediaBlob>) {
        let mut item = new_asset(
            "00000000-0000-4000-8000-0000000000aa".into(),
            AssetType::Item,
            "Wooden Crate",
            "2026-01-01T00:00:00Z",
        );
        let file = media::inspect("crate.svg", SVG).unwrap();
        item.license = "CC-BY-4.0".into();
        item.locks = vec!["palette".into()];
        item.thumbnail = Some(file.clone());
        item.reference_images.push(ReferenceImage {
            view: View::Front,
            file: file.clone(),
        });
        let profile = item.item.as_mut().unwrap();
        profile.pivot = Some(Vec2 { x: 0.5, y: 1.0 });
        profile.grip_anchors.push(Anchor {
            id: "two-hand".into(),
            ..Anchor::default()
        });
        item.variants.push(Variant {
            id: "v1".into(),
            name: "Painted".into(),
            overrides: json!({ "palette": ["#cc0000"] }),
            ..Variant::default()
        });
        normalize(&mut item);
        (
            item,
            vec![MediaBlob {
                file,
                bytes: SVG.to_vec(),
            }],
        )
    }

    #[test]
    fn export_is_deterministic_and_self_describing() {
        let (item, media) = item_with_media();
        let first = asset_package(&item, &media).unwrap();
        let second = asset_package(&item, &media).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.dir_name, "wooden-crate");
        for expected in [
            "Cargo.toml",
            "README.md",
            "LICENSES.md",
            "src/lib.rs",
            "src/asset.rs",
            "asset/manifest.json",
            "tests/manifest_test.rs",
            "checksums.sha256",
        ] {
            assert!(first.files.contains_key(expected), "missing {expected}");
        }
        assert!(first.files.keys().all(|path| is_safe_relative_path(path)));
        let lib = String::from_utf8(first.files["src/lib.rs"].clone()).unwrap();
        assert!(
            lib.contains("include_bytes!(\"../asset/thumbnail/")
                && lib.contains("include_bytes!(\"../asset/references/")
        );
        let rendered = first
            .files
            .values()
            .filter_map(|bytes| std::str::from_utf8(bytes).ok())
            .collect::<String>();
        assert!(!rendered.contains("{{"), "unrendered template placeholder");
    }

    #[test]
    fn round_trip_keeps_identity_relations_variants_and_locks() {
        let (item, media) = item_with_media();
        let package = asset_package(&item, &media).unwrap();
        let imported = parse_asset_package(&package.files).unwrap();
        assert_eq!(imported.asset, item);
        assert_eq!(imported.media, media);
    }

    #[test]
    fn import_rejects_tampering_traversal_and_newer_schemas() {
        let (item, media) = item_with_media();
        let package = asset_package(&item, &media).unwrap();

        let mut tampered = package.files.clone();
        tampered
            .get_mut("asset/manifest.json")
            .unwrap()
            .extend_from_slice(b" ");
        assert_eq!(
            parse_asset_package(&tampered),
            Err(ExportError::ChecksumMismatch("asset/manifest.json".into()))
        );

        let mut extra = package.files.clone();
        extra.insert("src/evil.rs".into(), b"fn main() {}".to_vec());
        assert_eq!(
            parse_asset_package(&extra),
            Err(ExportError::UnlistedFile("src/evil.rs".into()))
        );

        let mut traversal = package.files.clone();
        traversal.insert(
            CHECKSUM_FILE.into(),
            format!("{}  ../outside\n", sha256_hex(b"x")).into_bytes(),
        );
        assert_eq!(
            parse_asset_package(&traversal),
            Err(ExportError::UnsafePath("../outside".into()))
        );

        let mut newer = item.clone();
        newer.schema_version = SCHEMA_VERSION + 1;
        let mut files = package.files.clone();
        files.insert(
            "asset/manifest.json".into(),
            canonical_json(&newer).into_bytes(),
        );
        files.remove(CHECKSUM_FILE);
        let listing = checksum_listing(&files);
        files.insert(CHECKSUM_FILE.into(), listing);
        assert_eq!(
            parse_asset_package(&files),
            Err(ExportError::UnsupportedSchema(SCHEMA_VERSION + 1))
        );

        assert_eq!(
            asset_package(&item, &[]),
            Err(ExportError::MissingMedia("crate.svg".into()))
        );
        for unsafe_path in ["/etc/passwd", "a/../b", "a\\b", "C:/x", "trailing.", ""] {
            assert!(
                !is_safe_relative_path(unsafe_path),
                "{unsafe_path} accepted"
            );
        }
    }

    #[test]
    fn stage_package_bundles_assets_and_records_the_final_state() {
        use crate::stage::{Action, ActionType, Actor, Point, Track};
        let (item, media) = item_with_media();
        let stage = Stage {
            id: "stage-1".into(),
            name: "Crate Run".into(),
            actors: vec![Actor {
                id: "a1".into(),
                asset_id: item.id.clone(),
                ..Actor::default()
            }],
            tracks: vec![Track {
                actor_id: "a1".into(),
                actions: vec![Action {
                    id: "m".into(),
                    action_type: ActionType::Move,
                    duration_ticks: 10,
                    control_points: vec![Point { x: 50.0, y: 0.0 }],
                    ..Action::default()
                }],
            }],
            ..Stage::default()
        };
        let package = stage_package(&stage, &[(item.clone(), media.clone())]).unwrap();
        assert_eq!(
            package,
            stage_package(&stage, &[(item.clone(), media)]).unwrap()
        );
        assert_eq!(package.dir_name, "stage-crate-run");
        let recorded: Stage =
            serde_json::from_slice(&package.files["stage/manifest.json"]).unwrap();
        let state = recorded.final_state.unwrap();
        assert_eq!((state.total_ticks, state.actors[0].x), (10, 50.0));
        assert!(
            package
                .files
                .contains_key("assets/wooden-crate/manifest.json")
        );
        assert!(
            package.files.contains_key("src/stage.rs")
                && package.files.contains_key("tests/replay_test.rs")
        );
        assert_eq!(
            stage_package(&stage, &[]),
            Err(ExportError::MissingAsset(item.id))
        );
    }
}
