---
feature: storage-rusqlite
status: archived
archive-after:
touches:
  - crates/host/src/**
  - crates/host/tests/**
  - crates/host/Cargo.toml
  - Cargo.lock
  - README.md
  - docs/deployment-guide.md
  - docs/build-instructions.md
  - docs/arc42.md
  - CHANGELOG.md
release: 0.9.0
---

# Tech Spec — SQLite im Host-Prozess mit rusqlite (`storage-rusqlite`)

Setzt das PRD `docs/prd/storage-rusqlite.md` um. Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern. Grundlage ist [ADR 0016](../../adr/0016-storage-rusqlite.md).

## Architektur

**`crates/host/Cargo.toml`**

- `rusqlite = { version = "0.43", features = ["bundled"] }`. `bundled` baut SQLite mit FTS5 (`-DSQLITE_ENABLE_FTS5`) und mit `SQLITE_DEFAULT_FOREIGN_KEYS=1`; die Verbindung schaltet die Fremdschlüssel deshalb ausdrücklich ab.
- Die Integrationstests nutzen dieselbe Abhängigkeit, um `media.db` zu prüfen; eine Dev-Abhängigkeit kommt nicht hinzu.

**`crates/host/src/storage.rs`**

- Konstanten: `BUSY_TIMEOUT_MS = 10_000` (bleibt), `PER_PHOTO_TABLES` und `PERSONS_FIXUP_SQL` bleiben unverändert.
- `enum Access { Read, Write }` und `fn open(&self, access: Access) -> rusqlite::Result<Connection>`:
  - `Read`: `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX`; `Write`: `SQLITE_OPEN_READ_WRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_NO_MUTEX`.
  - danach `busy_timeout(BUSY_TIMEOUT_MS)` und `PRAGMA foreign_keys = OFF`.
  - Der Journal-Modus wird nicht gesetzt (Standard `DELETE`, wie die CLI).
- `fn write_document(tx: &Transaction, doc: &UnifiedDocument) -> rusqlite::Result<()>` ersetzt `document_sql`.
  - Gleiche Anweisungen in gleicher Reihenfolge wie bisher, jede mit gebundenen Parametern über `tx.prepare_cached(…)` und `execute(params![…])`.
  - `Option`-Werte werden wie bisher als leerer Text bzw. `0` geschrieben, nicht als `NULL`. Ausnahmen wie bisher: `faces.embedding` und `faces.person_id` sind `NULL`, wenn sie fehlen. So bleiben die Zeilen gleich und `load_existing_from_disk` liest sie wie vorher.
  - Embeddings (`photo_embeddings.embedding`, `faces.embedding`) werden als `Vec<u8>` mit `f32::to_le_bytes` gebunden (BLOB, wie bisher `X'…'`).
- `save_document`: `open(Write)`, `transaction_with_behavior(Immediate)`, `write_document`, `commit`. Danach `cache_document_in_memory`. Fehler: `anyhow!("database update failed: {e}")`. Der Präfix bleibt, damit `watch` dieselbe Meldung zeigt.
- `replace_document`: wie bisher: `DELETE` in `photos` und in allen `PER_PHOTO_TABLES`, dann `write_document`, dann `PERSONS_FIXUP_SQL`, alles in einer Transaktion.
- `init_schema`: `open(Write)`, dann `execute_batch(include_str!(migration))`. Ein Fehler wird zurückgegeben: `anyhow!("cannot initialise database {path}: {e}")`. Danach `load_existing_from_disk`.
- `load_existing_from_disk`:
  - Gibt es die Datei nicht, kehrt die Funktion zurück (wie bisher).
  - Sonst liest sie mit `open(Read)` dieselben vier Abfragen über `query_map`.
  - Textspalten werden als `Option<String>` gelesen, ohne `trim`. `size_bytes` wird als `i64` gelesen, Koordinaten als `Option<f64>`.
  - Fehler werden je Abfrage mit `tracing::warn!` protokolliert.
- `document_id_for_sha256`: `open(Read)`, `query_row(… WHERE sha256 = ?1 LIMIT 1)` mit `.optional()`; Fehler wird zu `warn!` und `None`.
- `search`: `open(Read)`, `prepare("… WHERE photos_fts MATCH ?1 ORDER BY rank LIMIT 50")`. Ein Fehler (auch ein ungültiger FTS5-Ausdruck) wird zu `Err(anyhow!("FTS5 search failed: {e}"))`.
- `get_embedding`: `query_row(… WHERE photo_id = ?1)`, BLOB → `Vec<f32>` über `chunks_exact(4)`. Hat der BLOB keine durch 4 teilbare Länge, ist das Ergebnis `None`.
- `find_similar`: wie bisher, mit BLOBs statt Hex-Text.
- Entfernt: `sqlite3()`, `run_script`, `TRANSACTION_START`, `escape_sql`, `decode_hex_to_floats`; `use std::process`, `std::io::Write`.

**`crates/host/tests/common/mod.rs`**

- `pub fn sql(db: &Path, query: &str) -> String`: öffnet `db` mit `rusqlite` und führt eine oder mehrere Abfragen aus. Ausgabe wie die CLI im Standardmodus: Spalten mit `|`, Zeilen mit `\n`, `NULL` als leerer Text, Zahlen mit `to_string`.
- `pub fn sql_exec(db: &Path, sql: &str)`: führt Anweisungen ohne Ergebnis aus, etwa `CREATE TRIGGER` oder `DROP TRIGGER`.
- Die bestehenden Tests ersetzen ihre eigenen `sqlite3`-Helfer durch diese beiden; die erwarteten Werte bleiben.

## Schnittstellen

- **Rust-API von `Storage`:** Signaturen unverändert. Geändertes Verhalten:
  - `init_schema` gibt `Err` zurück, statt nur zu warnen.
  - Lesefehler werden protokolliert.
  - Werte kommen ohne `trim` zurück.
- **CLI von `flagme-host`:** unverändert. Kann die Datenbank nicht angelegt werden, endet jeder Befehl mit Exit-Code 1 und der Meldung aus `init_schema` (über `main`, `?`).
- **Fehlertexte:** `database update failed: <Meldung von SQLite>`. Bei einem Trigger mit `RAISE(ABORT, 'forced')` enthält die Meldung `forced`, wie bisher.

## Datenmodell

- Schema `migrations/20261125000000_init.sql` unverändert; keine neue Migration.
- Dateiformat und Journal-Modus unverändert; Fremdschlüssel bleiben aus.
- Zeileninhalte unverändert: gleiche Platzhalter für fehlende Werte (leerer Text, `0`), Embeddings als BLOB mit Little-Endian-`f32`.

## Umsetzung der Akzeptanzkriterien

Neue Testdatei `crates/host/tests/storage_rusqlite_test.rs`; Testdatei für AC-2: `crates/host/tests/fixtures/storage-0.8.0/` (`media.db` und `expected.json`, geschrieben mit 0.8.0, siehe deren README).

| AC   | Umsetzung                                           | Test                                                                                                                                                                                                                                                                                                                                                                                                                        |
| :--- | :-------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-1 | `storage.rs` ohne `Command`                         | `test_ac1_no_sqlite3_in_host_source` (Quelltext von `crates/host/src`); `test_ac1_commands_with_empty_path`: `process`, `watch --once`, `reprocess --all`, `search`, `similar` als Binary mit `PATH=""`, gegen eine neue und eine kopierte Datenbank aus der Testdatei                                                                                                                                                      |
| AC-2 | Lesepfade über `rusqlite`                           | `test_ac2_reads_v080_database`: Kopie der Testdatei; `document_ids`, `get_document` (JSON gleich), `search` (gleiche IDs; Rang auf 1e-9 gleich; Gleichstände nach ID sortiert verglichen), `find_similar`, `document_id_for_sha256`, `get_embedding`                                                                                                                                                                        |
| AC-3 | gebundene Parameter                                 | `test_ac3_special_values_round_trip`: Dokument mit `'`, `"`, `;`, Tab, Zeilenumbruch, Leerraum am Rand, `'); DROP TABLE photos; --` in Dateiname, OCR-Text, Tag. Neu geladene `Storage` liefert identische Werte; `sqlite_master` enthält alle Tabellen. `test_ac3_search_quote_is_error_or_result`: `search("it's")`, `search("'); DROP TABLE photos; --")` → `Ok` oder `Err`, danach alle Tabellen und Zeilen unverändert |
| AC-4 | Transaktion `Immediate`, Busy-Timeout               | bestehende `storage_concurrent_save_test` AC-1 bis AC-4 (portiert auf `common::sql`); `test_ac4_write_waits_for_lock`: zweite `rusqlite`-Verbindung hält `BEGIN EXCLUSIVE` 1,5 s, `save_document` wartet und gelingt; `test_ac4_trigger_failure_returns_sqlite_message`                                                                                                                                                     |
| AC-5 | `PRAGMA foreign_keys = OFF`                         | `test_ac5_save_keeps_rows_without_cascade`: Dokument mit Gesicht und OCR speichern, dann ohne `faces`/`ocr` erneut speichern → Zeilen in `faces` und `ocr_regions` bleiben; `replace_document` entfernt sie (mit eingeschalteten Fremdschlüsseln würde die Kaskade die Zeilen schon beim zweiten Speichern löschen)                                                                                                         |
| AC-6 | `init_schema` mit `Err`, `open(Read)` ohne `CREATE` | `test_ac6_init_schema_error`: Pfad unter einer Datei (`<datei>/media.db`) → `Err`; `flagme-host search x` mit solchem `database_path` → Exit-Code ≠ 0 und Meldung; `test_ac6_read_does_not_create_file`: `document_id_for_sha256`, `search`, `get_embedding` auf fehlender Datei → keine Datei angelegt                                                                                                                     |
| AC-7 | BLOB-Bindung                                        | `test_ac7_embedding_bit_exact`: 512 Werte einschließlich `-0.0`, `f32::MIN_POSITIVE`, `f32::MAX`, Subnormalen; `length(embedding)` = 2048; `get_embedding` bitgleich (`to_bits`)                                                                                                                                                                                                                                            |
| AC-8 | Tests ohne CLI                                      | `test_ac8_tests_do_not_start_sqlite3` (Quelltext von `crates/host/tests/*.rs`, ohne diese Prüfung selbst); `component_runtime_test` ohne `sqlite3`-Link                                                                                                                                                                                                                                                                     |
| AC-9 | Dokumentation                                       | `test_ac9_documentation`: README-Voraussetzungen, Deployment Guide (Laufzeitvoraussetzungen), arc42 (Risiko 2, technischer Kontext) nennen `sqlite3` nicht als Voraussetzung; CHANGELOG `[Unreleased]` nennt #98 und ADR 0016                                                                                                                                                                                               |

## Sicherheit

- **_Security_ 1–2:** Unberührt. SQLite ist keine Capability der Plugins; nur der Host greift auf `media.db` zu.
- **_Strikte Regeln_ 1:** Der Speicherpfad ist Rust. Der C-Code von SQLite ist eine Abhängigkeit, kein Projektcode (ADR 0016).
- **SQL-Injection:** Mit gebundenen Parametern gibt es keinen Weg mehr von Benutzerdaten (Dateinamen, EXIF, OCR-Text, Suchbegriffe) in die SQL-Syntax. FTS5-Suchausdrücke bleiben Ausdrücke von FTS5. Ein ungültiger Ausdruck ist ein Fehler, keine Änderung der Datenbank.
- **Lesende Verbindungen** öffnen nur lesend; eine Suche kann die Datenbank nicht verändern.

## Messwerte

Gemessen am 2026-11-30 (Release-Build, macOS arm64, Komponenten-Cache warm; Skript mit 20 Kopien von `apollo11-rot90.jpg` und der Testdatei `storage-0.8.0`):

| Messung                                                                       | `sqlite3`-CLI (0.8.0) | `rusqlite`        |
| :---------------------------------------------------------------------------- | :-------------------- | :---------------- |
| Größe `flagme-host`                                                           | 31,8 MB               | 33,7 MB (+1,9 MB) |
| `watch --once`, 20 Dateien, `metadata`+`timeline`, 4 Worker (Lauf 2 und 3)    | 0,155 s / 0,155 s     | 0,095 s / 0,109 s |
| 100 × `flagme-host search Schloss` (je ein Prozess, inklusive Start)          | 5,68 s                | 1,02 s            |
| Prototyp: 100 × Verbindung öffnen und `count(*)`, ohne Prozessstart des Hosts | 461 ms                | 21 ms             |

Der erste `watch`-Lauf ist in beiden Fällen langsamer (0,37–0,71 s), weil der Komponenten-Cache noch kalt ist.

## Offene Punkte

- Keine.
