//! Acceptance checks against real SQLite and filesystem storage.

mod common;

use application::assets::NewAsset;
use application::error::AppError;
use application::generation::RandomizeRequest;
use application::relations::AttachRequest;
use common::*;
use domain::assets::{Filter, Tab};
use domain::generation::{GenerateRequest, Scope};
use domain::manifest::{AssetType, ReferenceImage, Status, Transform, Variant, View};
use domain::stage::{
    Action, ActionType, Actor, Bounds, Obstacle, PathKind, Point, StageTransform, Track,
};
use domain::validation::Severity;
use domain::versioning::SnapshotReason;
use serde_json::json;

fn codes(issues: &[domain::validation::Issue], severity: Severity) -> Vec<&'static str> {
    issues
        .iter()
        .filter(|issue| issue.severity == severity)
        .map(|issue| issue.code)
        .collect()
}

#[tokio::test]
async fn character_and_item_are_created_from_a_manifest_and_survive_a_restart() {
    let dir = temp_dir("restart");
    let (hero_id, crate_id) = {
        let studio = open(&dir).await;
        let mut hero = create(&studio, AssetType::Character, "Field Medic").await;
        hero.description = "Calm under pressure".into();
        hero.tags.push("profession:medical".into());
        hero.consistency.immutable_identity_traits = vec!["red cross armband".into()];
        hero.character.as_mut().unwrap().hair = "short black".into();
        let hero = studio
            .update(&ctx(), &hero.id.clone(), hero)
            .await
            .unwrap()
            .asset;
        let hero = studio.save(&ctx(), &hero.id).await.unwrap().asset;
        assert_eq!(hero.version, 1);
        let item = create(&studio, AssetType::Item, "Supply Crate").await;
        assert!(item.item.is_some() && item.character.is_none());
        (hero.id, item.id)
    };

    let studio = open(&dir).await; // "restart": same directory, new process state
    let hero = studio.get(&hero_id).await.unwrap().asset;
    assert_eq!(
        (hero.name.as_str(), hero.version, hero.slug.as_str()),
        ("Field Medic", 1, "field-medic")
    );
    assert_eq!(hero.character.unwrap().hair, "short black");
    assert!(
        hero.tags.contains(&"profession:medical".to_string())
            && hero.tags.contains(&"type:character".to_string())
    );
    assert_eq!(
        studio.get(&crate_id).await.unwrap().asset.asset_type,
        AssetType::Item
    );
    assert_eq!(studio.history(&hero_id).await.unwrap().len(), 1);
    assert!(
        studio
            .audit_trail(50)
            .await
            .unwrap()
            .iter()
            .any(|entry| entry.action == "asset.save" && entry.entity_id == hero_id)
    );
}

#[tokio::test]
async fn six_reference_views_are_stored() {
    let dir = temp_dir("views");
    let studio = open(&dir).await;
    let mut hero = create(&studio, AssetType::Character, "Turnaround").await;
    for view in View::ALL {
        let file = studio
            .upload(
                &ctx(),
                &format!("{}.svg", view.as_str()),
                &svg(view.as_str()),
            )
            .await
            .unwrap();
        hero.reference_images
            .push(ReferenceImage { view: *view, file });
    }
    hero.thumbnail = Some(hero.reference_images[0].file.clone());
    let saved = studio.update(&ctx(), &hero.id.clone(), hero).await.unwrap();
    assert_eq!(saved.asset.reference_images.len(), 6);
    let warnings = codes(&saved.issues, Severity::Warning);
    assert!(
        !warnings.contains(&"turnaround_incomplete") && !warnings.contains(&"references_missing")
    );
    assert!(!codes(&saved.issues, Severity::Error).contains(&"file_missing"));
    for image in &saved.asset.reference_images {
        assert_eq!(
            studio.media(&image.file.file_name()).await.unwrap(),
            svg(image.view.as_str())
        );
    }

    // Uploads are checked at the boundary.
    assert!(matches!(
        studio.upload(&ctx(), "shell.svg", b"#!/bin/sh").await,
        Err(AppError::Media(_))
    ));
    assert!(matches!(
        studio.upload(&ctx(), "fake.png", &svg("x")).await,
        Err(AppError::Media(_))
    ));
}

#[tokio::test]
async fn search_filters_tabs_and_soft_delete() {
    let dir = temp_dir("search");
    let studio = open(&dir).await;
    let mut medic = create(&studio, AssetType::Character, "Field Medic").await;
    medic.tags.push("profession:medical".into());
    medic.free_tags.push("starter".into());
    let medic = studio
        .update(&ctx(), &medic.id.clone(), medic)
        .await
        .unwrap()
        .asset;
    let sword = create(&studio, AssetType::Item, "Iron Sword").await;

    let search = async |filter: Filter| -> Vec<String> {
        studio
            .list(&filter, false)
            .await
            .unwrap()
            .into_iter()
            .map(|view| view.asset.name)
            .collect()
    };
    assert_eq!(
        search(Filter {
            q: "medic".into(),
            ..Filter::default()
        })
        .await,
        vec!["Field Medic"]
    );
    assert_eq!(
        search(Filter {
            q: "profession:medical".into(),
            ..Filter::default()
        })
        .await,
        vec!["Field Medic"]
    );
    assert_eq!(
        search(Filter {
            q: "medis".into(),
            ..Filter::default()
        })
        .await,
        vec!["Field Medic"]
    ); // Indonesian alias
    assert_eq!(
        search(Filter {
            q: "starter".into(),
            ..Filter::default()
        })
        .await,
        vec!["Field Medic"]
    );
    assert_eq!(
        search(Filter {
            asset_type: Some(AssetType::Item),
            ..Filter::default()
        })
        .await,
        vec!["Iron Sword"]
    );
    assert_eq!(
        search(Filter {
            status: Some(Status::Approved),
            ..Filter::default()
        })
        .await,
        Vec::<String>::new()
    );
    assert_eq!(
        search(Filter {
            tab: Tab::Saved,
            ..Filter::default()
        })
        .await,
        Vec::<String>::new()
    );
    assert_eq!(
        studio.suggest_tags("prof").await.unwrap(),
        vec!["profession:", "profession:medical"]
    );

    studio.delete(&ctx(), &sword.id).await.unwrap();
    assert_eq!(search(Filter::default()).await, vec!["Field Medic"]);
    assert!(matches!(
        studio.get(&sword.id).await,
        Err(AppError::NotFound(_))
    ));
    assert_eq!(
        studio.list(&Filter::default(), true).await.unwrap().len(),
        1
    );
    studio.restore(&ctx(), &sword.id).await.unwrap();
    assert_eq!(search(Filter::default()).await.len(), 2);
    assert_eq!(
        studio.get(&medic.id).await.unwrap().asset.name,
        "Field Medic"
    );
}

