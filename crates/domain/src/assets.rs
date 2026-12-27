//! Asset rules shared by every asset type: tags, slugs, capabilities, search and the
//! normalization every write passes through.

use crate::manifest::{Asset, AssetType, PROTECTED_KEYS, SCHEMA_VERSION, Status};
use crate::{characters, items};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Namespaces reserved for system tags. Anything else is a free tag.
pub const SYSTEM_NAMESPACES: [&str; 12] = [
    "type",
    "profession",
    "slot",
    "pose",
    "expression",
    "style",
    "material",
    "color",
    "rig",
    "license",
    "status",
    "source",
];

/// Search aliases (Indonesian and common synonyms) mapped to canonical tags. Aliases
/// only widen search and autocomplete; stored ids and tags stay canonical.
pub const ALIASES: [(&str, &str); 36] = [
    ("karakter", "type:character"),
    ("tokoh", "type:character"),
    ("barang", "type:item"),
    ("benda", "type:item"),
    ("prop", "type:item"),
    ("pakaian", "type:outfit"),
    ("baju", "type:outfit"),
    ("aksesori", "type:accessory"),
    ("animasi", "type:animation"),
    ("efek", "type:effect"),
    ("lingkungan", "type:environment"),
    ("medis", "profession:medical"),
    ("dokter", "profession:medical"),
    ("medic", "profession:medical"),
    ("merah", "color:red"),
    ("biru", "color:blue"),
    ("hijau", "color:green"),
    ("kuning", "color:yellow"),
    ("hitam", "color:black"),
    ("putih", "color:white"),
    ("logam", "material:metal"),
    ("besi", "material:metal"),
    ("kayu", "material:wood"),
    ("kain", "material:fabric"),
    ("kaca", "material:glass"),
    ("tangan-kanan", "slot:right-hand"),
    ("tangan-kiri", "slot:left-hand"),
    ("kepala", "slot:head"),
    ("memegang", "pose:holding"),
    ("senang", "expression:happy"),
    ("bahagia", "expression:happy"),
    ("sedih", "expression:sad"),
    ("marah", "expression:angry"),
    ("piksel", "style:pixel"),
    ("disetujui", "status:approved"),
    ("komersial", "license:commercial"),
];

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum TagError {
    #[error("tag is empty")]
    Empty,
    #[error("tag `{0}` needs the form namespace:value")]
    MissingNamespace(String),
    #[error("`{0}` is not a system namespace")]
    UnknownNamespace(String),
    #[error("tag `{0}` may only use a-z, 0-9, `-` and `.`")]
    InvalidCharacters(String),
}

pub fn normalize_tag(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

fn is_tag_word(word: &str) -> bool {
    let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    !word.is_empty() && word.len() <= 48 && word.chars().all(valid) && !word.starts_with('-')
}

/// Parses a system tag into `(namespace, value)`.
pub fn parse_system_tag(tag: &str) -> Result<(&str, &str), TagError> {
    if tag.is_empty() {
        return Err(TagError::Empty);
    }
    let (namespace, value) = tag
        .split_once(':')
        .ok_or_else(|| TagError::MissingNamespace(tag.to_string()))?;
    if !SYSTEM_NAMESPACES.contains(&namespace) {
        return Err(TagError::UnknownNamespace(namespace.to_string()));
    }
    if !is_tag_word(value) {
        return Err(TagError::InvalidCharacters(tag.to_string()));
    }
    Ok((namespace, value))
}

/// Free tags are plain words: no namespace separator, so they can never shadow a system tag.
pub fn validate_free_tag(tag: &str) -> Result<(), TagError> {
    if tag.is_empty() {
        return Err(TagError::Empty);
    }
    if tag.contains(':') || tag.chars().count() > 48 || tag.chars().any(char::is_control) {
        return Err(TagError::InvalidCharacters(tag.to_string()));
    }
    Ok(())
}

pub fn resolve_alias(token: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == token)
        .map(|(_, tag)| *tag)
}

const RESERVED_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Slugs double as directory and crate names, so they must be safe on Windows, Linux,
/// macOS, Steam and mobile file systems: lowercase ASCII, digits and single hyphens.
pub fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 48
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && slug.starts_with(|c: char| c.is_ascii_lowercase())
        && !slug.ends_with('-')
        && !slug.contains("--")
        && !RESERVED_NAMES.contains(&slug)
}

pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug: String = slug.trim_end_matches('-').chars().take(40).collect();
    slug = slug.trim_end_matches('-').to_string();
    if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
        slug = format!("asset-{slug}").trim_end_matches('-').to_string();
    }
    if RESERVED_NAMES.contains(&slug.as_str()) {
        slug.push_str("-asset");
    }
    slug
}

/// Editor panels an asset type supports. The UI shows only the relevant ones; there is
/// one shared editor, not one editor per type.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Body,
    Face,
    Outfit,
    Accessory,
    Poses,
    SourceFiles,
    Material,
    Anchors,
    States,
    Variants,
}

pub fn capabilities(asset_type: AssetType) -> &'static [Capability] {
    use Capability::*;
    match asset_type {
        AssetType::Character => &[Body, Face, Outfit, Accessory, Poses, Variants],
        AssetType::Item => &[SourceFiles, Material, Anchors, States, Variants],
        AssetType::Outfit | AssetType::Accessory => &[SourceFiles, Material, Anchors, Variants],
        AssetType::Pose | AssetType::Animation => &[SourceFiles, Poses],
        AssetType::Effect | AssetType::Environment => &[SourceFiles, Variants],
    }
}

pub fn has_item_profile(asset_type: AssetType) -> bool {
    matches!(
        asset_type,
        AssetType::Item | AssetType::Outfit | AssetType::Accessory
    )
}

/// A new draft asset with the profile its type needs.
pub fn new_asset(id: String, asset_type: AssetType, name: &str, now: &str) -> Asset {
    let mut asset = Asset {
        schema_version: SCHEMA_VERSION,
        id,
        slug: slugify(name),
        asset_type,
        name: name.trim().to_string(),
        created_at: now.to_string(),
        updated_at: now.to_string(),
        ..Asset::default()
    };
    normalize(&mut asset);
    asset
}

/// Brings a manifest into canonical form. Every write path calls this, so the rules
/// here hold no matter which panel, importer or generator produced the manifest.
pub fn normalize(asset: &mut Asset) {
    asset.schema_version = SCHEMA_VERSION;
    asset.name = asset.name.trim().to_string();
    asset.slug = normalize_tag(&asset.slug);
    asset.license = asset.license.trim().to_string();

    if asset.asset_type == AssetType::Character {
        let profile = asset
            .character
            .get_or_insert_with(characters::default_profile);
        // Characters saved before the figure existed get the default one on their next write.
        crate::wardrobe::normalize(
            profile
                .look
                .get_or_insert_with(crate::wardrobe::default_look),
        );
        asset.item = None;
    } else if has_item_profile(asset.asset_type) {
        asset.item.get_or_insert_with(items::default_profile);
        asset.character = None;
    }

    if asset.asset_type == AssetType::Character {
        asset.model = None;
    } else if let Some(model) = &mut asset.model {
        crate::shapes::normalize(model);
    }

    sync_system_tags(asset);
    asset.free_tags = clean_list(asset.free_tags.iter().map(|tag| tag.trim().to_string()));
    asset.locks = clean_list(asset.locks.iter().map(|lock| normalize_tag(lock)));

    let parent = serde_json::to_value(&*asset).unwrap_or(Value::Null);
    for variant in &mut asset.variants {
        variant.parent_asset_id = asset.id.clone();
        variant.name = variant.name.trim().to_string();
        minimize_overrides(&mut variant.overrides, &parent);
    }
}

fn clean_list(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut list: Vec<String> = values.filter(|value| !value.is_empty()).collect();
    list.sort();
    list.dedup();
    list
}

/// `type:`, `status:` and `source:` always mirror the manifest fields.
fn sync_system_tags(asset: &mut Asset) {
    let derived = ["type:", "status:", "source:"];
    let mut tags: Vec<String> = asset
        .tags
        .iter()
        .map(|tag| normalize_tag(tag))
        .filter(|tag| !derived.iter().any(|prefix| tag.starts_with(prefix)))
        .collect();
    tags.push(format!("type:{}", asset.asset_type.as_str()));
    tags.push(format!("status:{}", asset.status.as_str()));
    tags.push(format!("source:{}", asset.source.as_str()));
    asset.tags = clean_list(tags.into_iter());
}

