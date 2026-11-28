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

# PRD — watch wartet, bis eine Datei fertig geschrieben ist (`watch-debounce`)

## Problem

`flagme-host watch` macht aus jedem `Create`- und `Modify`-Ereignis sofort einen Auftrag (Issue #84). Beim Kopieren in den beobachteten Ordner legt das System die Datei aber zuerst leer an und schreibt sie dann in Stücken. Der Watcher verarbeitet sie deshalb, **bevor sie fertig ist**:

- Eine leere Datei ergibt `[watcher] Skipped '<name>': file vanished or is empty`. So meldete es der Maintainer am 2026-11-28 bei `2026-11-18_201222.heic`.
- Eine **halb geschriebene** Datei wird mit dem unvollständigen Inhalt verarbeitet:
  - der SHA-256 ist falsch;
  - in `media.db` entsteht ein eigenes Dokument;
  - mit `--target-dir` würde die Datei verschoben, während sie noch geschrieben wird.
- Jedes weitere `Modify` erzeugt eine weitere `Skipped`-Zeile.

Nachgestellt am 2026-11-28: `apollo11.jpg` (538.132 Byte) in Stücken von 64 KiB mit 150 ms Pause geschrieben. Das ergab zwei Dokumente (`doc_bbe73c3d6486` aus dem Teil, `doc_fb6528862bd4` aus der fertigen Datei) und drei `Skipped`-Zeilen.

## Ziel

Der Watcher verarbeitet eine neue oder geänderte Datei erst, wenn ihr Schreibvorgang abgeschlossen ist, und dann genau einmal. Ein halb geschriebener Inhalt wird nie verarbeitet, gespeichert oder einsortiert.

## Nutzer

- **Fotografen und Betreiber**, die Fotos in den beobachteten Ordner kopieren, auch große Dateien oder solche über das Netzwerk.

## Umfang

- **Entprellen** der Ereignisse aus dem Dateisystem:
  - Jedes `Create`- oder `Modify`-Ereignis vermerkt die Datei nur als „wartend“. Größe und Änderungszeit werden dabei festgehalten.
  - Eine wartende Datei kommt in die Warteschlange, wenn sie **`settle` lang ruhig** war: kein neues Ereignis, Größe und Änderungszeit unverändert.
  - Mehrere Ereignisse derselben Datei innerhalb dieser Zeit ergeben **einen** Auftrag.
- **Sonderfälle:**
  - Wird eine wartende Datei vor Ablauf gelöscht oder wegbenannt, fällt sie ohne Ausgabezeile weg (`debug`-Log).
  - Ist sie nach Ablauf noch leer, wird sie nicht verarbeitet (`info`-Log, keine Zeile).
- **Wartezeit, konfigurierbar** (Wunsch des Maintainers vom 2026-11-28):
  - in der Konfiguration als `watch.settle_ms`, gültig 100–600000. Ein ungültiger Wert ergibt beim Start eine Warnung, dann gilt der Standard;
  - auf der Kommandozeile als `--settle-ms <N>`, mit Vorrang vor der Konfiguration. Ein ungültiger Wert bricht mit einer Meldung ab;
  - ohne beides gilt der Standard **2000**;
  - die Profile setzen `watch.settle_ms` ausdrücklich: `config_2cores_4GB.yaml` **5000** (kleine Rechner, NAS, oft Netz- oder langsame Platten), alle anderen 2000.
- **Unverändert:**
  - der erste Scan und `--once` (sie verarbeiten den Bestand wie bisher);
  - die Ausgabezeilen und die Zusammenfassung aus `watch-summary`.
- **Dokumentation:** README-Abschnitt 6, `docs/deployment-guide.md` (Schritt 9), Usage-Zeile, CHANGELOG.

## Nicht-Ziele

- **Keine Prüfung der Dateiinhalte** auf Vollständigkeit, etwa das JPEG-Ende. Die Ruhezeit entscheidet.
- **Keine Wartezeit für den ersten Scan.** Dateien, die beim Start schon liegen, gelten als fertig.
- **Keine Sperren** (Dateisperren, Lock-Dateien) und keine Sonderbehandlung einzelner Kopierprogramme.
- **Keine Neuverarbeitung von Teil-Dokumenten früherer Läufe.**

## Akzeptanzkriterien

- **AC-1** Eine Datei, die in Stücken mit Pausen kürzer als `settle` geschrieben wird, ergibt genau eine `Processed`-Zeile. Ihre ID passt zum SHA-256 der fertigen Datei, und in der Datenbank liegt genau ein Dokument.
- **AC-2** Für die Ereignisse eines Kopiervorgangs erscheint keine `Skipped`-Zeile.
- **AC-3** Eine Datei, die vor Ablauf von `settle` wieder gelöscht wird, und eine Datei, die leer bleibt, ergeben keine Zeile und nichts in der Datenbank.
- **AC-4** `--settle-ms` steht in der Usage-Zeile. Ein Wert außerhalb von 100–600000 oder ein nicht lesbarer Wert bricht mit einer Meldung und einem Exit-Code ≠ 0 ab. README und Deployment-Guide nennen den Standard von 2000 ms, `watch.settle_ms` und den Vorrang der Kommandozeile.
- **AC-5** Der erste Scan und `--once` verhalten sich wie bisher (watch-summary AC-1 bis AC-5 und directory-watcher AC-1 bis AC-4 bleiben grün).
- **AC-6** `watch.settle_ms` in der Konfiguration bestimmt die Wartezeit, wenn `--settle-ms` fehlt; mit `--settle-ms` gilt dieser. Ein ungültiger Wert in der Datei warnt und ergibt 2000. Alle Profile setzen `watch.settle_ms`, `config_2cores_4GB.yaml` mit 5000, die anderen mit 2000. `AppConfig::default()` hat 2000.
