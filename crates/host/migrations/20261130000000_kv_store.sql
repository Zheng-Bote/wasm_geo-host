-- Persistent store of the `kv` capability (ADR 0017): one row per plugin and key; `generation`
-- (component version + settings) decides whether an entry is still valid.
CREATE TABLE IF NOT EXISTS kv_store (
    plugin     TEXT NOT NULL,
    generation TEXT NOT NULL,
    key        TEXT NOT NULL,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (plugin, key)
);
