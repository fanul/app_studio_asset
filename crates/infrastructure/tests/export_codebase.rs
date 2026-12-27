//! Export as a standalone Cargo codebase: the exported crates must build and pass their
//! own tests with plain `cargo`, without the studio's database or server, and import back
//! without losing anything.

mod common;

use application::relations::AttachRequest;
use common::*;
use domain::manifest::{AssetType, Transform, Variant};
use domain::stage::{Action, ActionType, Actor, Bounds, Obstacle, Point, StageTransform, Track};
use domain::validation::Severity;
use domain::versioning::checksum;
use serde_json::json;
use std::path::Path;
use std::process::Command;

/// Runs `cargo <args>` inside an exported crate and returns stdout; panics with the output on failure.
fn cargo(dir: &Path, args: &[&str]) -> String {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    // One shared target directory so the exports reuse each other's compiled dependencies.
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("exported-crates");
    let output = Command::new(cargo)
        .args(args)
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target)
        .output()
        .expect("cargo runs");
    let (stdout, stderr) = (
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output.status.success(),
        "cargo {args:?} failed in {}\n{stdout}\n{stderr}",
        dir.display()
    );
    stdout
}

#[tokio::test]
async fn character_and_item_exports_pass_cargo_check_and_their_manifest_tests() {
    let dir = temp_dir("export");
    let studio = open(&dir).await;
    let sword = generated(&studio, AssetType::Item, "Iron Sword", "sword", 3).await;
    let hero = generated(&studio, AssetType::Character, "Field Medic", "medic", 2).await;
    let request = AttachRequest {
        item_asset_id: sword.id.clone(),
        slot: "right-hand".into(),
        anchor: "right-hand".into(),
        offset: Transform::default(),
    };
    let mut hero = studio
        .attach(&ctx(), &hero.id, request)
        .await
        .unwrap()
        .asset;
    hero.variants.push(Variant {
        id: "night".into(),
        name: "Night Shift".into(),
        overrides: json!({ "palette": ["#101820"] }),
        ..Variant::default()
    });
    let hero = studio
        .update(&ctx(), &hero.id.clone(), hero)
        .await
        .unwrap()
        .asset;

    for asset in [&hero, &sword] {
        let exported = studio.export_asset(&ctx(), &asset.id).await.unwrap();
        let package = Path::new(&exported.path);
        assert!(package.join("Cargo.toml").is_file() && package.join("checksums.sha256").is_file());
        cargo(package, &["check", "--quiet"]);
        let tests = cargo(package, &["test", "--quiet"]);
        assert!(tests.contains("4 passed"), "{tests}");
        // No trace of where it was exported from.
        for file in [
            "src/lib.rs",
            "asset/manifest.json",
            "README.md",
            "Cargo.toml",
        ] {
            let text = std::fs::read_to_string(package.join(file)).unwrap();
            assert!(
                !text.contains(dir.to_str().unwrap()),
                "{file} contains an absolute path"
            );
        }
    }
}

