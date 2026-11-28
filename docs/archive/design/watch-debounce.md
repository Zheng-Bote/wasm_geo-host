---
feature: watch-debounce
status: archived
archive-after:
touches:
  - crates/host/src/watcher.rs
  - crates/host/src/main.rs
  - crates/host/src/config.rs
  - crates/host/tests/**
  - config*.yaml
  - README.md
  - CHANGELOG.md
  - docs/deployment-guide.md
release: 0.6.0
---

# Tech Spec — watch wartet, bis eine Datei fertig geschrieben ist (`watch-debounce`)

Setzt das PRD `docs/prd/watch-debounce.md` um (Issue #84). Die Verfassung hat Vorrang; diese Tech Spec darf sie präzisieren, nie lockern. Es gibt keine neue Regel und deshalb kein ADR.

## Architektur

```
notify-Callback ──(Pfad)──▶ std::sync::mpsc ──▶ Entpreller (tokio-Task, Takt min(settle/4, 250 ms))
                                                 HashMap<PathBuf, Pending { last_event, size, mtime }>
                                                 ruhig ≥ settle und (size, mtime) unverändert ──▶ Job { path, initial: false } ──▶ Worker
```

**`crates/host/src/watcher.rs`**

- **`WatcherConfig.settle: Duration`** mit Standard `Duration::from_millis(2000)`; `main` setzt den Wert aus der Kommandozeile bzw. `config.watch.settle_ms`.
- **notify-Callback:**
  - Für `Create(_)` und `Modify(_)` sendet er den Pfad (Filter wie bisher: Zielordner, `is_supported_media_file`) an einen `std::sync::mpsc::Sender<PathBuf>`, nicht mehr direkt als `Job`.
  - Für `Remove(_)` sendet er den Pfad ebenfalls; der Entpreller sieht dann beim Prüfen, dass die Datei fehlt.
- **`fn debounce(raw: Receiver<PathBuf>, jobs: mpsc::Sender<Job>, settle, running)`** ist ein eigener `tokio`-Task; den Empfang erledigt `try_recv` in jedem Takt.
  - **Neues Ereignis:** `pending.entry(path)` setzt `last_event = now` und liest `(len, modified)` aus `fs::metadata`. Fehlt die Datei, entfällt der Eintrag.
  - **Im Takt**, für jeden Eintrag mit `now - last_event >= settle`:
    - `fs::metadata` fehlt: Eintrag entfernen, `tracing::debug!("vanished before settling")`;
    - `(len, modified)` hat sich geändert: neue Werte merken, `last_event = now`, weiter warten;
    - `len == 0`: Eintrag entfernen, `tracing::info!("Ignoring empty file")`;
    - sonst: Eintrag entfernen und `Job { path, initial: false }` senden.
  - Der Task endet, wenn `running` falsch wird oder der Job-Kanal geschlossen ist.
- **`run`** startet den Entpreller nur ohne `once`. Erster Scan, Worker, `report_result` und die Zusammenfassung bleiben unverändert.

**`crates/host/src/config.rs`**

- `AppConfig.watch: WatchSettings` mit `#[serde(default)]`, `WatchSettings { settle_ms: u64 }`, Standard `DEFAULT_SETTLE_MS = 2000`, Bereich `SETTLE_MS_RANGE = 100..=600_000`.
- **YAML-Parser:** neuer Abschnitt `Section::Watch` für `watch:`, darin `settle_ms`. Ist der Wert nicht lesbar oder außerhalb des Bereichs, gibt es `tracing::warn!("watch.settle_ms must be an integer between 100 and 600000; using 2000")`, und der Standard bleibt.
- **JSON** (`serde`): Ein Wert außerhalb des Bereichs wird nach dem Laden ebenso mit Warnung auf den Standard gesetzt; die Prüfung liegt in `load_from_str`, gemeinsam für beide Formate.

**`crates/host/src/main.rs`**

- **`--settle-ms <N>`:**
  - fehlt die Option, gilt `config.watch.settle_ms`;
  - ist der Wert nicht lesbar oder liegt er außerhalb von 100–600000, steht auf stderr `watch: --settle-ms must be an integer between 100 and 600000 (got '<v>')` und der Exit-Code ist 2.
- **Usage:** `… [--copy] [--once] [--settle-ms <MS>]`.
- `WatcherConfig { …, settle }`.

**Tests**

- `common::WatchDaemon` (aus `watch_summary_test.rs` nach `common` verschoben): startet `watch` als Prozess und liest stdout zeilenweise; `wait_for(pred)` und neu `collect_for(duration)`. `watch_summary_test.rs` nutzt den Helfer aus `common`.

## Schnittstellen

- **CLI:** `flagme-host watch <DIR> … [--settle-ms <MS>]`, Bereich 100–600000, mit Vorrang vor der Konfiguration.
- **Konfiguration:** `watch.settle_ms` (Standard 2000). Die Profile setzen 2000, `config_2cores_4GB.yaml` 5000.
- **Rust-API:** `WatcherConfig` hat das neue Feld `settle: Duration`.
- **Ausgabe:** unverändert. Ohne Ereignis-Flut gibt es eine Zeile je fertig geschriebener Datei.

## Datenmodell

Keine Änderung.

## Umsetzung der Akzeptanzkriterien

Tests in `crates/host/tests/watch_debounce_test.rs`, mit `--settle-ms 500` und der Pipeline `metadata`, `timeline`, wie in `watch_summary_test.rs`.

| AC   | Umsetzung                         | Test                                                                                                                                                                                                                                                                                                                                                                                                                          |
| :--- | :-------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-1 | Entpreller                        | `test_ac1_slow_write_processed_once_with_full_sha`: `apollo11.jpg` in Stücken von 64 KiB mit 150 ms Pause schreiben; genau eine `Processed`-Zeile mit `id=doc_<sha12 der fertigen Datei>`; `SELECT count(*) FROM photos` = 1.                                                                                                                                                                                                 |
| AC-2 | Zusammenfassen je Pfad            | gleicher Test: 3 s nach der `Processed`-Zeile keine `Skipped`-Zeile für die Datei                                                                                                                                                                                                                                                                                                                                             |
| AC-3 | Fälle „fehlt“ und `len == 0`      | `test_ac3_deleted_and_empty_files_produce_nothing`: eine Datei schreiben und nach 100 ms löschen; eine leere Datei anlegen. 3 s lang keine Zeile, `count(*)` = 0.                                                                                                                                                                                                                                                             |
| AC-4 | `--settle-ms`                     | `test_ac4_settle_option_and_docs`: Usage nennt `--settle-ms`; `--settle-ms 50` und `--settle-ms abc` enden mit Code 2 und der Meldung; README und Deployment-Guide nennen `--settle-ms` und `2000`.                                                                                                                                                                                                                           |
| AC-5 | erster Scan, `--once` unverändert | die bestehenden `watch_summary_test.rs` und `watcher_test.rs`                                                                                                                                                                                                                                                                                                                                                                 |
| AC-6 | `WatchSettings`, Vorrang          | `test_ac6_settle_from_config_and_precedence`. (1) Mit `watch.settle_ms: 4000` in der Datei und ohne CLI-Option: Eine Datei, die 1,5 s nach dem ersten Stück fertig ist, erscheint erst nach ≥ 4 s Ruhe. (2) Mit `--settle-ms 300` gilt 300 ms. (3) `settle_ms: 50` und `settle_ms: abc` warnen beim Laden und ergeben 2000. (4) `common::PROFILES`: 2000 bzw. 5000 für `config_2cores_4GB.yaml`; `AppConfig::default()` 2000. |

## Sicherheit

- Keine neue Capability, keine Änderung an Sandbox oder Grants.
- Eine halb geschriebene Datei wird nicht mehr verarbeitet. Damit entstehen keine falschen Dokumente, und eine Datei wird nicht mehr verschoben, solange ein anderer Prozess noch in sie schreibt.
- Die wartenden Einträge sind auf die Dateien im beobachteten Ordner begrenzt. Ein Eintrag fällt weg, sobald die Datei fertig, gelöscht oder leer ist.

## Offene Punkte

- Keine.
