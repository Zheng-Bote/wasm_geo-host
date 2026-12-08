---
feature: code-invariants-cleanup
status: active
archive-after:
touches:
  - crates/host/src/lib.rs
  - crates/host/src/sync.rs
  - crates/host/src/storage.rs
  - crates/host/src/watcher.rs
  - crates/host/src/reprocess.rs
  - crates/host/src/config.rs
  - crates/host/tests/code_invariants_test.rs
  - crates/sdk/src/settings.rs
  - plugins/countryflag/src/lib.rs
  - plugins/reversegeo/src/lib.rs
  - plugins/weather-enrich/src/lib.rs
  - plugins/image-convert/src/convert.rs
  - plugins/image-convert/src/detect.rs
  - plugins/metadata/src/lib.rs
  - plugins/duplicate/src/lib.rs
  - plugins/privacy-redact/src/lib.rs
  - plugins/thumbnail/src/lib.rs
  - plugins/timeline/src/lib.rs
  - CHANGELOG.md
---

# PRD — Code an die Verfassungsregeln 5–7 angleichen (`code-invariants-cleanup`)

## Problem

ADR 0019 (#110) hat die Code-Invarianten als _Strikte Regeln_ 5–7 in die Verfassung aufgenommen. Der Code auf `main` hält sie nicht ein:

1. `cargo fmt --all --check` scheitert mit rund 1.700 Abweichungen in 84 Dateien; der Code wurde nie formatiert.
2. `cargo clippy --workspace --all-targets -- -D warnings` scheitert mit 30 Befunden; `flagme-sdk` baut mit `-D warnings` nicht.
3. Der Produktionscode enthält rund 55 `.unwrap()`/`.expect()`: 44 in `crates/host/src/storage.rs` (fast alle `Mutex::lock().unwrap()`), 4 in `watcher.rs`, 2 in `reprocess.rs`, dazu `countryflag`, `reversegeo`, `weather-enrich` und `image-convert`.

Solange das so ist, ist nach Regel 7 keine Änderung mergefähig.

## Ziel

Der gesamte Workspace erfüllt die Regeln 5–7, ohne dass sich Verhalten, WIT-Vertrag oder bestehende öffentliche Rust-API ändern. Ein Test verhindert, dass `.unwrap()`, `.expect()` oder `panic!` in den Produktionscode zurückkehren.

## Nutzer

- **Entwickler und Agenten**, die nach der Bereinigung Änderungen mergen wollen, ohne zuerst fremde Verstöße zu beheben.
- **Betreiber**, deren Host bei einem vergifteten Mutex weiterläuft statt abzustürzen.

## Umfang

- **Formatierung:** `cargo fmt --all` über den ganzen Workspace, als eigener Commit ohne weitere Änderungen.
- **Clippy:** alle Befunde beheben. `Default` für Plugin-Structs ergänzen bzw. ableiten, `type`-Aliasse für komplexe Typen, `is_multiple_of`, `as_chunks`, Range-Pattern, `&Path` statt `&PathBuf`, Struct-Initialisierung statt Feldzuweisung nach `Default::default()`. Neue `#[allow(...)]` nur lokal und mit Begründung, wenn die Behebung eine öffentliche API ändern würde.
- **Vergiftete Mutexe:** neues Modul `crates/host/src/sync.rs` mit `pub fn lock_unpoisoned<T>(m: &Mutex<T>) -> MutexGuard<'_, T>` und `pub fn into_inner_unpoisoned<T>(m: Mutex<T>) -> T`, beide über `PoisonError::into_inner`. `storage.rs`, `watcher.rs` und `reprocess.rs` nutzen sie. Die geschützten Daten sind In-Memory-Caches und Zähler; maßgeblich bleibt `media.db`. Signaturen von `Storage` bleiben unverändert, keine neue Abhängigkeit.
- **Plugins:** Optionale Paare per Pattern-Matching statt `is_some()` + `unwrap()` (`countryflag`, `reversegeo`, `weather-enrich`); in `image-convert` `image_format(fmt).ok_or_else(…)?` statt `.expect("raster format")`.
- **Regressionsschutz:** Integrationstest `crates/host/tests/code_invariants_test.rs`.
- **Dokumentation:** `CHANGELOG.md` (`[Unreleased]`).

## Nicht-Ziele

- **Kein CI-Job** für fmt/clippy/test; das folgt in einem eigenen Issue.
- **Keine `rustfmt.toml`** und keine Abweichung vom Standardstil.
- **Keine Verhaltens-, WIT- oder Schemaänderung**, keine neue Abhängigkeit (`parking_lot` bräuchte ein ADR).
- **Keine Änderungen an Testcode** über Formatierung und Clippy-Befunde hinaus; kein Test wird entfernt oder abgeschwächt. `.unwrap()`/`.expect()` in Tests bleiben erlaubt.

## Akzeptanzkriterien

- **AC-1** Kein Produktionsquelltext (`crates/*/src`, `plugins/*/src`, `tools/*/src`, jeweils bis zum ersten `#[cfg(test)]`, ohne Kommentarzeilen) enthält `.unwrap()`, `.expect(` oder `panic!(`. Ein Integrationstest durchsucht die Dateien und nennt jeden Treffer mit Datei und Zeile.
- **AC-2** `cargo fmt --all --check` und `cargo clippy --workspace --all-targets -- -D warnings` enden mit Exit-Code `0`; ein Integrationstest ruft beide auf.
- **AC-3** `flagme_host::sync::lock_unpoisoned` und `into_inner_unpoisoned` liefern nach einem Panic eines anderen Threads, der den Mutex hielt, den zuletzt geschriebenen Wert, ohne selbst zu paniken.