/// Keeps a variant a true delta: drops protected keys and everything equal to the parent.
fn minimize_overrides(overrides: &mut Value, parent: &Value) {
    if let Value::Object(fields) = overrides {
        fields.retain(|key, _| !PROTECTED_KEYS.contains(&key.as_str()));
        prune_equal(overrides, parent);
    } else {
        *overrides = Value::Object(serde_json::Map::new());
    }
}

/// Returns true when `patch` adds nothing over `base`.
fn prune_equal(patch: &mut Value, base: &Value) -> bool {
    if patch == base {
        return true;
    }
    if let (Value::Object(fields), Value::Object(base_fields)) = (&mut *patch, base) {
        fields
            .retain(|key, value| !prune_equal(value, base_fields.get(key).unwrap_or(&Value::Null)));
        return fields.is_empty();
    }
    false
}

/// Library tabs.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    #[default]
    All,
    Saved,
    Templates,
    Variants,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Filter {
    pub q: String,
    #[serde(rename = "type")]
    pub asset_type: Option<AssetType>,
    pub status: Option<Status>,
    pub style: String,
    pub license: String,
    /// Compatibility filter: a rig id.
    pub rig: String,
    pub tab: Tab,
}

fn has_tag(asset: &Asset, tag: &str) -> bool {
    asset.tags.iter().any(|known| known == tag)
}

fn rigs(asset: &Asset) -> Vec<&str> {
    let mut rigs: Vec<&str> = asset
        .compatibility
        .rigs
        .iter()
        .map(String::as_str)
        .collect();
    if let Some(profile) = &asset.character {
        rigs.push(&profile.rig);
    }
    if let Some(profile) = &asset.item {
        rigs.extend(profile.compatible_rigs.iter().map(String::as_str));
    }
    rigs
}

/// Every whitespace-separated token must match the name, slug, a tag, or an alias.
pub fn matches_query(asset: &Asset, query: &str) -> bool {
    let name = asset.name.to_lowercase();
    query.to_lowercase().split_whitespace().all(|token| {
        name.contains(token)
            || asset.slug.contains(token)
            || asset.tags.iter().any(|tag| tag.contains(token))
            || asset
                .free_tags
                .iter()
                .any(|tag| tag.to_lowercase().contains(token))
            || resolve_alias(token).is_some_and(|tag| has_tag(asset, tag))
    })
}

pub fn matches_filter(asset: &Asset, filter: &Filter) -> bool {
    let tab = match filter.tab {
        Tab::All => true,
        Tab::Saved => asset.version > 0 && !asset.template,
        Tab::Templates => asset.template,
        Tab::Variants => !asset.variants.is_empty(),
    };
    tab && filter
        .asset_type
        .is_none_or(|wanted| asset.asset_type == wanted)
        && filter.status.is_none_or(|wanted| asset.status == wanted)
        && (filter.style.is_empty()
            || has_tag(asset, &format!("style:{}", normalize_tag(&filter.style))))
        && (filter.license.is_empty() || asset.license.eq_ignore_ascii_case(filter.license.trim()))
        && (filter.rig.is_empty() || rigs(asset).contains(&filter.rig.trim()))
        && matches_query(asset, &filter.q)
}

