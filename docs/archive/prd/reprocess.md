---
feature: reprocess
status: archived
archive-after:
touches:
  - crates/host/src/main.rs
  - crates/host/src/lib.rs
  - crates/host/src/reprocess.rs
  - crates/host/src/storage.rs
  - crates/host/src/pipeline.rs
  - crates/host/tests/**
  - README.md
  - CHANGELOG.md
  - docs/deployment-guide.md
release: 0.7.0
---

# PRD — Bereits erfasste Fotos neu verarbeiten (`reprocess`)

## Problem

Nach einer Änderung der Plugin-Settings gibt es keinen Weg, die neuen Settings auf bereits erfasste Fotos anzuwenden (Issue #89). `watch` und `process` überspringen Dateien, deren SHA-256 schon in `media.db` steht. Am 2026-11-29 mussten deshalb beim Wechsel von `privacy-redact.style` auf `blur` (`config_mac-studio_32GB.yaml`) `media.db` und `cache/thumbnails` gelöscht und alles neu importiert werden.

Ein Neulauf einzelner Plugins auf dem gespeicherten Dokument ist nicht korrekt: `privacy-redact` rundet `doc.location` direkt, das gespeicherte Dokument kennt die ursprünglichen Koordinaten nicht mehr. Außerdem ergänzt `save_document` nur; ein leeres Feld (z. B. keine Thumbnails nach fail closed) lässt alte Zeilen stehen (ADR 0014, Kontext).

## Ziel

Ein Befehl wendet die aktuelle Konfiguration auf bereits erfasste Fotos an. Das Ergebnis entspricht einem Neuimport; der vorherige Stand eines Fotos wird vollständig ersetzt, oder er bleibt bei einem Fehler vollständig erhalten.

## Nutzer

- **Maintainer und Betreiber**, die Plugin-Settings ändern (Schwärzung, GPS-Genauigkeit, Thumbnail-Größen, Modelle) und den Bestand anpassen wollen.

## Umfang

Nach ADR 0014, Variante A:

- **Befehl:** `flagme-host reprocess (--all | --id <ID> …) [--config <CONFIG>] [--workers <N>] [--dry-run]`
  - `--all` wählt alle Fotos in `media.db`; `--id` (mehrfach) einzelne. Genau eins von beiden ist nötig, sonst Abbruch mit Meldung und Exit-Code 2;
  - `--workers`: Anzahl paralleler Fotos, Standard 1, gültig 1–64; ungültig ergibt Abbruch mit Exit-Code 2;
  - `--dry-run`: listet je Foto ID, Pfad und ob das Original vorhanden ist und passt; ändert nichts.
- **Ablauf je Foto:**
  1. Original am gespeicherten `file.path` lesen. Fehlt es, ist es nicht lesbar oder leer, oder passt der SHA-256 nicht zum gespeicherten, bleibt das Foto unverändert (`Skipped`). Hat das gespeicherte Dokument keinen SHA-256 (z. B. aus `process`), gibt es nichts zu vergleichen; das neue Dokument erhält den berechneten.
  2. Neues Dokument mit gespeicherter ID und Dateiangaben (`path`, `filename`, `size_bytes`, `mime_type`, `sha256`) bilden und die ganze Pipeline laufen lassen.
  3. Bricht eine Stufe ab: `media.db` nicht ändern und nichts löschen (`Failed`). Plugins schreiben ihre Dateien während des Laufs selbst; was eine Stufe vor dem Abbruch geschrieben hat (z. B. das geschwärzte Bild mit dem neuen Stil), bleibt liegen.
  4. Sonst ersetzend speichern: alle Zeilen des Fotos in den Tabellen je Foto löschen und das neue Dokument schreiben, in einer Transaktion; Speicher-Cache ersetzen. Schlägt das fehl: `Failed`, alter Stand bleibt.
  5. Aufräumen: Thumbnail-Dateien und das geschwärzte Bild, die das alte Dokument referenzierte und die kein gespeichertes Dokument mehr referenziert, löschen.
- **Ausgabe:** je Foto eine Zeile auf stdout (`[reprocess] Processed '<name>' (<id>)`, `[reprocess] Skipped '<name>' (<id>): <grund>`, `[reprocess] Failed '<name>' (<id>): <fehler>`), am Ende `[reprocess] <n> photos: <p> processed, <s> skipped, <f> failed`. Exit-Code 0, oder 1 wenn ein Foto fehlgeschlagen ist.
- **Ersetzendes Speichern** als eigene Funktion von `Storage`; `save_document` (Import) bleibt unverändert.
- **Dokumentation:** README (neuer Abschnitt nach `watch`), `docs/deployment-guide.md`, Usage-Zeile, CHANGELOG.

## Nicht-Ziele

- **Keine Auswahl einzelner Plugins** und kein Übernehmen gespeicherter Teilergebnisse (ADR 0014, Varianten B und C).
- **Kein `--stale`** und kein Hash der Settings je Ergebnis.
- **Kein Verschieben oder Einsortieren** (`--target-dir`); der Pfad bleibt.
- **Keine Neuverarbeitung im laufenden `watch`** und keine automatische Neuverarbeitung beim Ändern der Konfiguration.
- **Keine Änderung** an Plugins, WIT, Modell oder am Dashboard.
- **Kein Neuladen in einem laufenden `serve`.** Dessen Speicher-Cache zeigt geänderte Metadaten erst nach einem Neustart. Gelöschte Thumbnails beantwortet er mit `404`, geänderte liefert er dank ADR 0013 mit neuem ETag.
- **Kein Aufräumen** von Arbeitsbildern (`cache/working`) oder von Dateien, die kein Dokument referenzierte.

## Akzeptanzkriterien

- **AC-1** Nach einer Änderung von `privacy-redact.style` ersetzt `reprocess --id <ID>` `privacy_redactions.applied_rules` durch den neuen Stil und schreibt die Thumbnails neu; deren Bytes ändern sich.
- **AC-2** Nach einer Änderung von `gps_decimal_places` (z. B. 2 → 4) stehen die Koordinaten mit der neuen Genauigkeit in `locations`, berechnet aus dem Original, nicht aus den gespeicherten Werten.
- **AC-3** Ergibt der Neulauf weniger oder keine Thumbnails (z. B. andere `variants` oder `face_redaction: failed`), liefern `media.db`, `Storage::get_document` und der Thumbnail-Endpunkt keine alten Thumbnails mehr. Nicht mehr referenzierte Thumbnail-Dateien sind gelöscht, noch referenzierte bleiben.
- **AC-4** Ein Foto, dessen Original fehlt oder dessen SHA-256 nicht mehr passt, bleibt in `media.db` unverändert und ergibt eine `Skipped`-Zeile mit Grund.
- **AC-5** Bricht eine Pipeline-Stufe ab, bleibt das gespeicherte Dokument des Fotos in `media.db` unverändert, und keine Anzeige-Datei wird gelöscht; es gibt eine `Failed`-Zeile und Exit-Code 1.
- **AC-6** `--dry-run` listet die gewählten Fotos mit Status des Originals und ändert weder `media.db` noch Dateien.
- **AC-7** `--all` verarbeitet alle Fotos, `--id` nur die genannten; andere Fotos bleiben unverändert. Ohne eine der beiden Optionen, mit beiden oder mit ungültigem `--workers` bricht der Befehl mit Meldung und Exit-Code 2 ab; eine unbekannte ID ergibt eine `Skipped`-Zeile.
- **AC-8** Die Zusammenfassung nennt die Anzahl verarbeiteter, übersprungener und fehlgeschlagener Fotos; Exit-Code 0 ohne Fehler, sonst 1.
- **AC-9** Das ersetzende Speichern läuft in einer Transaktion: Schlägt das SQL fehl, bleibt der vorherige Stand in `media.db` vollständig erhalten.
- **AC-10** `reprocess` steht in der Usage-Zeile; README, Deployment-Guide und CHANGELOG beschreiben Befehl, Optionen und Grenzen und verlinken ADR 0014.
