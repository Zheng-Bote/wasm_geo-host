---
status: accepted
date: 2026-11-29
supersedes: []
references:
  - docs/adr/0002-plugins-without-engine-no-output.md
  - docs/adr/0009-plugin-inference-rten.md
  - docs/adr/0012-redacted-avif-thumbnails.md
---

# ADR 0015 — Kennzeichen schwärzen über die Textregionen von ocr-text

## Kontext

`privacy-redact` schwärzt nur Gesichter. Kfz-Kennzeichen bleiben im geschwärzten Bild und in jedem Thumbnail lesbar (Issue #88). Das Datenmodell hat dafür schon `PrivacyInfo.license_plates_redacted_count`, das immer `0` ist.

Zwei weitere Punkte aus dem Code:

- **Auswahl des Anzeigebilds.** `display_source` (SDK, ADR 0012) nimmt das geschwärzte Bild nur bei `face_redaction = applied`. Ein Foto mit Kennzeichen, aber ohne Gesicht bekäme seine Thumbnails sonst weiter aus dem ungeschwärzten Arbeitsbild.
- **OCR läuft schon.** `ocr-text` (PP-OCRv5, Apache-2.0, ADR 0009) ist in allen sieben Profilen eingeschaltet und läuft vor `privacy-redact`. Es liefert `doc.ocr.regions` mit Text, Konfidenz und Rahmen.

**Recherche am 2026-11-29** (Lizenz nach ADR 0009, Entscheidung 2):

| Modell                                                             | Lizenz der Gewichte                                                                                  |                   Größe | Trainingsdaten                                                                        |
| :----------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------- | ----------------------: | :------------------------------------------------------------------------------------ |
| LPD-YuNet `license_plate_detection_lpd_yunet_2023mar` (OpenCV Zoo) | Apache-2.0, © 2022 WATRIX (Modellkarte: „All files in this directory are licensed under Apache 2.0“) | 4,15 MB (int8: 1,09 MB) | laut Modellkarte nur chinesische Kennzeichen; „other license plates … may be limited“ |
| open-image-models, YOLOv9 `…-license-plate-end2end`                | **nicht angegeben** (Code MIT, zu den Gewichten keine Aussage)                                       |         nicht angegeben | nicht angegeben                                                                       |
| Smolry/Plate-detection (Hugging Face)                              | nicht lesbar (HTTP 401)                                                                              |                       – | –                                                                                     |

**Messung am 2026-11-29** (nativ, Release-Build, Apple Silicon). Zehn Fotos von Wikimedia Commons (CC BY-SA 3.0/4.0) mit europäischen Kennzeichen (Deutschland, Schweiz, Liechtenstein, georgisches Botschaftskennzeichen) und zwei Gegenproben ohne Kennzeichen aus `crates/host/tests/fixtures/faces` (gemeinfrei).

_LPD-YuNet mit `rten`:_ Das ONNX-Modell hat eine feste Eingabe von 320 × 240 Pixeln; größere Bilder müssen gekachelt werden.

| Skalierung (lange Seite) | Kacheln | Zeit je Foto | Gefundene Kennzeichen (von 9 lesbaren) | Fehltreffer                                                                  |
| :----------------------- | ------: | -----------: | :------------------------------------- | :--------------------------------------------------------------------------- |
| 320 px                   |     1–2 |     14–47 ms | 1                                      | 0                                                                            |
| 960 px                   |   16–20 |   180–490 ms | 4 (davon 1 nur teilweise)              | 0                                                                            |
| 1600 px                  |   42–49 |   480–840 ms | 4                                      | 5, davon 3 auf der Porta Nigra und 2 auf dem ISS-Gruppenfoto, Score bis 1,00 |

Deutlich lesbare Kennzeichen wie „FL 9“ und „OD AL 1509“ werden bei keiner Skalierung gefunden.

_Textregionen von `ocr-text`_ (Pipeline `metadata` → `image-convert` → `ocr-text`, Komponenten, 1–4 s je Foto, die ohnehin anfallen):

| Foto                                               | erkannter Text                                                                                                       | Regel „Buchstaben und Ziffern, 3–10 Zeichen“ |
| :------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------- | :------------------------------------------- |
| Liechtenstein „FL 9“                               | `FL89`                                                                                                               | Kennzeichen                                  |
| Schweiz „SG 346753“                                | `SG-3467530`                                                                                                         | Kennzeichen                                  |
| Botschaft „001 D 46“                               | `001D 46`                                                                                                            | Kennzeichen                                  |
| „MS WL 545“ (Heck, Front, zwei weitere Aufnahmen)  | `MSWL545`, `MSWL 545`, `BMSe WL 55`, `MSeWL 351`                                                                     | Kennzeichen                                  |
| „OD AL 1509“                                       | `OD AL 1509`                                                                                                         | Kennzeichen                                  |
| E-Kennzeichen (Nahaufnahme)                        | `LER 00 39E`                                                                                                         | Kennzeichen                                  |
| andere Texte                                       | `WESTOLOTTO`, `COOPER`, `LUCKY NUMBER`, `GE`, `PUL`, `GLÜCK HF EI LUARUSE`, `NASAARMSTRONG`, `COLLINS`, `64`, `+K` … | kein Kennzeichen                             |
| Käfer vor der Porta Nigra (Kennzeichen sehr klein) | kein Text                                                                                                            | –                                            |

Alle 9 lesbaren Kennzeichen werden gefunden, kein anderer Text erfüllt die Regel. Die Rahmen der Regionen liegen auf den Kennzeichen.

## Varianten

| Variante                                                                  | Vorteile                                                                                                                                                                                                                                                        | Nachteile                                                                                                                                                                                                                                                                                                                                                     |
| :------------------------------------------------------------------------ | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **A. Textregionen von `ocr-text`, Kennzeichen-Regel in `privacy-redact`** | <ul><li>Kein neues Modell, keine zusätzliche Rechenzeit, Lizenz geklärt (PP-OCRv5, Apache-2.0).</li><li>In der Messung 9 von 9 lesbaren Kennzeichen, keine Fehltreffer.</li><li>Länderunabhängig, solange das Kennzeichen Buchstaben und Ziffern hat.</li></ul> | <ul><li>Nur, was OCR lesen kann; sehr kleine Kennzeichen bleiben stehen (Käfer).</li><li>Andere kurze Texte aus Buchstaben und Ziffern (Straßennummern wie „A9“, Typenbezeichnungen) werden mit geschwärzt.</li><li>Kennzeichen nur aus Ziffern oder nur aus Buchstaben werden nicht erkannt.</li><li>Setzt `ocr-text` vor `privacy-redact` voraus.</li></ul> |
| B. LPD-YuNet als eingebetteter Detektor                                   | <ul><li>Eigener Detektor, unabhängig von OCR.</li><li>Lizenz geklärt.</li></ul>                                                                                                                                                                                 | <ul><li>Auf europäischen Kennzeichen höchstens 4 von 9, mit Fehltreffern bei Score 1,00.</li><li>Kacheln nötig: bis 0,8 s nativ, im Gast ein Vielfaches.</li><li>4 MB mehr in der Komponente.</li></ul>                                                                                                                                                       |
| C. YOLOv9-Modelle aus open-image-models                                   | <ul><li>Laut README gute Werte (mAP50 bis 0,97).</li></ul>                                                                                                                                                                                                      | <ul><li>Lizenz der Gewichte und Trainingsdaten nicht angegeben; nach ADR 0009 nicht nutzbar, solange der Autor das nicht klärt.</li></ul>                                                                                                                                                                                                                     |
| D. A und B zusammen                                                       | <ul><li>Mehr Treffer, wenn OCR versagt.</li></ul>                                                                                                                                                                                                               | <ul><li>Übernimmt Laufzeit und Fehltreffer von B, ohne dass B in der Messung ein Kennzeichen fand, das A verfehlte.</li></ul>                                                                                                                                                                                                                                 |

## Entscheidung

Variante A.

1. **Quelle.** `privacy-redact` liest die Textregionen aus `doc.ocr.regions`. Es kennt das Plugin `ocr-text` nicht, nur das Dokument (Verfassung, Architektur 3).
2. **Regel.** Eine Region gilt als Kennzeichen, wenn ihr Text ohne Leer- und Satzzeichen 3–10 Zeichen hat und mindestens einen Buchstaben und eine Ziffer enthält. Die Konfidenz der Region spielt keine Rolle; im Zweifel wird geschwärzt.
3. **Schwärzen.** Der Rahmen wird um einen Rand vergrößert (Ländersymbol, Plakette), Standard 15 % der Höhe auf jeder Seite, und im selben Stil wie die Gesichter geschwärzt (`style`, `block_size`, `blur_sigma`).
4. **Settings.** `redact_plates` (Standard `true`) und `plate_margin` (Anteil der Höhe, 0–1, Standard `0.15`). Ungültige Werte warnen und nehmen den Standard (Verfassung, Strikte Regeln 2).
5. **Stand im Dokument.** `PrivacyInfo` erhält `plate_redaction` mit den Werten `applied`, `no_plates`, `disabled` und `failed`, wie `face_redaction` (ADR 0012). `license_plates_redacted_count` zählt die geschwärzten Regionen; `applied_rules` erhält `redacted_<n>_plates_via_<style>`. Der WIT-Vertrag wird damit `wasmgeohost:media@0.4.0`.
6. **Fail closed.** Ist `redact_plates` an und fehlt ein OCR-Ergebnis (`doc.ocr = None`), ist `plate_redaction = failed`. `display_source` liefert dann keine Quelle, es entstehen keine Thumbnails, mit Warnung (wie ADR 0012, Entscheidung 5). Ein OCR-Ergebnis ohne Regionen heißt `no_plates`.
7. **Anzeigebild.** `display_source` nimmt das geschwärzte Bild, sobald Gesichter **oder** Kennzeichen geschwärzt wurden, und keine Quelle, sobald eines von beiden `failed` ist. Sonst gilt wie bisher das Arbeitsbild.
8. **Reihenfolge.** Mit `redact_plates: true` gilt zusätzlich: `ocr-text` muss eingeschaltet sein und vor `privacy-redact` laufen. Der Host prüft das beim Laden der Konfiguration wie die Regeln aus ADR 0012. Alle sieben Profile erfüllen das bereits.
9. **Testdaten.** Testbilder mit Kennzeichen stammen von Wikimedia Commons mit freier Lizenz und Namensnennung; Quelle, Urheber und Lizenz stehen in `SOURCES.md` neben den Bildern (ADR 0009, Entscheidung 8).
10. **Später möglich:** Ein eigener Kennzeichen-Detektor (Varianten B bis D) braucht eine neue Entscheidung, etwa wenn ein Modell mit geklärter Lizenz europäische Kennzeichen zuverlässig findet.

## Konsequenzen

**Positiv**

- Lesbare Kennzeichen sind in geschwärzten Bildern und Thumbnails unkenntlich, ohne neues Modell und ohne zusätzliche Rechenzeit.
- Fotos mit Kennzeichen, aber ohne Gesicht bekommen ihre Thumbnails aus dem geschwärzten Bild.
- `license_plates_redacted_count` ist nicht mehr fest `0`.
- Bestehende Bibliotheken lassen sich mit `flagme-host reprocess --all` nachträglich schwärzen (ADR 0014).

**Negativ**

- Kennzeichen, die OCR nicht lesen kann (sehr klein, verdeckt, unscharf), bleiben sichtbar. Das ist ein Restrisiko und gehört in die Risiken von arc42 und in `docs/security_de.md`.
- Auch andere kurze Texte aus Buchstaben und Ziffern werden geschwärzt.
- Fällt `ocr-text` für ein Foto aus, gibt es für dieses Foto keine Thumbnails (fail closed).
- `PrivacyInfo` und WIT ändern sich (`@0.4.0`); alle Komponenten werden neu gebaut, ältere Komponenten passen nicht mehr zum Host.
- Profile ohne `ocr-text` vor `privacy-redact` starten mit `redact_plates: true` nicht mehr.

Keine Verfassungsregel ändert sich.
