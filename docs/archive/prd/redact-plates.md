---
feature: redact-plates
status: archived
archive-after:
touches:
  - wit/media-plugin.wit
  - crates/models/src/lib.rs
  - crates/sdk/src/lib.rs
  - crates/sdk/src/component.rs
  - crates/host/src/component.rs
  - crates/host/src/config.rs
  - plugins/privacy-redact/**
  - plugins/thumbnail/src/lib.rs
  - docs/pipeline_host_supervisor.md
  - crates/host/tests/**
  - README.md
  - CHANGELOG.md
  - NOTICE
  - docs/security_de.md
  - docs/plugin-development-guide.md
release: 0.8.0
---

# PRD — Kennzeichen schwärzen (`redact-plates`)

## Problem

`privacy-redact` schwärzt nur Gesichter; Kfz-Kennzeichen bleiben im geschwärzten Bild und in allen Thumbnails lesbar (Issue #88). `PrivacyInfo.license_plates_redacted_count` ist immer `0`. Außerdem wählt `display_source` das geschwärzte Bild nur bei `face_redaction = applied`; ein Foto mit Kennzeichen, aber ohne Gesicht bekäme seine Thumbnails aus dem ungeschwärzten Arbeitsbild.

Nach ADR 0015 erkennt das Projekt Kennzeichen über die Textregionen von `ocr-text`. In der Messung vom 2026-11-29 fand das 9 von 9 lesbaren europäischen Kennzeichen ohne Fehltreffer; ein eigenes Modell (LPD-YuNet) fand höchstens 4 und meldete Fehltreffer mit Score 1,00.

## Ziel

Lesbare Kennzeichen sind im geschwärzten Bild und in allen Thumbnails unkenntlich. Fehlt das Ergebnis, das dafür nötig ist, entsteht kein Anzeigebild (fail closed).

## Nutzer

- **Fotografen und Betreiber**, die Fotos mit Autos verarbeiten und Bilder über die Oberfläche, die API oder exportierte Thumbnails zeigen.

## Umfang

Nach ADR 0015, Variante A:

- **Regel:** Eine Region aus `doc.ocr.regions` gilt als Kennzeichen, wenn ihr Text, ohne Zeichen, die weder Buchstabe noch Ziffer sind, 3–10 Zeichen hat und mindestens einen Buchstaben und eine Ziffer enthält. Die Konfidenz spielt keine Rolle.
- **Schwärzen:** Der Pixelrahmen der Region wird auf jeder Seite um `plate_margin` × Rahmenhöhe vergrößert, auf das Bild begrenzt, und im eingestellten Stil (`style`, `block_size`, `blur_sigma`) geschwärzt. Gesichter und Kennzeichen landen in **einem** geschwärzten Bild (`<output_dir>/<id>.redacted.jpg`).
- **Settings von `privacy-redact`:** `redact_plates` (Standard `true`), `plate_margin` (0–1, Standard `0.15`). Wie bei allen Settings warnt ein ungültiger Wert: Ein nicht lesbarer Wert nimmt den Standard, eine Zahl außerhalb von 0–1 wird auf den Bereich begrenzt.
- **Datenmodell und WIT:** `PlateRedaction` mit `applied`, `no_plates`, `disabled`, `failed`; `PrivacyInfo.plate_redaction: Option<PlateRedaction>` (`None` bei Dokumenten früherer Läufe). WIT `wasmgeohost:media@0.4.0` mit `enum plate-redaction` und dem Feld `plate-redaction` in `privacy-info`; SDK und Host übertragen es.
- **Zustände:**
  - `disabled`: `redact_plates: false`;
  - `failed`: `redact_plates: true` und `doc.ocr = None` (Warnung), oder das geschwärzte Bild ließ sich nicht schreiben, oder kein Kennzeichen-Rahmen hatte eine gültige Fläche;
  - `no_plates`: OCR-Ergebnis vorhanden, keine Region erfüllt die Regel;
  - `applied`: mindestens ein Kennzeichen geschwärzt. `license_plates_redacted_count` zählt sie, `applied_rules` erhält `redacted_<n>_plates_via_<style>`.
- **`display_source` (SDK):** keine Quelle, wenn `face_redaction` oder `plate_redaction` `failed` ist; das geschwärzte Bild, wenn eines von beiden `applied` ist; sonst das Arbeitsbild.
- **Prüfung beim Laden der Konfiguration:** Mit `privacy-redact` aktiv und `redact_plates: true` muss `ocr-text` eingeschaltet sein und vor `privacy-redact` laufen. Die bestehende Regel „`thumbnail` nach `privacy-redact`“ gilt, sobald `redact_faces` **oder** `redact_plates` an ist. Die Meldungen nennen ADR 0015.
- **Profile:** unverändert; alle sieben erfüllen die Reihenfolge, die Standardwerte gelten.
- **Testdaten:** Fotos mit Kennzeichen von Wikimedia Commons (CC BY-SA) unter `crates/host/tests/fixtures/plates/` mit `SOURCES.md` (Datei, Urheber, Lizenz, URL).
- **Dokumentation:** README des Plugins (Settings, Regel, Grenzen), README (Plugin-Tabelle), CHANGELOG (inkl. WIT 0.4.0), `docs/security_de.md` (Restrisiko), `NOTICE` (Testbilder), `docs/plugin-development-guide.md` (`display_source`).

## Nicht-Ziele

- **Kein eigener Kennzeichen-Detektor** und kein neues Modell (ADR 0015, Varianten B–D).
- **Keine länderspezifischen Muster** und keine Prüfung, ob der Text ein gültiges Kennzeichen ist.
- **Keine Erkennung** von Kennzeichen nur aus Ziffern oder nur aus Buchstaben.
- **Kein Lesen** des Kennzeichentexts in andere Felder; der Text bleibt nur in `doc.ocr`.
- **Kein Schwärzen** der OCR-Texte in `doc.ocr` oder im Volltextindex.
- **Keine automatische Neuverarbeitung** bestehender Bibliotheken; dafür gibt es `flagme-host reprocess` (ADR 0014).

## Akzeptanzkriterien

- **AC-1** Die Regel erkennt `FL89`, `SG-3467530`, `001D 46`, `MSWL545`, `OD AL 1509` und `LER 00 39E` als Kennzeichen, nicht aber `COOPER`, `LUCKY NUMBER`, `GE`, `64`, `+K`, `NASAARMSTRONG`, `A1` (zu kurz) und `ABCDEF123456` (zu lang).
- **AC-2** Mit einem Dokument, dessen OCR-Ergebnis eine Kennzeichen-Region enthält, ändern sich im geschwärzten Bild die Pixel des um `plate_margin` vergrößerten Rahmens, außerhalb nicht; `plate_redaction = applied`, `license_plates_redacted_count` und `applied_rules` stimmen. Mit Gesichtern und Kennzeichen entsteht ein einziges geschwärztes Bild mit beiden.
- **AC-3** `redact_plates: false` ergibt `disabled` und schwärzt keine Region; ein OCR-Ergebnis ohne passende Region ergibt `no_plates`; ein fehlendes OCR-Ergebnis ergibt `failed` mit Warnung. Ein nicht lesbares `plate_margin` oder `redact_plates` warnt und nimmt den Standard; ein `plate_margin` außerhalb von 0–1 warnt und wird begrenzt.
- **AC-4** `display_source` liefert keine Quelle bei `failed` (Gesicht oder Kennzeichen), das geschwärzte Bild bei `applied` (Gesicht oder Kennzeichen) und sonst das Arbeitsbild. Ein Foto mit Kennzeichen und ohne Gesicht bekommt seine Thumbnails aus dem geschwärzten Bild; bei `plate_redaction = failed` entstehen keine Thumbnails.
- **AC-5** Mit `redact_plates: true` lehnt der Host eine Pipeline ab, in der `ocr-text` fehlt, ausgeschaltet ist oder nach `privacy-redact` läuft, und eine, in der `thumbnail` vor `privacy-redact` läuft, auch mit `redact_faces: false`. Mit `redact_plates: false` gilt keine Bedingung für `ocr-text`. `AppConfig::default()` und alle sieben Profile erfüllen die Regeln.
- **AC-6** WIT ist `wasmgeohost:media@0.4.0` mit `plate-redaction`; `plate_redaction` übersteht den Weg Host → Komponente → Host unverändert, `None` ebenso.
- **AC-7** Ende zu Ende mit den Komponenten und `config.yaml`: Auf den Testfotos von Wikimedia Commons ist der Bereich jedes lesbaren Kennzeichens im geschwärzten Bild und im Thumbnail verändert, `plate_redaction = applied`; auf den Gesichtsbildern aus `fixtures/faces` ist `plate_redaction = no_plates`.
- **AC-8** README des Plugins, README, CHANGELOG, `docs/security_de.md`, `NOTICE` und `fixtures/plates/SOURCES.md` beschreiben Regel, Settings, Grenzen, WIT 0.4.0 und die Herkunft der Testbilder.
