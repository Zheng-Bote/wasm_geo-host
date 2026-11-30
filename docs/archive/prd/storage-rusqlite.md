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

# PRD — SQLite im Host-Prozess mit rusqlite (`storage-rusqlite`)

## Problem

`Storage` startet für jeden Zugriff auf `media.db` das Systemprogramm `sqlite3` (Issue #98, arc42-Risiko 2). Daraus folgt:

- `sqlite3` muss installiert sein. Version und FTS5-Unterstützung hängen vom System ab.
- Werte werden als Text in SQL eingesetzt (`escape_sql`, 87 Stellen).
- Lesezugriffe zerlegen die Textausgabe an Tabulatoren und Zeilenumbrüchen und kürzen Leerraum, sodass solche Werte verändert zurückkommen.
- Lesefehler werden still zu leeren Ergebnissen, und `init_schema` meldet einen Fehlschlag nur als Warnung.
- Jeder Zugriff kostet einen Prozessstart.

## Ziel

`Storage` arbeitet im Host-Prozess mit `rusqlite` und mitgebautem SQLite ([ADR 0016](../../adr/0016-storage-rusqlite.md)). Damit gilt:

- `sqlite3` ist keine Laufzeitvoraussetzung mehr.
- Alle Werte gehen als gebundene Parameter in die Abfragen.
- Schema und Dateiformat bleiben gleich, ebenso das Verhalten bei mehreren Schreibern (#91).
- Fehler werden sichtbar.

## Nutzer

- **Betreiber:** Sie brauchen `sqlite3` nicht mehr; bestehende `media.db` laufen ohne Migration weiter.
- **Nutzer der Rust-API von `flagme-host`:** Die Methoden von `Storage` bleiben gleich. `init_schema` scheitert jetzt erkennbar.
- **Entwickler:** Die Tests laufen ohne die `sqlite3`-CLI.

## Umfang

- **Abhängigkeit:** `rusqlite` in `flagme-host` mit Feature `bundled`.
- **Verbindungen** (ADR 0016, Punkte 3 und 4):
  - eine Verbindung je Operation;
  - schreibend mit `READ_WRITE | CREATE`, lesend mit `READ_ONLY`;
  - jede Verbindung setzt `PRAGMA foreign_keys = OFF` und einen Busy-Timeout von 10 s; der Journal-Modus bleibt unverändert.
- **Schreiben:** `save_document` und `replace_document` laufen in einer Transaktion mit `BEGIN IMMEDIATE`. Alle Werte sind gebundene Parameter, Embeddings werden als BLOB gespeichert. Die Reihenfolge und der Inhalt der Anweisungen bleiben wie heute, einschließlich `PERSONS_FIXUP_SQL`.
- **Lesen:**
  - `load_existing_from_disk`, `get_document`, `document_id_for_sha256`, `search` (FTS5 mit gebundenem Suchbegriff), `get_embedding` und `find_similar` lesen über `rusqlite`;
  - die Spaltenwerte kommen ohne Zerlegen und ohne `trim`.
- **Fehler** (ADR 0016, Punkt 6):
  - `init_schema` gibt `Err` zurück, wenn die Datenbank nicht geöffnet oder das Schema nicht angelegt werden kann;
  - Lesezugriffe mit `Option`-Rückgabe protokollieren Fehler als Warnung.
- **Entfernt:** `sqlite3()`, `run_script`, `escape_sql`, `TRANSACTION_START` mit `.bail on`, `decode_hex_to_floats` in der heutigen Form.
- **Tests:**
  - Alle Tests, die `media.db` mit der CLI prüfen (`storage_concurrent_save_test`, `reprocess_test`, `fts_test`, `faces_storage_test`, `watch_debounce_test`), nutzen `rusqlite`.
  - `component_runtime_test` legt keinen `sqlite3`-Link mehr in seinen `PATH`.
  - Der Sperrtest aus #91 hält die Sperre mit einer zweiten `rusqlite`-Verbindung.
  - Die Kriterien-Kennungen bestehender Tests bleiben.
- **Dokumentation:**
  - README: Voraussetzungen ohne `sqlite3`; die Prüfabfrage für #91 ist als optionale CLI-Abfrage markiert.
  - Deployment Guide: Laufzeitvoraussetzungen, Hinweis zu den Sperren.
  - Build-Anleitung: C-Compiler für das mitgebaute SQLite.
  - arc42: Risiko 2, technischer Kontext, Bausteinsicht, Verteilung.
  - CHANGELOG.

## Nicht-Ziele

- Keine Änderung des Schemas und keine Migrationen; die Fremdschlüssel bleiben aus.
- Kein WAL-Modus und keine anderen Änderungen am Journal.
- Kein Verbindungs-Pool und keine dauerhaft offene Verbindung (ADR 0016, Variante 3B).
- Keine Änderung, wann `Storage` den Speicher-Cache neu von der Platte lädt (`load_existing_from_disk` bei jedem Fehltreffer, `list_documents`, `document_ids`).
- Kein persistenter KV-Speicher; das ist #99 und baut auf diesem Feature auf.
- `Deployments/Dockerfile` wird nicht angepasst (keine Docker-Images).

## Akzeptanzkriterien

- **AC-1** Der Host-Code startet `sqlite3` nicht mehr (`Command::new("sqlite3")` kommt in `crates/host/src` nicht vor). `process`, `watch --once`, `reprocess --all`, `search` und `similar` gelingen mit leerem `PATH`, gegen eine neue und gegen eine bestehende `media.db`.
- **AC-2** Eine `media.db`, die der Host aus 0.8.0 geschrieben hat (Testdatei im Repository), wird ohne Migration gelesen. `get_document` liefert für jedes Foto dasselbe JSON, `search` und `find_similar` liefern dieselben Treffer in derselben Reihenfolge wie vorher.
- **AC-3** Dateiname, OCR-Text und Tags mit `'`, `"`, `;`, Tabulator, Zeilenumbruch, Leerraum am Rand und SQL-Fragmenten (`'); DROP TABLE photos; --`) werden gespeichert und unverändert gelesen. Danach sind alle Tabellen noch da. Ein Suchbegriff mit `'` führt zu einem Fehler oder einem Ergebnis, nie zu einer veränderten Datenbank.
- **AC-4** Die Kriterien aus #91 gelten weiter. `watch --once` mit 4 Workern auf 20 Dateien speichert in 5 Wiederholungen jedes Dokument. Hält eine andere Verbindung die Schreibsperre kürzer als 10 s, wartet das Speichern und gelingt. Scheitert eine Anweisung (etwa durch einen Trigger, der abbricht), bleibt nichts vom Dokument gespeichert, und `save_document` liefert `Err` mit der Meldung von SQLite.
- **AC-5** Fremdschlüssel bleiben aus. Speichert man ein Dokument ein zweites Mal ohne `faces` und ohne `ocr`, bleiben die Zeilen der ersten Speicherung in `faces` und `ocr_regions` erhalten, wie mit der CLI (ADR 0014, „Speichern ergänzt nur“). `replace_document` entfernt sie.
- **AC-6** `init_schema` liefert `Err` für einen Pfad, der nicht geöffnet werden kann (etwa in einem Verzeichnis ohne Schreibrecht), und `flagme-host` beendet sich dann mit einer Fehlermeldung. Eine Leseabfrage auf eine nicht vorhandene Datenbank legt keine Datei an.
- **AC-7** Embeddings werden als BLOB von 4 × Dimension Bytes gespeichert. `get_embedding` liefert dieselben `f32`-Werte zurück, bitgenau.
- **AC-8** Die Tests unter `crates/host/tests` starten `sqlite3` nicht mehr (`Command::new("sqlite3")` kommt dort nicht vor). `make test` gelingt auf einem System ohne `sqlite3`.
- **AC-9** README, Deployment Guide, Build-Anleitung, arc42 und CHANGELOG nennen `sqlite3` nicht mehr als Laufzeitvoraussetzung. Die CLI erscheint nur noch als optionales Werkzeug für Abfragen von Hand.
