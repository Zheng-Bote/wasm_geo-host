---
feature: cli-help-version
status: active
archive-after:
touches:
  - crates/host/src/main.rs
  - crates/host/tests/cli_help_version_test.rs
  - README.md
  - CHANGELOG.md
---

# PRD — CLI-Optionen `--help`, `-h`, `help` und `--version` / `-V` (`cli-help-version`)

## Problem

`flagme-host` kennt weder Hilfe- noch Versions-Optionen (Issue #105). Jedes erste Argument, das keinem bekannten Unterkommando entspricht, fällt in `crates/host/src/main.rs` in den Zweig `else { &args[1] }` und wird als Pfad einer zu verarbeitenden Datei behandelt.

Ein Aufruf wie `flagme-host --help`, `flagme-host -h`, `flagme-host help` oder `flagme-host --version`:

1. lädt `config.yaml` aus dem Arbeitsverzeichnis (oder fällt auf `AppConfig::default()` zurück),
2. legt als Seiteneffekt `media.db` und `cache/` im Arbeitsverzeichnis an,
3. lädt alle konfigurierten Plugin-Komponenten, und
4. bricht mit Exit-Code `1` und einer irreführenden Fehlermeldung (`No such file or directory` oder fehlende `.wasm`-Komponente) ab.

Nur ein Aufruf ganz ohne Argument gibt bisher eine Usage-Zeile aus.

## Ziel

Nutzer und Skripte können jederzeit die Hilfe (`--help`, `-h`, `help`) und die Programmversion (`--version`, `-V`) von `flagme-host` abrufen, ohne dass Dateien, Datenbanken oder Komponenten angefasst werden. Unbekannte Optionen als erstes Argument (beginnend mit `-`) werden mit Exit-Code `2` und der Usage auf `stderr` abgewiesen statt als Dateiname interpretiert. Die bestehende Kurzform `flagme-host <FILE>` bleibt unverändert nutzbar.

## Nutzer

- **Betreiber und Entwickler**, die `flagme-host` im Terminal oder nach dem Auspacken eines Release-Pakets testen (`flagme-host --help`, `flagme-host --version`).
- **Skripte und Automatisierungen**, die die installierte Version prüfen oder Exit-Codes auswerten.

## Umfang

- **Hilfe-Ausgabe (`--help`, `-h`, `help`):**
  - Gibt die vollständige Usage aller Unterkommandos (`process`, `stream`, `search`, `similar`, `watch`, `serve`, `reprocess`, `kv clear`) sowie der Hilfe- und Versions-Optionen auf **stdout** aus.
  - Endet mit Exit-Code **`0`**.
  - Liest keine Konfigurationsdatei, legt weder `media.db` noch `cache/` an und lädt keine Wasm-Komponenten.
- **Versions-Ausgabe (`--version`, `-V`):**
  - Gibt `flagme-host <version>` (Version zur Compile-Zeit aus `crates/host/Cargo.toml` über `CARGO_PKG_VERSION`) auf **stdout** aus.
  - Endet mit Exit-Code **`0`**.
  - Ebenfalls ohne jegliche Seiteneffekte (keine Konfiguration, keine Datenbank, kein Cache, keine Komponenten).
- **Unbekannte Optionen als erstes Argument (beginnend mit `-`):**
  - Jedes andere erste Argument, das mit `-` beginnt (z. B. `--unknown`, `-x`), wird nicht als Dateipfad behandelt.
  - Gibt eine Fehlermeldung und die Usage auf **stderr** aus und endet mit Exit-Code **`2`**, ohne Seiteneffekte im Arbeitsverzeichnis.
- **Aufruf ohne Argumente:**
  - Gibt die Usage auf **stderr** aus und endet weiterhin mit Exit-Code **`1`** (ohne Seiteneffekte).
- **Kurzform `flagme-host <FILE>`:**
  - Ein erstes Argument, das kein bekanntes Unterkommando ist und nicht mit `-` beginnt, wird weiterhin wie `process <FILE>` verarbeitet.
- **Dokumentation:**
  - `README.md` (Abschnitt *Usage & CLI Commands*) und `CHANGELOG.md` (`[Unreleased]`) werden aktualisiert.

## Nicht-Ziele

- **Kein Umstieg auf einen externen Argument-Parser** (`clap` o. Ä.); die bestehende leichtgewichtige Auswertung in `crates/host/src/main.rs` wird gezielt ergänzt.
- **Keine Änderung der Unterkommando-Optionen** (`watch`, `serve`, `reprocess`, `kv`, `search`, `similar`, `process`, `stream`).
- **Kein `--`-Trenner** für Dateinamen, die mit `-` beginnen (bei Bedarf kann `flagme-host process ./-foo.jpg` genutzt werden).

## Akzeptanzkriterien

- **AC-1** `flagme-host --help`, `flagme-host -h` und `flagme-host help` geben die Usage mit allen Unterkommandos (`process`, `stream`, `search`, `similar`, `watch`, `serve`, `reprocess`, `kv clear`) auf stdout aus und enden mit Exit-Code `0`. In einem leeren Arbeitsverzeichnis entsteht danach weder Datei noch Ordner.
- **AC-2** `flagme-host --version` und `flagme-host -V` geben `flagme-host <version>` mit der Version aus `crates/host/Cargo.toml` auf stdout aus und enden mit Exit-Code `0`, ebenfalls ohne Seiteneffekte im Arbeitsverzeichnis.
- **AC-3** `flagme-host --unknown` (und andere unbekannte Optionen beginnend mit `-`) endet mit Exit-Code `2`, schreibt Fehlermeldung und Usage auf stderr und legt weder `media.db` noch andere Dateien oder Ordner im Arbeitsverzeichnis an.
- **AC-4** `flagme-host <FILE>` (bisheriges Verhalten ohne `process`) verarbeitet die Datei unverändert und liefert das Dokument-JSON auf stdout.
- **AC-5** `README.md` und `CHANGELOG.md` sind aktualisiert und beschreiben `--help`/`-h`/`help`, `--version`/`-V` sowie das Verhalten bei unbekannten Optionen.
