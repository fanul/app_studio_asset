//! Snapshots, checksums and manifest diffs.

use crate::manifest::Asset;
use crate::media::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotReason {
    /// An explicit save or publish: a new version.
    #[default]
    Save,
    PreGenerate,
    PreRandomize,
    PreDelete,
    PreRestore,
    PreImport,
}

/// A point-in-time copy of a manifest. Snapshots are append-only.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Snapshot {
    pub id: String,
    pub asset_id: String,
    pub version: u32,
    pub reason: SnapshotReason,
    pub checksum: String,
    pub created_at: String,
    pub manifest: Asset,
}

/// The canonical serialized form: pretty JSON in struct field order, trailing newline.
/// Same manifest in, same bytes out.
pub fn canonical_json<T: Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("manifest types serialize to JSON");
    text.push('\n');
    text
}

pub fn checksum(asset: &Asset) -> String {
    sha256_hex(canonical_json(asset).as_bytes())
}

pub fn snapshot(id: String, asset: &Asset, reason: SnapshotReason, now: &str) -> Snapshot {
    Snapshot {
        id,
        asset_id: asset.id.clone(),
        version: asset.version,
        reason,
        checksum: checksum(asset),
        created_at: now.to_string(),
        manifest: asset.clone(),
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Change {
    /// JSON pointer into the manifest.
    pub path: String,
    pub before: Value,
    pub after: Value,
}

/// Field-level difference between two manifests.
pub fn diff(before: &Asset, after: &Asset) -> Vec<Change> {
    let mut changes = Vec::new();
    let before = serde_json::to_value(before).unwrap_or(Value::Null);
    let after = serde_json::to_value(after).unwrap_or(Value::Null);
    diff_values("", &before, &after, &mut changes);
    changes
}

fn diff_values(path: &str, before: &Value, after: &Value, changes: &mut Vec<Change>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(old), Value::Object(new)) => {
            let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let child = format!("{path}/{key}");
                diff_values(
                    &child,
                    old.get(key).unwrap_or(&Value::Null),
                    new.get(key).unwrap_or(&Value::Null),
                    changes,
                );
            }
        }
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            for (index, (old_item, new_item)) in old.iter().zip(new).enumerate() {
                diff_values(&format!("{path}/{index}"), old_item, new_item, changes);
            }
        }
        _ => changes.push(Change {
            path: path.to_string(),
            before: before.clone(),
            after: after.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::new_asset;
    use crate::manifest::AssetType;
    use serde_json::json;

    #[test]
    fn diff_reports_field_level_changes() {
        let before = new_asset("id".into(), AssetType::Item, "Crate", "now");
        let mut after = before.clone();
        after.name = "Big Crate".into();
        after.palette.push("#aa5500".into());
        after.item.as_mut().unwrap().dimensions.width = 2.0;
        let changes = diff(&before, &after);
        let paths: Vec<&str> = changes.iter().map(|change| change.path.as_str()).collect();
        assert_eq!(paths, vec!["/item/dimensions/width", "/name", "/palette"]);
        assert_eq!(changes[1].before, json!("Crate"));
        assert_eq!(changes[1].after, json!("Big Crate"));
        assert!(diff(&before, &before).is_empty());
    }

    #[test]
    fn checksum_is_stable_and_content_sensitive() {
        let asset = new_asset("id".into(), AssetType::Item, "Crate", "now");
        assert_eq!(checksum(&asset), checksum(&asset.clone()));
        let mut changed = asset.clone();
        changed.license = "MIT".into();
        assert_ne!(checksum(&asset), checksum(&changed));
    }
}
