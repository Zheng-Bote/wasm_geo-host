//! Persistent store of the `kv` capability in `media.db` (ADR 0017).
//!
//! Entries are kept per plugin and per *generation*, a fingerprint of the component version and
//! the plugin settings: a plugin sees only its own entries of the current generation, so changed
//! settings or a new version never return stale results. The store never creates a database; it
//! works on a database that [`crate::Storage::init_schema`] has initialised.

use crate::storage::{open_connection, Access};
use flagme_sdk::{PluginError, PluginResult};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Longest key a plugin may use, in bytes.
pub const KV_MAX_KEY_BYTES: usize = 1024;
/// Longest value a plugin may store, in bytes.
pub const KV_MAX_VALUE_BYTES: usize = 8 * 1024 * 1024;

/// Generation of a plugin's entries: the first 16 hex digits of the SHA-256 over the component
/// version and the settings in key order.
pub fn generation(version: &str, settings: &HashMap<String, String>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(version.as_bytes());
    hasher.update([0u8]);
    for (key, value) in settings.iter().collect::<BTreeMap<_, _>>() {
        hasher.update(key.as_bytes());
        hasher.update(b"=");
        hasher.update(value.as_bytes());
        hasher.update(b"\n");
    }
    hasher
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{:02x}", b))
        .collect()
}

/// The `kv_store` table of one database.
#[derive(Clone, Debug)]
pub struct KvStore {
    db_path: String,
}

impl KvStore {
    pub fn new(db_path: impl Into<String>) -> Self {
        Self {
            db_path: db_path.into(),
        }
    }

    pub fn db_path(&self) -> &str {
        &self.db_path
    }

    /// Whether the database exists and has the `kv_store` table.
    pub fn is_available(&self) -> bool {
        if !Path::new(&self.db_path).exists() {
            return false;
        }
        open_connection(&self.db_path, Access::Read)
            .and_then(|conn| {
                conn.query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'kv_store'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
            })
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// Value of `key` for `plugin` if it was written in `generation`.
    pub fn get(
        &self,
        plugin: &str,
        generation: &str,
        key: &str,
    ) -> rusqlite::Result<Option<String>> {
        open_connection(&self.db_path, Access::Read)?
            .query_row(
                "SELECT value FROM kv_store WHERE plugin = ?1 AND key = ?2 AND generation = ?3",
                params![plugin, key, generation],
                |row| row.get(0),
            )
            .optional()
    }

    /// Stores `value` under `key` for `plugin` in `generation` (insert or replace), in one transaction.
    pub fn set(
        &self,
        plugin: &str,
        generation: &str,
        key: &str,
        value: &str,
    ) -> rusqlite::Result<()> {
        let mut conn = open_connection(&self.db_path, Access::ReadWrite)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO kv_store (plugin, generation, key, value, updated_at) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(plugin, key) DO UPDATE SET generation = excluded.generation, value = excluded.value, updated_at = excluded.updated_at",
            params![plugin, generation, key, value, chrono::Utc::now().to_rfc3339()],
        )?;
        tx.commit()
    }

    /// Deletes the entries of `plugin` from other generations; returns how many.
    pub fn prune(&self, plugin: &str, generation: &str) -> rusqlite::Result<usize> {
        open_connection(&self.db_path, Access::ReadWrite)?.execute(
            "DELETE FROM kv_store WHERE plugin = ?1 AND generation != ?2",
            params![plugin, generation],
        )
    }

    /// Deletes all entries, or those of one plugin; returns how many.
    pub fn clear(&self, plugin: Option<&str>) -> rusqlite::Result<usize> {
        let conn = open_connection(&self.db_path, Access::ReadWrite)?;
        match plugin {
            Some(p) => conn.execute("DELETE FROM kv_store WHERE plugin = ?1", [p]),
            None => conn.execute("DELETE FROM kv_store", []),
        }
    }
}

/// The view of one plugin on the store: its name and current generation, set by the host.
#[derive(Clone, Debug)]
pub struct KvScope {
    store: KvStore,
    plugin: String,
    generation: String,
}

impl KvScope {
    pub fn new(store: KvStore, plugin: impl Into<String>, generation: impl Into<String>) -> Self {
        Self {
            store,
            plugin: plugin.into(),
            generation: generation.into(),
        }
    }

    pub fn get(&self, key: &str) -> PluginResult<Option<String>> {
        check_key(key)?;
        self.store
            .get(&self.plugin, &self.generation, key)
            .map_err(|e| self.error(e))
    }

    pub fn set(&self, key: &str, value: &str) -> PluginResult<()> {
        check_key(key)?;
        if value.len() > KV_MAX_VALUE_BYTES {
            return Err(PluginError::Io(format!(
                "kv: value longer than {} bytes",
                KV_MAX_VALUE_BYTES
            )));
        }
        self.store
            .set(&self.plugin, &self.generation, key, value)
            .map_err(|e| self.error(e))
    }

    fn error(&self, e: rusqlite::Error) -> PluginError {
        let text = e.to_string();
        if text.contains("no such table") || text.contains("unable to open") {
            PluginError::Io(format!(
                "kv: store not initialised ({}): run a flagme-host command or Storage::init_schema first",
                self.store.db_path
            ))
        } else {
            PluginError::Io(format!("kv: {}", text))
        }
    }
}

fn check_key(key: &str) -> PluginResult<()> {
    if key.len() > KV_MAX_KEY_BYTES {
        return Err(PluginError::Io(format!(
            "kv: key longer than {} bytes",
            KV_MAX_KEY_BYTES
        )));
    }
    Ok(())
}
