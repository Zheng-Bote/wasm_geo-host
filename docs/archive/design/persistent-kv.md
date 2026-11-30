---
feature: persistent-kv
status: archived
archive-after:
touches:
  - crates/host/src/**
  - crates/host/migrations/**
  - crates/host/tests/**
  - README.md
  - docs/deployment-guide.md
  - docs/plugin-development-guide.md
  - docs/security_de.md
  - docs/arc42.md
  - CHANGELOG.md
release: 0.9.0
---

# Tech Spec — Persistenter KV-Speicher in media.db (`persistent-kv`)

Setzt das PRD `docs/prd/persistent-kv.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern. Grundlage ist [ADR 0017](../../adr/0017-persistent-kv.md), aufbauend auf [ADR 0016](../../adr/0016-storage-rusqlite.md).

## Architektur

**`crates/host/migrations/20261130000000_kv_store.sql`**: `CREATE TABLE IF NOT EXISTS kv_store (…)` wie in ADR 0017, Punkt 1.

**`crates/host/src/storage.rs`**

- `init_schema` führt nach `20261125000000_init.sql` auch `20261130000000_kv_store.sql` aus, in derselben Verbindung.
- `Access` und das Öffnen einer Verbindung werden als `pub(crate) fn open_connection(path: &str, access: Access) -> rusqlite::Result<Connection>` herausgezogen, damit `kv.rs` dieselben Einstellungen nutzt (Busy-Timeout 10 s, Fremdschlüssel aus).
- Neu ist die Stufe `Access::ReadWrite`: `READ_WRITE` ohne `CREATE`, für den KV-Speicher. Der KV-Speicher legt nie eine Datenbank an.

**`crates/host/src/kv.rs`** (neu, `pub mod kv`)

- Konstanten `KV_MAX_KEY_BYTES = 1024` und `KV_MAX_VALUE_BYTES = 8 * 1024 * 1024`.
- `pub fn generation(version: &str, settings: &HashMap<String, String>) -> String`:
  - Grundlage ist SHA-256 über `version`, `\0` und je Setting in Schlüsselreihenfolge (`BTreeMap`) `key`, `=`, `value`, `\n`;
  - das Ergebnis sind die ersten 16 Hex-Zeichen.
- `#[derive(Clone)] pub struct KvStore { db_path: String }`:
  - `get(plugin, generation, key) -> rusqlite::Result<Option<String>>`: liest nur lesend, `SELECT value … WHERE plugin = ?1 AND key = ?2 AND generation = ?3`.
  - `set(plugin, generation, key, value) -> rusqlite::Result<()>`: öffnet mit `ReadWrite`, `BEGIN IMMEDIATE`, `INSERT … ON CONFLICT(plugin, key) DO UPDATE SET generation, value, updated_at`, Commit. `updated_at` ist UTC-RFC-3339.
  - `prune(plugin, generation) -> rusqlite::Result<usize>`: `DELETE … WHERE plugin = ?1 AND generation != ?2`.
  - `clear(plugin: Option<&str>) -> rusqlite::Result<usize>`.
  - `is_available() -> bool`: Die Datei existiert und hat die Tabelle `kv_store`.
- `#[derive(Clone)] pub struct KvScope { store: KvStore, plugin: String, generation: String }` mit `pub fn new(…)`. `get` und `set` prüfen die Grenzen und bilden Fehler auf `PluginError::Io` ab:
  - `kv: key longer than 1024 bytes`;
  - `kv: value longer than 8388608 bytes`;
  - `kv: <Meldung von SQLite>`; fehlt die Tabelle, lautet die Meldung `kv: store not initialised (<db>): run a flagme-host command or Storage::init_schema first`.

**`crates/host/src/capabilities.rs`**

- `CapabilityManager::new(plugin_name, granted, kv: Option<KvScope>)`. `None` heißt: kein Speicher; dann liefern `kv_get`/`kv_set` nach der Grant-Prüfung `Err(PluginError::Io("kv: no store configured"))`.
- Die Grant-Prüfung bleibt vorne: Ohne Grant gibt es `CapabilityDenied`, unabhängig vom Speicher.

**`crates/host/src/runtime.rs`**

- Das Feld `kv_store: Arc<RwLock<HashMap<…>>>` entfällt; neu sind `kv: KvStore` aus `config.database_path` und `generations: HashMap<String, String>` je geladenem Plugin (aus `version` und `cfg.settings`).
- `new`: Ist `kv.is_available()`, ruft es je geladenem Plugin `prune` auf und protokolliert die Anzahl (`debug`, bei > 0 `info`). Fehler beim Aufräumen sind Warnungen und brechen den Start nicht ab.
- `execute_plugin`: `CapabilityManager::new(name, grants, Some(KvScope::new(kv.clone(), name, generation)))`.

**`crates/host/src/component.rs`**: Der Lade-Aufruf (`"<load>"`) übergibt `None`.

**`crates/host/src/main.rs`**: neuer Zweig `kv`:

- `flagme-host kv clear [--plugin <NAME>] [--config <CONFIG>]`;
- lädt die Konfiguration und führt `Storage::init_schema` aus, damit Tabelle und Datei sicher da sind;
- gibt `Removed <n> KV entries` bzw. `Removed <n> KV entries of plugin '<name>'` aus;
- ein unbekannter Unterbefehl oder ein unbekanntes Argument ergibt die Usage auf stderr und Exit-Code `2`;
- die Usage-Zeile nennt `kv clear`.

## Schnittstellen

- **WIT und Plugins:** unverändert.
- **Rust-API:** `CapabilityManager::new` erwartet `Option<KvScope>` statt `Arc<RwLock<HashMap<String, String>>>`. Das ist ein Bruch für Bibliotheksnutzer und steht im CHANGELOG unter _Breaking_. Neu sind das Modul `kv` (`KvStore`, `KvScope`, `generation`) und `Storage::init_schema`, das jetzt auch `kv_store` anlegt.
- **CLI:** neuer Befehl `kv clear`.

## Datenmodell

- Tabelle `kv_store` mit dem Primärschlüssel `(plugin, key)`, dazu die Spalten `generation`, `value` und `updated_at`. Ein Schlüssel hat je Plugin nur eine Zeile: Eine neue Generation überschreibt beim nächsten `set`, alte Generationen löscht `prune`.
- Keine Fremdschlüssel; keine Änderung anderer Tabellen.

## Umsetzung der Akzeptanzkriterien

Neue Testdatei `crates/host/tests/persistent_kv_test.rs`. Die Prozess-Tests rufen das Host-Binary mit einer temporären `config.yaml` auf; die Komponenten kommen aus `common::components_dir()`.

| AC    | Umsetzung                     | Test                                                                                                                                                                                                                                                                                                                           |
| :---- | :---------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-1  | `KvStore::set`/`get`          | `test_ac1_value_survives_new_runtime`: `Storage::init_schema`, `PluginRuntime` A schreibt über `CapabilityManager` von `weather-enrich`, eine neue `PluginRuntime` B mit gleicher Konfiguration liest den Wert                                                                                                                 |
| AC-2  | Spalte `plugin`               | `test_ac2_plugins_are_separated`: `KvScope` für `a` und `b` mit gleichem Schlüssel, verschiedene Werte; `CapabilityManager` ohne Grant → `CapabilityDenied`                                                                                                                                                                    |
| AC-3  | `generation`, `prune`         | `test_ac3_new_settings_hide_old_entries`: Wert unter `weather-enrich` schreiben, Setting `coordinate_precision` ändern → neue Runtime liefert `None`, Zeile gelöscht; Eintrag von `duplicate` (unveränderte Settings) bleibt. `test_ac3_generation_depends_on_version_and_settings`                                            |
| AC-4  | Ende zu Ende über die Runtime | `test_ac4_weather_queried_once`: lokaler HTTP-Server (Open-Meteo-Antwort), zählt Anfragen; zwei getrennte `PluginRuntime`-Instanzen (wie zwei Prozesse: kein gemeinsamer Arbeitsspeicher) führen `weather-enrich` für dasselbe Dokument mit Ort und Aufnahmezeit aus → genau 1 Anfrage, beide Dokumente mit gleichem `weather` |
| AC-5  | Ende zu Ende                  | `test_ac5_duplicate_across_runs`: `process a.jpg`, dann `process b.jpg` (gleiche Bytes, anderer Name) in einem zweiten Prozess → `duplicate.duplicates` enthält die ID von `a`; nach Löschen von `media.db` meldet `process b.jpg` sie nicht                                                                                   |
| AC-6  | Transaktion, Busy-Timeout     | `test_ac6_watch_workers_keep_every_entry`: `watch --once`, 4 Worker, 20 verschiedene Dateien, Pipeline `metadata`, `duplicate`; 5 Runden; je Runde 20 Zeilen `sha256:%` von `duplicate`                                                                                                                                        |
| AC-7  | Grenzen in `KvScope`          | `test_ac7_limits`: Schlüssel 1025 Byte → Fehler mit `1024`; Wert 8 MiB + 1 → Fehler mit `8388608`, alter Wert bleibt; genau 8 MiB → gespeichert                                                                                                                                                                                |
| AC-8  | `main.rs`                     | `test_ac8_kv_clear`: Einträge zweier Plugins; `kv clear --plugin weather-enrich` → `Removed 1 KV entries of plugin 'weather-enrich'`; `kv clear` → `Removed 1 KV entries`; `kv clear --bogus` → Exit-Code 2                                                                                                                    |
| AC-9  | Migration in `init_schema`    | `test_ac9_v080_database_gets_kv_table`: Kopie der Testdatei `storage-0.8.0`, `init_schema` → `kv_store` vorhanden, Dokumente gleich `expected.json`                                                                                                                                                                            |
| AC-10 | Dokumentation                 | `test_ac10_documentation`                                                                                                                                                                                                                                                                                                      |

Bestehende Tests: `capability_io_test`, `http_client_test`, `http_client_env_test` übergeben `None`. `http_get_test` braucht einen Speicher und bekommt `KvScope` auf einer temporären, mit `init_schema` angelegten Datenbank.

## Sicherheit

- **_Security_ 1–2:** Der Grant `kv` bleibt Pflicht. Die Trennung nach Plugin setzt der Host durch; ein Plugin kann den Namensraum nicht wählen.
- **_Security_ 3:** Schlüssel und Wert sind begrenzt (1 KiB, 8 MiB), bevor die Datenbank berührt wird.
- **Daten:** Der Speicher enthält Wetter, Ortsnamen und Hashes zu Fotos, also nichts, was nicht auch in den Dokumenten steht. `docs/security_de.md` nennt das.
- Der KV-Speicher legt keine Datenbank an und schreibt nur in eine Datenbank, die der Host initialisiert hat.

## Offene Punkte

- Keine.