#[tokio::test]
async fn export_is_deterministic_and_round_trips_through_import() {
    let source_dir = temp_dir("roundtrip-a");
    let studio = open(&source_dir).await;
    let sword = generated(&studio, AssetType::Item, "Iron Sword", "sword", 3).await;
    let hero = generated(&studio, AssetType::Character, "Field Medic", "medic", 2).await;
    let offset = Transform {
        x: 0.05,
        y: 0.0,
        rotation: 10.0,
        scale: 0.9,
    };
    let request = AttachRequest {
        item_asset_id: sword.id.clone(),
        slot: "right-hand".into(),
        anchor: "right-hand".into(),
        offset,
    };
    let mut hero = studio
        .attach(&ctx(), &hero.id, request)
        .await
        .unwrap()
        .asset;
    hero.locks = vec!["identity".into(), "palette".into()];
    hero.variants.push(Variant {
        id: "night".into(),
        name: "Night Shift".into(),
        overrides: json!({ "palette": ["#101820"] }),
        ..Variant::default()
    });
    let hero_id = hero.id.clone();
    studio.update(&ctx(), &hero_id, hero).await.unwrap();
    let hero = studio.save(&ctx(), &hero_id).await.unwrap().asset;

    // Same manifest and version in, byte-identical package out.
    let read = |name: &str| std::fs::read(Path::new(name)).unwrap();
    let first = studio.export_asset(&ctx(), &hero.id).await.unwrap();
    let listing = read(&format!("{}/checksums.sha256", first.path));
    let second = studio.export_asset(&ctx(), &hero.id).await.unwrap();
    assert_eq!(first.checksum, second.checksum);
    assert_eq!(listing, read(&format!("{}/checksums.sha256", second.path)));
    studio.export_asset(&ctx(), &sword.id).await.unwrap();

    // A different studio, with an empty library, imports the crates.
    let target_dir = temp_dir("roundtrip-b");
    let other = open(&target_dir).await;
    copy_dir(
        &source_dir.join("exports/field-medic"),
        &target_dir.join("imports/field-medic"),
    );
    copy_dir(
        &source_dir.join("exports/iron-sword"),
        &target_dir.join("imports/iron-sword"),
    );
    let packages: Vec<String> = other
        .packages()
        .await
        .unwrap()
        .into_iter()
        .map(|package| package.name)
        .collect();
    assert_eq!(packages, vec!["imports/field-medic", "imports/iron-sword"]);

    let imported = other.import(&ctx(), "imports/field-medic").await.unwrap();
    assert_eq!(imported.asset, hero); // id, relations, variants, locks, version, metadata
    assert_eq!(checksum(&imported.asset), checksum(&hero));
    assert_eq!(
        (
            imported.asset.version,
            imported.asset.locks.len(),
            imported.asset.variants.len()
        ),
        (1, 2, 1)
    );
    assert_eq!(imported.asset.attachments[0].offset, offset);
    // The sword is not there yet, and the quality gate says so instead of dropping the relation.
    assert!(
        imported
            .issues
            .iter()
            .any(|issue| issue.code == "dependency_unresolved")
    );
    other.import(&ctx(), "imports/iron-sword").await.unwrap();
    let issues = other.validate(&hero.id).await.unwrap();
    assert!(
        !issues.iter().any(|issue| issue.severity == Severity::Error),
        "{issues:?}"
    );
    for file in imported.asset.media_files() {
        assert_eq!(
            other.media(&file.file_name()).await.unwrap(),
            studio.media(&file.file_name()).await.unwrap()
        );
    }

    // The source package was only read.
    assert_eq!(
        listing,
        std::fs::read(target_dir.join("imports/field-medic/checksums.sha256")).unwrap()
    );

    // A tampered package is refused as a whole.
    std::fs::write(
        target_dir.join("imports/iron-sword/asset/manifest.json"),
        b"{}",
    )
    .unwrap();
    assert!(other.import(&ctx(), "imports/iron-sword").await.is_err());
    assert!(other.import(&ctx(), "imports/../../etc").await.is_err());
}

#[tokio::test]
async fn stage_export_passes_cargo_check_and_the_deterministic_replay_test() {
    let dir = temp_dir("stage-export");
    let studio = open(&dir).await;
    let hero = generated(&studio, AssetType::Character, "Hero", "explorer", 2).await;
    let crate_item = generated(&studio, AssetType::Item, "Crate", "wooden crate", 5).await;
    let mut stage = studio
        .create_stage(&ctx(), "Crate Jump")
        .await
        .unwrap()
        .stage;
    stage.actors.push(Actor {
        id: "hero".into(),
        asset_id: hero.id.clone(),
        transform: StageTransform {
            x: 140.0,
            y: 500.0,
            ..Default::default()
        },
        ..Default::default()
    });
    stage.obstacles.push(Obstacle {
        id: "crate".into(),
        asset_id: crate_item.id.clone(),
        transform: StageTransform {
            x: 400.0,
            y: 500.0,
            ..Default::default()
        },
        collision_bounds: Bounds {
            x: -30.0,
            y: -60.0,
            width: 60.0,
            height: 60.0,
        },
        ..Default::default()
    });
    let point = |x: f64, y: f64| Point { x, y };
    stage.tracks.push(Track {
        actor_id: "hero".into(),
        actions: vec![
            Action {
                id: "walk".into(),
                action_type: ActionType::Move,
                duration_ticks: 30,
                control_points: vec![point(300.0, 500.0)],
                ..Default::default()
            },
            Action {
                id: "jump".into(),
                action_type: ActionType::Jump,
                duration_ticks: 24,
                control_points: vec![point(400.0, 380.0), point(520.0, 500.0)],
                ..Default::default()
            },
        ],
    });
    let saved = studio
        .update_stage(&ctx(), &stage.id.clone(), stage)
        .await
        .unwrap();

    let exported = studio.export_stage(&ctx(), &saved.stage.id).await.unwrap();
    let package = Path::new(&exported.path);
    assert!(package.ends_with("exports/stage-crate-jump"));
    cargo(package, &["check", "--quiet"]);
    let tests = cargo(package, &["test", "--quiet"]);
    assert!(tests.contains("5 passed"), "{tests}");
    // The runnable demo replays to the digest the studio recorded.
    let demo = cargo(package, &["run", "--quiet"]);
    assert!(
        demo.contains(&format!("digest {}", saved.simulation.digest)),
        "{demo}"
    );
    assert!(demo.contains("54 ticks"));
}
