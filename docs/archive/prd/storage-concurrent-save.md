---
feature: storage-concurrent-save
status: archived
archive-after:
touches:
  - crates/host/src/storage.rs
  - crates/host/src/watcher.rs
  - crates/host/tests/**
  - README.md
  - CHANGELOG.md
  - docs/deployment-guide.md
release: 0.7.0
---

# PRD — Gleichzeitiges Speichern verliert keine Dokumente (`storage-concurrent-save`)

## Problem

`flagme-host watch` mit mehr als einem Worker meldet jede Datei als `Processed`, in `media.db` fehlen Dokumente aber ganz oder teilweise (Issue #91). Nachgestellt am 2026-11-29: sechs Dateien, Pipeline `metadata`, `timeline`, 4 Worker. Die Zusammenfassung meldet `6 processed`, in `photos` steht 1 Zeile, in `documents_store` stehen 2.

Ursache in `Storage::save_document`:

- **Keine Wartezeit:** Jeder Speichervorgang startet einen eigenen `sqlite3`-Prozess ohne Busy-Timeout. Schreibt ein anderer Worker gerade, scheitert er sofort mit `database is locked`.
- **Keine Transaktion:** Jede Anweisung wird einzeln übernommen; ein Fehler hinterlässt ein halbes Dokument, z. B. eine Zeile in `documents_store` ohne Zeile in `photos`.
- **Fehler werden ignoriert:** Exit-Status und stderr von `sqlite3` werden nicht geprüft, `save_document` gibt immer `Ok(())` zurück. Der Watcher verwirft zudem das Ergebnis seiner beiden eigenen Speicheraufrufe (`let _ =`).

Lesezugriffe (`load_existing_from_disk`, Suche, ähnliche Fotos, SHA-256-Abfrage) warten ebenfalls nicht und liefern bei einer Sperre stillschweigend nichts.

Die Profile empfehlen bis zu 12 Worker; der Standard ist 4. Jeder Nutzer mit mehreren Workern kann betroffen sein.

## Ziel

Ein Dokument wird vollständig gespeichert oder gar nicht, und ein Fehler beim Speichern wird gemeldet. Gleichzeitige Worker warten aufeinander, statt Daten zu verlieren.

## Nutzer

- **Betreiber**, die mit `watch` (mehrere Worker) oder parallel mit `process` importieren.

## Umfang

- **Speichern (`save_document`):**
  - `.bail on`, Busy-Timeout von 10 s (`.timeout 10000`) und alle Anweisungen in **einer** Transaktion (`BEGIN IMMEDIATE` … `COMMIT`), wie `replace_document` (ADR 0014);
  - Exit-Status und stderr werden geprüft; bei einem Fehler gibt `save_document` `Err` mit der Meldung von `sqlite3` zurück, und nichts von diesem Dokument ist gespeichert;
  - der Speicher-Cache wird erst nach einem erfolgreichen Speichern aktualisiert;
  - lässt sich `sqlite3` nicht starten, ist das ebenfalls ein Fehler.
- **Lesen:** Jeder `sqlite3`-Aufruf von `Storage` wartet ebenfalls bis zu 10 s auf eine Sperre (`-cmd ".timeout 10000"`).
- **Watcher:** Die Speicheraufrufe nach dem Setzen des SHA-256 und nach dem Einsortieren geben einen Fehler weiter. Die Datei erscheint dann als `[watcher] Failed '<name>': …`, zählt als fehlgeschlagen, und `--once` endet mit Exit-Code 1. Wurde die Datei schon einsortiert, nennt die Meldung den neuen Pfad.
- **Bestehende Bibliotheken:** README und Deployment-Guide beschreiben, wie man unvollständige Dokumente in `media.db` findet, und dass `flagme-host reprocess --all` (ADR 0014) sie repariert, solange die Originale da sind. Ganz fehlende Fotos werden beim nächsten `watch` über ihren Ordner neu importiert.
- **Dokumentation:** README-Abschnitt 6, `docs/deployment-guide.md` (Schritt 9), CHANGELOG.

## Nicht-Ziele

- **Kein Wechsel** vom `sqlite3`-Kommandozeilenprogramm zu einer eingebetteten Bibliothek und kein WAL-Modus.
- **Keine automatische Reparatur** bestehender Bibliotheken beim Start.
- **Keine Wiederholung** eines fehlgeschlagenen Speicherns über den Busy-Timeout hinaus.
- **Keine Änderung** an `replace_document`, an der Pipeline oder an den Plugins.

## Akzeptanzkriterien

- **AC-1** `watch --once` mit 4 Workern über 20 verschiedene Dateien speichert genau 20 Dokumente in `photos` und `documents_store`; fünf Wiederholungen ohne Verlust.
- **AC-2** Scheitert das SQL eines Speichervorgangs (z. B. durch einen Trigger, der abbricht), ist nichts von diesem Dokument gespeichert, weder in `media.db` noch im Speicher-Cache, und `save_document` gibt `Err` mit der Meldung zurück.
- **AC-3** `watch` meldet eine Datei, deren Speichern scheitert, als `Failed` mit dem Datenbankfehler; die Zusammenfassung zählt sie als fehlgeschlagen, und `--once` endet mit Exit-Code 1.
- **AC-4** Ein Lesezugriff, während ein anderer Prozess die Datenbank sperrt, wartet und liefert danach das vollständige Ergebnis.
- **AC-5** README-Abschnitt 6, Deployment-Guide und CHANGELOG nennen die Korrektur (#91), die Abfrage für unvollständige Dokumente und `reprocess --all` als Reparatur.
