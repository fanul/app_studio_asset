-- Asset Studio schema v1. Manifests are stored whole as versioned JSON; the extra
-- columns exist only for lookups. Media bytes live on the filesystem, never here.

CREATE TABLE assets (
    id             TEXT PRIMARY KEY NOT NULL,
    slug           TEXT NOT NULL,
    type           TEXT NOT NULL,
    name           TEXT NOT NULL,
    status         TEXT NOT NULL,
    version        INTEGER NOT NULL,
    schema_version INTEGER NOT NULL,
    manifest_json  TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    deleted_at     TEXT
);
CREATE INDEX assets_slug ON assets (slug);

CREATE TABLE asset_snapshots (
    id            TEXT PRIMARY KEY NOT NULL,
    asset_id      TEXT NOT NULL,
    version       INTEGER NOT NULL,
    reason        TEXT NOT NULL,
    checksum      TEXT NOT NULL,
    created_at    TEXT NOT NULL,
    manifest_json TEXT NOT NULL
);
CREATE INDEX asset_snapshots_asset ON asset_snapshots (asset_id);

CREATE TABLE candidates (
    id             TEXT PRIMARY KEY NOT NULL,
    asset_id       TEXT,
    status         TEXT NOT NULL,
    created_at     TEXT NOT NULL,
    candidate_json TEXT NOT NULL
);
CREATE INDEX candidates_asset ON candidates (asset_id);

CREATE TABLE stages (
    id            TEXT PRIMARY KEY NOT NULL,
    name          TEXT NOT NULL,
    version       INTEGER NOT NULL,
    manifest_json TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    deleted_at    TEXT
);

CREATE TABLE audit_log (
    id             TEXT PRIMARY KEY NOT NULL,
    at             TEXT NOT NULL,
    correlation_id TEXT NOT NULL,
    action         TEXT NOT NULL,
    entity_type    TEXT NOT NULL,
    entity_id      TEXT NOT NULL,
    detail_json    TEXT NOT NULL
);
CREATE INDEX audit_log_entity ON audit_log (entity_type, entity_id);