/// Autocomplete: known tags, namespaces and aliases matching a partial input.
pub fn suggest_tags(known_tags: &[String], partial: &str) -> Vec<String> {
    let partial = normalize_tag(partial);
    let mut suggestions: Vec<String> = known_tags
        .iter()
        .filter(|tag| tag.contains(&partial))
        .cloned()
        .collect();
    suggestions.extend(
        SYSTEM_NAMESPACES
            .iter()
            .filter(|namespace| namespace.starts_with(&partial))
            .map(|ns| format!("{ns}:")),
    );
    suggestions.extend(
        ALIASES
            .iter()
            .filter(|(alias, _)| !partial.is_empty() && alias.starts_with(&partial))
            .map(|(_, tag)| tag.to_string()),
    );
    suggestions.sort();
    suggestions.dedup();
    suggestions.truncate(20);
    suggestions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Variant;
    use serde_json::json;

    fn asset(asset_type: AssetType, name: &str) -> Asset {
        new_asset(
            "00000000-0000-4000-8000-000000000001".into(),
            asset_type,
            name,
            "2026-01-01T00:00:00Z",
        )
    }

    #[test]
    fn validates_namespaces() {
        assert_eq!(
            parse_system_tag("slot:right-hand"),
            Ok(("slot", "right-hand"))
        );
        assert_eq!(
            parse_system_tag("rig:humanoid-v1"),
            Ok(("rig", "humanoid-v1"))
        );
        assert_eq!(
            parse_system_tag("mood:dark"),
            Err(TagError::UnknownNamespace("mood".into()))
        );
        assert!(matches!(
            parse_system_tag("plain"),
            Err(TagError::MissingNamespace(_))
        ));
        assert!(matches!(
            parse_system_tag("color:Red!"),
            Err(TagError::InvalidCharacters(_))
        ));
        assert!(validate_free_tag("boss fight").is_ok());
        assert!(validate_free_tag("type:item").is_err());
    }

    #[test]
    fn slugs_are_safe_everywhere() {
        assert_eq!(slugify("  Dr. Ayu / Médic #2 "), "dr-ayu-m-dic-2");
        assert_eq!(slugify("CON"), "con-asset");
        assert_eq!(slugify("9 lives"), "asset-9-lives");
        assert!(is_safe_slug(&slugify("Kotak Kayu")));
        assert!(!is_safe_slug("../etc"));
        assert!(!is_safe_slug("aux"));
    }

    #[test]
    fn system_tags_follow_fields_and_free_tags_stay_apart() {
        let mut medic = asset(AssetType::Character, "Medic");
        medic.tags.push("Profession:Medical".into());
        medic.tags.push("status:approved".into()); // stale: the field says draft
        medic.free_tags.push("boss fight".into());
        normalize(&mut medic);
        assert!(has_tag(&medic, "type:character"));
        assert!(has_tag(&medic, "status:draft"));
        assert!(!has_tag(&medic, "status:approved"));
        assert!(has_tag(&medic, "profession:medical"));
        assert_eq!(medic.free_tags, vec!["boss fight"]);
        assert!(medic.character.is_some() && medic.item.is_none());
    }

    #[test]
    fn search_uses_name_tags_and_cross_language_aliases() {
        let mut medic = asset(AssetType::Character, "Field Medic");
        medic.tags.push("profession:medical".into());
        normalize(&mut medic);
        assert!(matches_query(&medic, "field"));
        assert!(matches_query(&medic, "profession:medical"));
        assert!(matches_query(&medic, "medis karakter"));
        assert!(!matches_query(&medic, "barang"));
        let filter = Filter {
            asset_type: Some(AssetType::Item),
            ..Filter::default()
        };
        assert!(!matches_filter(&medic, &filter));
        assert!(matches_filter(
            &medic,
            &Filter {
                rig: "humanoid-v1".into(),
                ..Filter::default()
            }
        ));
    }

    #[test]
    fn variant_keeps_only_its_delta() {
        let mut sword = asset(AssetType::Item, "Sword");
        sword.palette = vec!["#aaaaaa".into()];
        sword.variants.push(Variant {
            id: "v1".into(),
            name: "Rusty".into(),
            overrides: json!({
                "id": "hijack",
                "name": "Sword",
                "palette": ["#884422"],
                "item": { "material": "rusted iron", "category": sword.item.as_ref().unwrap().category },
            }),
            ..Variant::default()
        });
        normalize(&mut sword);
        let overrides = &sword.variants[0].overrides;
        assert_eq!(
            overrides,
            &json!({ "palette": ["#884422"], "item": { "material": "rusted iron" } })
        );
        let resolved = sword.resolve_variant("v1").unwrap();
        assert_eq!(resolved.id, sword.id);
        assert_eq!(resolved.palette, vec!["#884422"]);
        assert_eq!(resolved.item.unwrap().material, "rusted iron");
    }
}
