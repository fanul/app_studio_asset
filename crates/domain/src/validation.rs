//! The quality gate. Errors block publish and export; warnings never do.

use crate::assets::{self, has_item_profile};
use crate::manifest::{Asset, AssetType, Source, Status, View};
use crate::media::{ALLOWED_MIME, MAX_MEDIA_BYTES};
use crate::{characters, items, relations};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

/// `code` is stable and doubles as the localization key (`issue.<code>`); `detail`
/// carries the offending value, never a pre-built sentence.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    pub severity: Severity,
    pub field: String,
    pub detail: String,
}

/// What validation needs to know about the rest of the library. The application layer
/// fills this in; the rules themselves stay free of storage.
#[derive(Default)]
pub struct Context {
    pub other_ids: BTreeSet<String>,
    pub other_slugs: BTreeSet<String>,
    /// Live (not deleted) assets this one refers to, by id.
    pub related: BTreeMap<String, Asset>,
    /// SHA-256 of every referenced media file that exists in storage.
    pub present_media: BTreeSet<String>,
}

pub fn blocks_release(issues: &[Issue]) -> bool {
    issues.iter().any(|issue| issue.severity == Severity::Error)
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.chars().enumerate().all(|(index, c)| match index {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

pub fn validate(asset: &Asset, context: &Context) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut report = |code: &'static str, severity: Severity, field: &str, detail: &str| {
        issues.push(Issue {
            code,
            severity,
            field: field.to_string(),
            detail: detail.to_string(),
        });
    };
    use Severity::{Error, Warning};

    if asset.name.trim().is_empty() {
        report("name_required", Error, "name", "");
    }
    if !is_uuid(&asset.id) {
        report("id_invalid", Error, "id", &asset.id);
    }
    if context.other_ids.contains(&asset.id) {
        report("id_duplicate", Error, "id", &asset.id);
    }
    if !assets::is_safe_slug(&asset.slug) {
        report("slug_invalid", Error, "slug", &asset.slug);
    }
    if context.other_slugs.contains(&asset.slug) {
        report("slug_duplicate", Error, "slug", &asset.slug);
    }

    if asset.tags.is_empty() {
        report("tags_required", Error, "tags", "");
    }
    for tag in &asset.tags {
        if assets::parse_system_tag(tag).is_err() {
            report("tag_invalid", Error, "tags", tag);
        }
    }
    for tag in &asset.free_tags {
        if assets::validate_free_tag(tag).is_err() {
            report("free_tag_invalid", Error, "free_tags", tag);
        }
    }

    for file in asset.media_files() {
        if !ALLOWED_MIME.contains(&file.mime.as_str()) {
            report("file_unsupported", Error, "files", &file.name);
        } else if file.size > MAX_MEDIA_BYTES {
            report("file_oversized", Error, "files", &file.name);
        } else if !context.present_media.contains(&file.sha256) {
            report("file_missing", Error, "files", &file.name);
        }
    }
    if asset.thumbnail.is_none() {
        report("thumbnail_missing", Warning, "thumbnail", "");
    }
    if asset.reference_images.is_empty() {
        report("references_missing", Warning, "reference_images", "");
    } else if matches!(asset.asset_type, AssetType::Character | AssetType::Item) {
        let missing: Vec<&str> = View::ALL
            .iter()
            .filter(|view| asset.reference(**view).is_none())
            .map(|view| view.as_str())
            .collect();
        if !missing.is_empty() {
            report(
                "turnaround_incomplete",
                Warning,
                "reference_images",
                &missing.join(", "),
            );
        }
    }

    if has_item_profile(asset.asset_type)
        && let Some(profile) = &asset.item
    {
        if profile.pivot.is_none() {
            report("item_pivot_missing", Error, "item.pivot", "");
        }
        if !items::has_anchor(profile) {
            report("item_anchor_missing", Error, "item.grip_anchors", "");
        }
    }

    if let Some(profile) = &asset.character {
        for attachment in &asset.attachments {
            let Some(item) = context.related.get(&attachment.item_asset_id) else {
                continue;
            };
            let Some(item_profile) = &item.item else {
                continue;
            };
            if characters::find_slot(profile, &attachment.slot).is_none() {
                report(
                    "attachment_slot_unknown",
                    Error,
                    "attachments",
                    &attachment.slot,
                );
            }
            if items::find_anchor(item_profile, &attachment.anchor).is_none() {
                report(
                    "attachment_anchor_unknown",
                    Error,
                    "attachments",
                    &attachment.anchor,
                );
            }
            if !relations::rig_compatible(profile, item_profile) {
                report("rig_incompatible", Error, "attachments", &item.name);
            }
            if !relations::pose_compatible(profile, item_profile) {
                report("pose_incompatible", Error, "attachments", &item.name);
            }
            if attachment.clipping {
                report("clipping", Warning, "attachments", &item.name);
            }
        }
    }

    for id in relations::referenced_ids(asset) {
        if !context.related.contains_key(&id) {
            report("dependency_unresolved", Error, "dependencies", &id);
        }
    }

    if asset.license.trim().is_empty() {
        report("license_missing", Error, "license", "");
    }
    if asset.status != Status::Approved {
        report(
            "status_not_approved",
            Warning,
            "status",
            asset.status.as_str(),
        );
    }
    if asset.source == Source::Generated {
        if asset
            .prompt_history
            .iter()
            .all(|record| record.prompt.trim().is_empty())
        {
            report("generated_prompt_missing", Error, "prompt_history", "");
        }
        if asset.seed.is_none() {
            report("generated_seed_missing", Error, "seed", "");
        }
    }

    if let Some(look) = asset
        .character
        .as_ref()
        .and_then(|profile| profile.look.as_ref())
    {
        for issue in crate::wardrobe::issues(look) {
            let severity = if issue.warning { Warning } else { Error };
            report(issue.code, severity, &issue.field, &issue.detail);
        }
    }

    if let Some(film) = &asset.film {
        for issue in crate::film::issues(film) {
            report(issue.code, Error, &issue.field, &issue.detail);
        }
    }
    if let Some(model) = &asset.model {
        for issue in crate::shapes::issues(model) {
            report(issue.code, Error, &issue.field, &issue.detail);
        }
    }

    let mut variant_ids = BTreeSet::new();
    for variant in &asset.variants {
        if variant.id.is_empty() || !variant_ids.insert(&variant.id) {
            report("variant_id_duplicate", Error, "variants", &variant.id);
        }
        if variant.name.is_empty() {
            report("variant_name_required", Error, "variants", &variant.id);
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::new_asset;
    use crate::manifest::{Anchor, PromptRecord, Vec2};

    const ID: &str = "00000000-0000-4000-8000-000000000001";

    fn codes(issues: &[Issue], severity: Severity) -> Vec<&'static str> {
        issues
            .iter()
            .filter(|issue| issue.severity == severity)
            .map(|issue| issue.code)
            .collect()
    }

    #[test]
    fn detects_item_without_anchor_and_asset_without_license() {
        let item = new_asset(ID.into(), AssetType::Item, "Crate", "now");
        let issues = validate(&item, &Context::default());
        let errors = codes(&issues, Severity::Error);
        assert!(errors.contains(&"item_anchor_missing"));
        assert!(errors.contains(&"item_pivot_missing"));
        assert!(errors.contains(&"license_missing"));
        assert!(blocks_release(&issues));
    }

    #[test]
    fn complete_item_passes_with_warnings_only() {
        let mut item = new_asset(ID.into(), AssetType::Item, "Crate", "now");
        item.license = "CC-BY-4.0".into();
        let profile = item.item.as_mut().unwrap();
        profile.pivot = Some(Vec2 { x: 0.5, y: 1.0 });
        profile.attachment_anchors.push(Anchor {
            id: "top".into(),
            ..Anchor::default()
        });
        let issues = validate(&item, &Context::default());
        assert_eq!(codes(&issues, Severity::Error), Vec::<&str>::new());
        assert!(codes(&issues, Severity::Warning).contains(&"status_not_approved"));
        assert!(!blocks_release(&issues));
    }

    #[test]
    fn catches_duplicates_bad_tags_and_missing_provenance() {
        let mut hero = new_asset(ID.into(), AssetType::Character, "Hero", "now");
        hero.license = "commercial".into();
        hero.source = Source::Generated;
        hero.tags.push("mood:dark".into());
        hero.style_guide_id = Some("missing-guide".into());
        let context = Context {
            other_slugs: BTreeSet::from(["hero".to_string()]),
            ..Context::default()
        };
        let errors = codes(&validate(&hero, &context), Severity::Error);
        for expected in [
            "slug_duplicate",
            "tag_invalid",
            "dependency_unresolved",
            "generated_prompt_missing",
            "generated_seed_missing",
        ] {
            assert!(
                errors.contains(&expected),
                "missing {expected} in {errors:?}"
            );
        }
        hero.seed = Some(7);
        hero.prompt_history.push(PromptRecord {
            prompt: "a hero".into(),
            ..PromptRecord::default()
        });
        let errors = codes(&validate(&hero, &context), Severity::Error);
        assert!(
            !errors.contains(&"generated_prompt_missing")
                && !errors.contains(&"generated_seed_missing")
        );
    }
}