#[tokio::test]
async fn variant_is_a_delta_not_a_copy() {
    let dir = temp_dir("variant");
    let studio = open(&dir).await;
    let mut sword = create(&studio, AssetType::Item, "Iron Sword").await;
    sword.palette = vec!["#888888".into()];
    let whole_parent = serde_json::to_value(&sword).unwrap();
    let mut overrides = whole_parent.clone(); // a client that sends the entire parent back
    overrides["palette"] = json!(["#aa5522"]);
    overrides["item"]["material"] = json!("rusted iron");
    sword.variants.push(Variant {
        id: "rusty".into(),
        name: "Rusty".into(),
        overrides,
        ..Variant::default()
    });
    let sword = studio
        .update(&ctx(), &sword.id.clone(), sword)
        .await
        .unwrap()
        .asset;

    assert_eq!(
        sword.variants[0].overrides,
        json!({ "palette": ["#aa5522"], "item": { "material": "rusted iron" } })
    );
    assert_eq!(sword.variants[0].parent_asset_id, sword.id);
    let resolved = sword.resolve_variant("rusty").unwrap();
    assert_eq!(resolved.palette, vec!["#aa5522"]);
    assert_eq!(resolved.item.unwrap().material, "rusted iron");
    assert_eq!(
        studio
            .list(
                &Filter {
                    tab: Tab::Variants,
                    ..Filter::default()
                },
                false
            )
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn locked_fields_do_not_change_on_regenerate_or_randomize() {
    let dir = temp_dir("locks");
    let studio = open(&dir).await;
    let mut hero = generated(&studio, AssetType::Character, "Hero", "a brave explorer", 1).await;
    hero.locks = vec!["identity".into(), "palette".into()];
    let hero = studio
        .update(&ctx(), &hero.id.clone(), hero)
        .await
        .unwrap()
        .asset;

    let request = GenerateRequest {
        asset_id: Some(hero.id.clone()),
        asset_type: AssetType::Character,
        prompt: "a tired mage".into(),
        seed: 777,
        variants: 3,
        ..GenerateRequest::default()
    };
    let candidates = studio.generate(&ctx(), request).await.unwrap();
    assert_eq!(candidates.len(), 3);
    // Generating never touches the asset itself.
    assert_eq!(studio.get(&hero.id).await.unwrap().asset, hero);
    for candidate in &candidates {
        assert_eq!(candidate.proposed.palette, hero.palette);
        assert_eq!(candidate.skipped_locked, vec!["identity", "palette"]);
        assert!(candidate.composed_prompt.starts_with("[1 identity/style]"));
    }
    assert_ne!(
        candidates[0].proposed.description,
        candidates[1].proposed.description
    );

    let approved = studio
        .approve(&ctx(), &candidates[1].id)
        .await
        .unwrap()
        .asset;
    assert_eq!(approved.palette, hero.palette);
    assert_eq!(
        approved.consistency.immutable_identity_traits,
        hero.consistency.immutable_identity_traits
    );
    assert_eq!(
        approved.character.as_ref().unwrap().hair,
        hero.character.as_ref().unwrap().hair
    );
    assert_ne!(approved.description, hero.description);
    assert_eq!(approved.seed, Some(778));
    assert_eq!(
        approved.prompt_history.last().unwrap().prompt,
        "a tired mage"
    );
    assert_eq!(
        studio.history(&hero.id).await.unwrap()[0].reason,
        SnapshotReason::PreGenerate
    );
    assert!(matches!(
        studio.approve(&ctx(), &candidates[1].id).await,
        Err(AppError::Invalid(_))
    ));

    // Promote keeps the proposal as a variant and leaves the asset alone.
    let promoted = studio
        .promote(&ctx(), &candidates[2].id)
        .await
        .unwrap()
        .asset;
    assert_eq!(promoted.description, approved.description);
    assert_eq!(promoted.variants.len(), 1);
    assert!(promoted.variants[0].overrides.get("palette").is_none());

    // Randomize of the whole asset: locked components still do not move.
    let randomized = studio
        .randomize(
            &ctx(),
            &hero.id,
            RandomizeRequest {
                scope: Scope::Entire,
                component: None,
                seed: Some(4242),
            },
        )
        .await
        .unwrap()
        .asset;
    assert_eq!(randomized.palette, hero.palette);
    assert_eq!(
        randomized.consistency.immutable_identity_traits,
        hero.consistency.immutable_identity_traits
    );
    // Randomizing exactly the locked component changes nothing in it.
    let request = RandomizeRequest {
        scope: Scope::Component,
        component: Some("palette".into()),
        seed: Some(5),
    };
    assert_eq!(
        studio
            .randomize(&ctx(), &hero.id, request)
            .await
            .unwrap()
            .asset
            .palette,
        hero.palette
    );
}

#[tokio::test]
async fn item_attaches_to_a_hand_slot_with_a_saved_offset() {
    let dir = temp_dir("attach");
    let studio = open(&dir).await;
    let hero = generated(&studio, AssetType::Character, "Hero", "knight", 2).await;
    let sword = generated(&studio, AssetType::Item, "Sword", "sword", 3).await;
    let offset = Transform {
        x: 0.03,
        y: -0.02,
        rotation: 20.0,
        scale: 1.2,
    };
    let request = AttachRequest {
        item_asset_id: sword.id.clone(),
        slot: "right-hand".into(),
        anchor: "right-hand".into(),
        offset,
    };
    studio.attach(&ctx(), &hero.id, request).await.unwrap();

    let stored = studio.get(&hero.id).await.unwrap();
    let attachment = &stored.asset.attachments[0];
    assert_eq!(
        (
            attachment.slot.as_str(),
            attachment.anchor.as_str(),
            attachment.offset
        ),
        ("right-hand", "right-hand", offset)
    );
    assert_eq!(attachment.item_asset_id, sword.id);
    assert!(
        stored
            .asset
            .dependencies
            .iter()
            .any(|dependency| dependency.asset_id == sword.id)
    );
    assert!(!codes(&stored.issues, Severity::Error).contains(&"dependency_unresolved"));

    // Deleting the item leaves a dangling relation, which the quality gate reports.
    studio.delete(&ctx(), &sword.id).await.unwrap();
    assert!(
        codes(&studio.validate(&hero.id).await.unwrap(), Severity::Error)
            .contains(&"dependency_unresolved")
    );
    studio.restore(&ctx(), &sword.id).await.unwrap();

    let bad = AttachRequest {
        item_asset_id: sword.id.clone(),
        slot: "tail".into(),
        anchor: "right-hand".into(),
        offset,
    };
    assert!(matches!(
        studio.attach(&ctx(), &hero.id, bad).await,
        Err(AppError::Relation(_))
    ));
    let attachment_id = stored.asset.attachments[0].id.clone();
    assert!(
        studio
            .detach(&ctx(), &hero.id, &attachment_id)
            .await
            .unwrap()
            .asset
            .attachments
            .is_empty()
    );
}

#[tokio::test]
async fn quality_gate_blocks_publish_and_export_on_errors() {
    let dir = temp_dir("gate");
    let studio = open(&dir).await;
    let item = create(&studio, AssetType::Item, "Bare Item").await;
    let errors = codes(&studio.validate(&item.id).await.unwrap(), Severity::Error);
    assert!(
        errors.contains(&"item_anchor_missing") && errors.contains(&"license_missing"),
        "{errors:?}"
    );
    assert!(matches!(
        studio.publish(&ctx(), &item.id).await,
        Err(AppError::Validation(_))
    ));
    assert!(matches!(
        studio.export_asset(&ctx(), &item.id).await,
        Err(AppError::Validation(_))
    ));

    // A complete asset passes: warnings alone never block.
    let sword = generated(&studio, AssetType::Item, "Sword", "sword", 3).await;
    let issues = studio.validate(&sword.id).await.unwrap();
    assert_eq!(codes(&issues, Severity::Error), Vec::<&str>::new());
    assert!(codes(&issues, Severity::Warning).contains(&"status_not_approved"));
    let published = studio.publish(&ctx(), &sword.id).await.unwrap().asset;
    assert_eq!((published.status, published.version), (Status::Approved, 1));
    assert!(published.tags.contains(&"status:approved".to_string()));
}

#[tokio::test]
async fn history_diff_and_restore() {
    let dir = temp_dir("history");
    let studio = open(&dir).await;
    let mut item = create(&studio, AssetType::Item, "Lamp").await;
    studio.save(&ctx(), &item.id).await.unwrap();
    item.description = "Brass lamp".into();
    item.version = 99; // identity fields in an autosave body are ignored
    let item = studio
        .update(&ctx(), &item.id.clone(), item)
        .await
        .unwrap()
        .asset;
    assert_eq!(item.version, 1);
    let history = studio.history(&item.id).await.unwrap();
    let changes = studio
        .diff(&item.id, &history[0].id, "current")
        .await
        .unwrap();
    assert_eq!(
        changes
            .iter()
            .map(|change| change.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/description", "/updated_at"]
    );

    let restored = studio
        .restore_snapshot(&ctx(), &item.id, &history[0].id)
        .await
        .unwrap()
        .asset;
    assert_eq!(restored.description, "");
    let reasons: Vec<SnapshotReason> = studio
        .history(&item.id)
        .await
        .unwrap()
        .iter()
        .map(|snapshot| snapshot.reason)
        .collect();
    assert_eq!(
        reasons,
        vec![SnapshotReason::PreRestore, SnapshotReason::Save]
    );
}

#[tokio::test]
async fn templates_are_seeded_once_and_can_be_instantiated() {
    let dir = temp_dir("templates");
    let studio = open(&dir).await;
    assert_eq!(studio.seed_templates(&ctx()).await.unwrap(), 3);
    assert_eq!(studio.seed_templates(&ctx()).await.unwrap(), 0);
    let templates = studio
        .list(
            &Filter {
                tab: Tab::Templates,
                ..Filter::default()
            },
            false,
        )
        .await
        .unwrap();
    assert_eq!(templates.len(), 3);
    let template = templates
        .iter()
        .find(|view| view.asset.asset_type == AssetType::Character)
        .unwrap();
    assert_eq!(template.asset.reference_images.len(), 6);
    let new = NewAsset {
        asset_type: AssetType::Character,
        name: "My Hero".into(),
        template_id: Some(template.asset.id.clone()),
    };
    let hero = studio.create(&ctx(), new).await.unwrap().asset;
    assert!(hero.id != template.asset.id && !hero.template && hero.version == 0);
    assert_eq!(hero.palette, template.asset.palette);
}

#[tokio::test]
async fn stage_drag_drop_paths_jump_and_deterministic_playback() {
    let dir = temp_dir("stage");
    let studio = open(&dir).await;
    let hero = generated(&studio, AssetType::Character, "Hero", "explorer", 2).await;
    let crate_item = generated(&studio, AssetType::Item, "Crate", "wooden crate", 5).await;
    let created = studio
        .create_stage(&ctx(), "Crate Jump")
        .await
        .unwrap()
        .stage;

    // Drop a saved character and a crate (as obstacle), then drag the character.
    let mut stage = created.clone();
    stage.actors.push(Actor {
        id: "hero".into(),
        asset_id: hero.id.clone(),
        transform: StageTransform {
            x: 100.0,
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
    stage.actors[0].transform.x = 140.0; // moved by drag
    let point = |x: f64, y: f64| Point { x, y };
    let walk = Action {
        id: "walk".into(),
        action_type: ActionType::Move,
        duration_ticks: 30,
        control_points: vec![point(300.0, 500.0)],
        ..Default::default()
    };
    let jump = Action {
        id: "jump".into(),
        action_type: ActionType::Jump,
        duration_ticks: 24,
        control_points: vec![point(400.0, 470.0), point(520.0, 500.0)],
        ..Default::default()
    };
    stage.tracks.push(Track {
        actor_id: "hero".into(),
        actions: vec![walk, jump],
    });

    let saved = studio
        .update_stage(&ctx(), &created.id, stage.clone())
        .await
        .unwrap();
    assert_eq!(saved.stage.actors[0].transform.x, 140.0);
    assert_eq!(saved.stage.actors[0].asset_version, hero.version);
    // The low arc clips the crate: the planner warns.
    assert!(
        saved
            .simulation
            .warnings
            .iter()
            .any(|warning| warning.code == domain::stage::WarningCode::ArcIntersectsObstacle)
    );

    // Drag the apex up, and bend the walk into a Bezier curve.
    let mut stage = saved.stage.clone();
    stage.tracks[0].actions[1].control_points[0] = point(400.0, 380.0);
    stage.tracks[0].actions[0].path = PathKind::Bezier;
    stage.tracks[0].actions[0].control_points = vec![
        point(180.0, 420.0),
        point(260.0, 420.0),
        point(300.0, 500.0),
    ];
    let saved = studio
        .update_stage(&ctx(), &created.id, stage)
        .await
        .unwrap();
    let intersections = saved
        .simulation
        .warnings
        .iter()
        .filter(|warning| warning.code == domain::stage::WarningCode::ArcIntersectsObstacle)
        .count();
    assert_eq!(intersections, 0);

    // Same manifest, seed and tick rate: identical state on every tick.
    let first = studio.simulate(&saved.stage).await.unwrap();
    let second = studio.simulate(&saved.stage).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(first.total_ticks, 54);
    let last = &first.frames.last().unwrap().actors[0];
    assert_eq!((last.x, last.y), (520.0, 500.0));
    assert_eq!(
        saved.stage.final_state.as_ref().unwrap().digest,
        first.digest
    );

    // Stored: a restart reproduces the same replay.
    drop(studio);
    let reopened = open(&dir).await;
    let again = reopened.stage(&created.id).await.unwrap();
    assert_eq!(again.simulation.digest, first.digest);
    assert_eq!(
        reopened
            .save_stage(&ctx(), &created.id)
            .await
            .unwrap()
            .stage
            .version,
        1
    );
}

#[tokio::test]
async fn starter_characters_are_seeded_once_and_a_locked_outfit_survives_randomize() {
    let dir = temp_dir("starters");
    let studio = open(&dir).await;
    let catalog = domain::wardrobe::catalog();
    let expected = catalog.starters.len() + catalog.props.len();
    assert_eq!(studio.seed_starters(&ctx()).await.unwrap(), expected);
    assert_eq!(
        studio.seed_starters(&ctx()).await.unwrap(),
        0,
        "seeding is idempotent"
    );

    let starters = studio.list(&Filter::default(), false).await.unwrap();
    assert_eq!(starters.len(), expected);
    let courier = starters
        .iter()
        .find(|view| view.asset.slug == "kurir")
        .unwrap();
    assert!(courier.asset.template && courier.asset.version == 1);
    let look = courier
        .asset
        .character
        .as_ref()
        .unwrap()
        .look
        .as_ref()
        .unwrap();
    assert_eq!(look.wear["prop"].part, "parcel");
    let gate = studio.validate(&courier.asset.id).await.unwrap();
    assert_eq!(codes(&gate, Severity::Error), Vec::<&str>::new());

    // A copy keeps the figure. With the outfit locked, randomize changes other things only.
    let new = NewAsset {
        asset_type: AssetType::Character,
        name: "Kurir Pagi".into(),
        template_id: Some(courier.asset.id.clone()),
    };
    let mut mine = studio.create(&ctx(), new).await.unwrap().asset;
    assert_eq!(mine.character.as_ref().unwrap().look.as_ref(), Some(look));
    mine.locks = vec!["outfit".to_string()];
    let mine = studio
        .update(&ctx(), &mine.id.clone(), mine)
        .await
        .unwrap()
        .asset;
    let request = RandomizeRequest {
        scope: Scope::Unlocked,
        component: None,
        seed: Some(31),
    };
    let rolled = studio
        .randomize(&ctx(), &mine.id, request)
        .await
        .unwrap()
        .asset;
    let before = mine.character.as_ref().unwrap().look.as_ref().unwrap();
    let after = rolled.character.as_ref().unwrap().look.as_ref().unwrap();
    assert_eq!(after.wear, before.wear, "the locked outfit did not move");
    assert_ne!(
        (&after.skin, &after.expression, &after.pose),
        (&before.skin, &before.expression, &before.pose)
    );

    // A starter the user deleted stays deleted.
    studio.delete(&ctx(), &courier.asset.id).await.unwrap();
    assert_eq!(studio.seed_starters(&ctx()).await.unwrap(), 0);
}

#[tokio::test]
async fn a_recipe_creates_a_draft_and_a_wrong_one_creates_nothing() {
    use domain::manifest::{Look, Model, Piece, Source, Worn};
    use domain::recipes::Recipe;

    let dir = temp_dir("recipes");
    let studio = open(&dir).await;
    let worn = |part: &str| Worn {
        part: part.to_string(),
        colors: vec![],
    };
    let mut recipe = Recipe {
        asset_type: "character".into(),
        name: "Pesumo tentara".into(),
        brief: "pesumo dengan baju tentara".into(),
        author: "test-model".into(),
        look: Some(Look {
            build: 46,
            hair: Some(worn("hair-topknot")),
            wear: [
                ("top", "field-shirt"),
                ("bottom", "cargo"),
                ("hat", "kabuto"),
            ]
            .into_iter()
            .map(|(slot, part)| (slot.to_string(), worn(part)))
            .collect(),
            ..Look::default()
        }),
        ..Recipe::default()
    };

    // The helmet is not in the catalogue: nothing is stored, and the issue names the field.
    let Err(AppError::Validation(issues)) = studio.create_from_recipe(&ctx(), recipe.clone()).await
    else {
        panic!("a recipe with an unknown part must be rejected");
    };
    assert_eq!(
        (issues[0].code, issues[0].field.as_str()),
        ("look_part_unknown", "look.wear.hat")
    );
    assert!(
        studio
            .list(&Filter::default(), false)
            .await
            .unwrap()
            .is_empty()
    );

    recipe.look.as_mut().unwrap().wear.remove("hat");
    let saved = studio
        .create_from_recipe(&ctx(), recipe.clone())
        .await
        .unwrap();
    assert_eq!(
        (saved.asset.source, saved.asset.version),
        (Source::Imported, 0)
    );
    assert_eq!(
        saved.asset.prompt_history[0].prompt,
        "pesumo dengan baju tentara"
    );
    assert!(
        saved
            .issues
            .iter()
            .all(|issue| !issue.code.starts_with("look_"))
    );
    // Asked again, the same name gets its own slug, and the asset reads back as its recipe.
    let again = studio.create_from_recipe(&ctx(), recipe).await.unwrap();
    assert_ne!(again.asset.slug, saved.asset.slug);
    let back = studio.recipe_of(&saved.asset.id).await.unwrap();
    assert_eq!(back.look.unwrap().build, 46);

    // An object is a model; its size, pivot and grip follow from the shape.
    let boat = Recipe {
        asset_type: "item".into(),
        name: "Perahu".into(),
        model: Some(Model {
            palette: vec!["#8C4A2B".into()],
            pieces: vec![Piece {
                shape: "box".into(),
                size: [2.0, 0.4, 0.6],
                at: [0.0, 0.2, 0.0],
                ..Piece::default()
            }],
        }),
        ..Recipe::default()
    };
    let boat = studio.create_from_recipe(&ctx(), boat).await.unwrap();
    assert_eq!(boat.asset.item.as_ref().unwrap().dimensions.width, 1.7);
    assert!(
        !codes(&boat.issues, Severity::Error)
            .iter()
            .any(|code| code.starts_with("item_") || code.starts_with("model_"))
    );
    assert!(
        application::recipes::prompt("perahu nelayan", "item")
            .unwrap()
            .contains("perahu nelayan")
    );
    assert!(application::recipes::prompt("x", "spaceship").is_err());
}

/// A model that answers from a script, and counts how often it was asked.
struct Scripted {
    answers: std::sync::Mutex<Vec<Result<String, String>>>,
    prompts: std::sync::Mutex<Vec<String>>,
}

impl Scripted {
    fn new(answers: Vec<Result<&str, &str>>) -> Self {
        let answers = answers
            .into_iter()
            .rev()
            .map(|answer| answer.map(str::to_string).map_err(str::to_string))
            .collect();
        Self {
            answers: std::sync::Mutex::new(answers),
            prompts: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl application::ports::TextModel for Scripted {
    fn name(&self) -> &str {
        "scripted-model"
    }

    async fn complete(
        &self,
        prompt: &str,
    ) -> application::ports::PortResult<application::ports::Completion> {
        self.prompts.lock().unwrap().push(prompt.to_string());
        let text = match self.answers.lock().unwrap().pop() {
            Some(Ok(answer)) => answer,
            Some(Err(message)) => return Err(application::ports::PortError::Provider(message)),
            None => "I have nothing more to say.".to_string(),
        };
        let usage = application::ports::Usage::estimate(prompt, &text);
        Ok(application::ports::Completion { text, usage })
    }
}

#[tokio::test]
async fn a_model_writes_an_asset_and_is_corrected_when_it_is_wrong() {
    let dir = temp_dir("model");
    let studio = open(&dir).await;
    let wrong = r#"Here you go: {"type":"item","name":"Pesumo","author":"someone-else","look":{"build":40,"wear":{"hat":{"part":"kabuto"}}}}"#;
    let right = r#"```json
{"type":"character","name":"Pesumo tentara","look":{"build":46,"hair":{"part":"hair-topknot"},"wear":{"top":{"part":"field-shirt"},"bottom":{"part":"cargo"}}}}
```"#;

    // First answer names a part that does not exist; the model is told so and corrects it.
    let model = Scripted::new(vec![Ok(wrong), Ok(right)]);
    let written = studio
        .create_with_model(&ctx(), &model, "pesumo dengan baju tentara", "character")
        .await
        .unwrap();
    assert_eq!(
        (written.attempts, written.model.as_str()),
        (2, "scripted-model")
    );
    let asset = &written.saved.asset;
    // The asked-for type and the answering model win over what the model claimed.
    assert_eq!(
        (asset.asset_type, asset.author.as_str()),
        (AssetType::Character, "scripted-model")
    );
    assert_eq!(asset.prompt_history[0].prompt, "pesumo dengan baju tentara");
    let prompts = model.prompts.lock().unwrap().clone();
    assert!(
        prompts[0].contains("Request: pesumo dengan baju tentara")
            && !prompts[0].contains("Your previous answer")
    );
    assert!(prompts[1].contains("Your previous answer"));
    assert!(prompts[1].contains("- look.wear.hat: look_part_unknown (kabuto)"));
    assert_eq!(
        studio.list(&Filter::default(), false).await.unwrap().len(),
        1
    );

    // A model that never produces a recipe is stopped after three tries; nothing is stored.
    let stubborn = Scripted::new(vec![Ok("no"), Ok("still no"), Ok("{ broken"), Ok(right)]);
    let Err(AppError::Validation(issues)) = studio
        .create_with_model(&ctx(), &stubborn, "apa saja", "character")
        .await
    else {
        panic!("three unreadable answers must end in an error");
    };
    assert_eq!(issues[0].code, "recipe_not_json");
    assert_eq!(stubborn.prompts.lock().unwrap().len(), 3);
    assert_eq!(
        studio.list(&Filter::default(), false).await.unwrap().len(),
        1
    );

    // The service's own failure reaches the caller as it is, and an empty brief asks nobody.
    let down = Scripted::new(vec![Err("Model ini sedang tidak tersedia.")]);
    let Err(AppError::Provider(message)) = studio
        .create_with_model(&ctx(), &down, "kurir", "character")
        .await
    else {
        panic!("a provider failure must surface");
    };
    assert_eq!(message, "Model ini sedang tidak tersedia.");
    let idle = Scripted::new(vec![Ok(right)]);
    assert!(
        studio
            .create_with_model(&ctx(), &idle, "  ", "character")
            .await
            .is_err()
    );
    assert!(idle.prompts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_film_is_written_cast_and_stored_as_one_thing() {
    let dir = temp_dir("film");
    let studio = open(&dir).await;
    studio.seed_starters(&ctx()).await.unwrap();
    let before = studio.list(&Filter::default(), false).await.unwrap().len();

    let prompt = studio.film_prompt("terjadinya awan", 30.0).await.unwrap();
    assert!(prompt.contains("Idea: terjadinya awan") && prompt.contains("guru (character, Guru)"));
    assert!(prompt.contains("awan (environment, Awan)"));
    assert!(studio.film_prompt(" ", 30.0).await.is_err());
    assert!(studio.film_prompt("awan", 500.0).await.is_err());

    // The first script casts someone the library does not have and is far too short.
    let wrong = r#"{"title":"Awan","cast":[{"id":"prof","use":"profesor"}],"shots":[{"seconds":5,"caption":"Awan","cues":[{"cast":"prof"}]}]}"#;
    let right = r##"Here is the film:
{"title":"Terjadinya awan","logline":"Air menguap, naik, lalu menjadi awan.",
 "cast":[{"id":"guru","size":2,"use":"guru"},{"id":"awan","size":5,"use":"awan"},
         {"id":"tetes","size":0.1,"recipe":{"type":"item","name":"Tetes air","model":{"palette":["#6FBDE6"],"pieces":[{"shape":"ball","size":[0.2,0.26,0.2],"at":[0,0.13,0]}]}}}],
 "shots":[
  {"seconds":3,"caption":"Dari mana awan datang?","picture":"Guru menunjuk langit.","backdrop":"sea","camera":{"frame":"medium","at":[-3,1.5,0]},
   "cues":[{"cast":"guru","from":{"at":[-3,0,0],"scale":1},"pose":"point","expression":"thinking","motion":"nod"}]},
  {"seconds":5,"caption":"Air laut menguap dan naik","picture":"Tetes air naik.","backdrop":"sea","camera":{"frame":"wide","at":[0,2,0],"to":[0,3,0]},
   "cues":[{"cast":"tetes","from":{"at":[0,0.2,0],"scale":1},"to":{"at":[0,5,0],"scale":0.6},"copies":12,"spread":[3,0.4,1]}]},
  {"seconds":4,"caption":"Di atas, uap menjadi awan","picture":"Awan membesar.","backdrop":"sky","camera":{"frame":"medium","at":[0,3,0]},
   "cues":[{"cast":"awan","from":{"at":[0,2,0],"scale":0},"to":{"at":[0,2,0],"scale":1.4}}]}]}"##;
    let model = Scripted::new(vec![Ok(wrong), Ok(right)]);
    let written = studio
        .create_film_with_model(&ctx(), &model, "terjadinya awan", 12.0)
        .await
        .unwrap();
    assert_eq!(written.attempts, 2);
    // Both rounds are on record: what each cost and why the first one came back.
    assert_eq!(
        written
            .calls
            .iter()
            .map(|call| call.outcome)
            .collect::<Vec<_>>(),
        ["rejected", "accepted"]
    );
    assert!(
        written.calls[0]
            .issues
            .contains(&"film_cast_missing".to_string())
    );
    assert_eq!(
        written.usage.total_tokens,
        written.calls[0].usage.total_tokens + written.calls[1].usage.total_tokens
    );
    assert!(written.usage.estimated && written.usage.prompt_tokens > 1000);
    let film = written.saved.asset.film.as_ref().unwrap();
    assert_eq!(film.cast[2].size, 0.1);
    let second = model.prompts.lock().unwrap()[1].clone();
    assert!(second.contains("- cast.0.use: film_cast_missing (profesor)"));
    assert!(second.contains("- shots: film_length_off"));

    let film_asset = &written.saved.asset;
    assert_eq!(
        (film_asset.asset_type, film_asset.author.as_str()),
        (AssetType::Animation, "scripted-model")
    );
    let film = film_asset.film.as_ref().unwrap();
    assert_eq!(domain::film::duration(film), 12.0);
    assert!(film.cast.iter().all(|member| !member.asset_id.is_empty()));
    // The film and the one new cast member arrived together; the two library members were reused.
    let after = studio.list(&Filter::default(), false).await.unwrap();
    assert_eq!(after.len(), before + 2);
    let drop = after
        .iter()
        .find(|view| view.asset.slug == "tetes-air")
        .unwrap();
    assert_eq!(drop.asset.author, "scripted-model");
    assert_eq!(film_asset.dependencies.len(), 3);
    let errors = codes(&written.saved.issues, Severity::Error);
    assert!(
        !errors
            .iter()
            .any(|code| code.starts_with("film_") || *code == "dependency_unresolved"),
        "{errors:?}"
    );

    // A script that stays wrong stores nothing at all, not even its valid cast recipes.
    let stubborn = Scripted::new(vec![Ok(wrong), Ok(wrong), Ok(wrong)]);
    assert!(
        studio
            .create_film_with_model(&ctx(), &stubborn, "awan", 12.0)
            .await
            .is_err()
    );
    assert_eq!(
        studio.list(&Filter::default(), false).await.unwrap().len(),
        before + 2
    );
}

/// One chapter's answer: `shots` shots of `seconds` each, an arrow falling in every one
/// and the framing changing from shot to shot.
fn chapter_answer(shots: usize, seconds: f64) -> String {
    let shot = |index: usize| {
        let frame = ["medium", "wide", "close"][index % 3];
        serde_json::json!({
            "seconds": seconds, "caption": "IHSG turun 8 persen", "picture": "Panah turun.", "backdrop": "day",
            "scenery": ["hills"], "camera": { "frame": frame, "at": [0, 1.2, 0] },
            "cues": [
                { "cast": "panah", "from": { "at": [0, 4, 0], "scale": 1 }, "to": { "at": [0, 1, 0], "scale": 1 } },
                { "cast": "guru", "from": { "at": [-3, 0, 0], "scale": 1 }, "pose": "point", "motion": "nod" }
            ]
        })
    };
    serde_json::json!({ "shots": (0..shots).map(shot).collect::<Vec<_>>() }).to_string()
}

#[tokio::test]
async fn a_long_film_is_planned_cast_and_written_chapter_by_chapter() {
    let dir = temp_dir("long-film");
    let studio = open(&dir).await;
    studio.seed_starters(&ctx()).await.unwrap();
    let before = studio.list(&Filter::default(), false).await.unwrap().len();

    let chapter = |title: &str, seconds: f64| {
        serde_json::json!({ "title": title, "seconds": seconds, "summary": "Tentang hal itu.",
            "points": ["IHSG turun 8 persen pada 28 Januari 2026.", "Perdagangan dihentikan 30 menit."] })
    };
    let plan = |middle: f64| {
        serde_json::json!({ "title": "Rekap 2026", "logline": "Setahun dalam dua menit.",
            "chapters": [chapter("Pembuka", 40.0), chapter("Pasar saham", middle), chapter("Penutup", 40.0)] })
        .to_string()
    };
    // The first plan runs far too long; the second adds up to the 130 seconds asked for.
    let (long_plan, right_plan) = (plan(110.0), plan(50.0));
    let cast = serde_json::json!({ "cast": [
        { "id": "guru", "size": 2, "use": "guru", "role": "guide", "note": "pemandu" },
        { "id": "panah", "size": 1.5, "note": "angka naik atau turun", "recipe": { "type": "item", "name": "Panah turun",
            "model": { "palette": ["#C0392B"], "pieces": [{ "shape": "box", "size": [0.3, 1.0, 0.1], "at": [0, 0.5, 0] }] } } }
    ] })
    .to_string();
    // Chapter two first names someone who is not in the cast, and is sent back.
    let stray = chapter_answer(5, 10.0).replace("\"panah\"", "\"koin\"");
    let (opening, middle, closing) = (
        chapter_answer(4, 10.0),
        chapter_answer(5, 10.0),
        chapter_answer(4, 10.0),
    );
    let model = Scripted::new(vec![
        Ok(&long_plan),
        Ok(&right_plan),
        Ok(&cast),
        Ok(&opening),
        Ok(&stray),
        Ok(&middle),
        Ok(&closing),
    ]);

    let heard = std::sync::Mutex::new(Vec::new());
    let progress = |step: application::long_films::LongProgress| {
        heard
            .lock()
            .unwrap()
            .push((step.stage, step.done, step.total));
    };
    let notes = "- IHSG turun 8 persen pada 28 Januari 2026 (sumber: contoh)";
    let written = studio
        .create_long_film_with_model(&ctx(), &model, "rekap 2026", 130.0, notes, &progress)
        .await
        .unwrap();

    let stages: Vec<(&str, &str)> = written
        .calls
        .iter()
        .map(|call| (call.stage.as_str(), call.outcome))
        .collect();
    assert_eq!(
        stages,
        [
            ("plan", "rejected"),
            ("plan", "accepted"),
            ("cast", "accepted"),
            ("chapter 1", "accepted"),
            ("chapter 2", "rejected"),
            ("chapter 2", "accepted"),
            ("chapter 3", "accepted"),
        ]
    );
    assert_eq!(written.attempts, 7);
    let prompts = model.prompts.lock().unwrap().clone();
    assert!(prompts[0].contains("Use only the notes below") && prompts[0].contains(notes));
    assert!(prompts[1].contains("- chapters: film_length_off"));
    assert!(prompts[3].contains("panah — size 1.5 — subject (Panah turun)"));
    assert!(prompts[3].contains("guru — size 2 — guide (guru)"));
    assert!(prompts[5].contains("- shots.0.cues.0.cast: film_cast_unknown (koin)"));

    let film = written.saved.asset.film.as_ref().unwrap();
    assert_eq!(domain::film::duration(film), 130.0);
    assert_eq!(film.shots.len(), 13);
    assert_eq!(
        film.chapters
            .iter()
            .map(|c| (c.title.as_str(), c.shot))
            .collect::<Vec<_>>(),
        [("Pembuka", 0), ("Pasar saham", 4), ("Penutup", 9)]
    );
    assert!(film.cast.iter().all(|member| !member.asset_id.is_empty()));
    // The film and its one new cast member; the guide was already in the library.
    assert_eq!(
        studio.list(&Filter::default(), false).await.unwrap().len(),
        before + 2
    );
    let steps = heard.lock().unwrap().clone();
    assert_eq!(steps.first(), Some(&("plan", 0, 0)));
    assert!(steps.contains(&("chapters", 3, 3)));
    assert_eq!(steps.last(), Some(&("saving", 3, 3)));

    // Looked at as a viewer would: every shot shows the arrow and moves, so nothing is
    // flagged, and the guide is known as the presenter.
    let film_id = written.saved.asset.id.clone();
    let seen = studio.review_film(&film_id).await.unwrap();
    assert_eq!((seen.review.shots, seen.review.flagged), (13, 0));
    assert_eq!(seen.guides, ["guru"]);
    assert_eq!(
        seen.chapters
            .iter()
            .map(|c| (c.shot, c.shots))
            .collect::<Vec<_>>(),
        [(0, 4), (4, 5), (9, 4)]
    );

    // Chapter two is staged again. The stager brings a flame of its own, rewrites the
    // captions and the timing, and sends one shot with only the guide: the last is sent
    // back, the first two are undone by the studio.
    let restaged = |only_guide: bool| {
        let shot = |index: usize| {
            let subject = if only_guide && index == 2 {
                "guru"
            } else {
                "api"
            };
            let frame = ["wide", "close", "medium"][index % 3];
            serde_json::json!({
                "seconds": 3, "caption": "Pasar saham runtuh total hari ini", "backdrop": "dusk",
                "camera": { "frame": frame },
                "cues": [{ "cast": subject, "from": { "at": [0, 0, 0], "scale": 0 }, "to": { "at": [0, 0, 0], "scale": 1 } }]
            })
        };
        serde_json::json!({
            "cast": [{ "id": "api", "size": 1, "note": "kebakaran", "recipe": { "type": "item", "name": "Api",
                "model": { "palette": ["#E67E22"], "pieces": [{ "shape": "cone", "size": [0.5, 1.0, 0.5], "at": [0, 0.5, 0] }] } } }],
            "shots": (0..5).map(shot).collect::<Vec<_>>()
        })
        .to_string()
    };
    let (dull, fine) = (restaged(true), restaged(false));
    let stager = Scripted::new(vec![Ok(&dull), Ok(&fine)]);
    let staged = studio
        .restage_chapter(&ctx(), &stager, &film_id, 1)
        .await
        .unwrap();
    assert_eq!(staged.attempts, 2);
    assert_eq!(staged.calls[0].issues, ["film_shot_no_subject"]);
    let asked = stager.prompts.lock().unwrap()[0].clone();
    assert!(
        asked.contains("The chapter's 5 captions, in order")
            && asked.contains("1. (10 s) IHSG turun 8 persen")
    );
    assert!(asked.contains("guru — size 2 — guide (Guru)"));
    let after = staged.saved.asset.film.as_ref().unwrap();
    assert_eq!(after.shots.len(), 13);
    assert_eq!(domain::film::duration(after), 130.0);
    assert!(after.shots[4..9].iter().all(|shot| {
        shot.caption == "IHSG turun 8 persen" && shot.seconds == 10.0 && shot.backdrop == "dusk"
    }));
    assert_eq!(after.shots[4].transition, "fade");
    assert_eq!(after.shots[4].cues[0].cast, "c2-api");
    assert_eq!(after.shots[3].backdrop, "day");
    assert!(
        after
            .cast
            .iter()
            .any(|member| member.id == "c2-api" && !member.asset_id.is_empty())
    );
    assert!(
        after
            .cast
            .iter()
            .any(|member| member.id == "guru" && member.guide)
    );
    // Staging it once more replaces what the chapter brought instead of adding to it.
    let again = Scripted::new(vec![Ok(&fine)]);
    let twice = studio
        .restage_chapter(&ctx(), &again, &film_id, 1)
        .await
        .unwrap();
    let cast_ids = |saved: &application::Saved| {
        saved
            .asset
            .film
            .as_ref()
            .unwrap()
            .cast
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(cast_ids(&twice.saved), ["guru", "panah", "c2-api"]);
    assert!(
        studio
            .restage_chapter(&ctx(), &again, &film_id, 9)
            .await
            .is_err()
    );

    // Sentences cut across shots are put back together, word for word.
    let mut cut = twice.saved.asset.clone();
    {
        let film = cut.film.as_mut().unwrap();
        film.shots[0].caption = "28 Januari 2026:".into();
        film.shots[1].caption = "indeks turun 8 persen".into();
    }
    studio.update(&ctx(), &film_id, cut).await.unwrap();
    assert_eq!(
        studio.review_film(&film_id).await.unwrap().review.counts["fragment"],
        1
    );
    let (mended, changed) = studio.mend_film_captions(&ctx(), &film_id).await.unwrap();
    assert_eq!(changed, 2);
    let film = mended.asset.film.as_ref().unwrap();
    assert_eq!(
        film.shots[1].caption,
        "28 Januari 2026: indeks turun 8 persen"
    );
    assert_eq!(
        studio.review_film(&film_id).await.unwrap().review.flagged,
        0
    );
    let made = studio.list(&Filter::default(), false).await.unwrap().len();

    // A film that cannot be planned stores nothing, and a request out of range never starts.
    let stubborn = Scripted::new(vec![Ok(&long_plan), Ok(&long_plan), Ok(&long_plan)]);
    let quiet = |_: application::long_films::LongProgress| {};
    assert!(
        studio
            .create_long_film_with_model(&ctx(), &stubborn, "rekap", 130.0, "", &quiet)
            .await
            .is_err()
    );
    assert!(
        studio
            .create_long_film_with_model(&ctx(), &stubborn, "rekap", 30.0, "", &quiet)
            .await
            .is_err()
    );
    assert_eq!(
        studio.list(&Filter::default(), false).await.unwrap().len(),
        made
    );
}
