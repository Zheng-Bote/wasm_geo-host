---
feature: rotated-face-detection
status: active
archive-after:
touches:
  - docs/adr/0018-rotated-face-detection.md
  - .sdd/adr-lock.json
  - plugins/face-detection/src/yunet.rs
  - plugins/face-detection/README.md
  - crates/host/tests/rotated_face_detection_test.rs
  - docs/security_de.md
  - docs/arc42.md
  - CHANGELOG.md
---

# PRD — Gedrehte Gesichter zuverlässig erkennen und schwärzen (`rotated-face-detection`)

## Problem

In allen sechs Hardware-Profilen (`min_confidence: '0.80'` bzw. `'0.85'` in `config_2cores_4GB.yaml`) bleiben Gesichter ungeschwärzt, die im aufrechten Arbeitsbild seitlich (90°/270°) oder auf dem Kopf (180°) liegen (Issue #104). YuNet erzielt bei gedrehten Köpfen deutlich niedrigere Konfidenzen oder verfehlt sie vollständig, sodass `face-detection` sie verwirft und `privacy-redact` das Foto als gesichtsfrei behandelt — in den Thumbnails erscheinen die Gesichter ungeschwärzt.

In echten Fotobeständen betrifft das liegende Personen, stark geneigte Köpfe und Fotos, die mit gedrehter Kamera ohne Orientierungs-Tag aufgenommen wurden.

## Ziel

Seitlich (90°/270°) und auf dem Kopf (180°) liegende Gesichter werden von `face-detection` nach [ADR 0018](../adr/0018-rotated-face-detection.md) in allen sieben ausgelieferten Profilen zuverlässig oberhalb von `min_confidence` erkannt, von `privacy-redact` geschwärzt und in Thumbnails ausschließlich geschwärzt ausgegeben, ohne aufrechte Fotos durch neue Fehltreffer zu verschlechtern.

## Nutzer

- **Betreiber und Fotografen**, die Fotobestände mit aktivierter Gesichtsschwärzung verarbeiten und sich darauf verlassen, dass auch liegende oder gedrehte Gesichter in Thumbnails unkenntlich sind.

## Umfang

- **4-fach gedrehte Erkennung in `face-detection` (`plugins/face-detection/src/yunet.rs`):**
  - Einmaliges Dekodieren und Skalieren auf ≤ 640 px.
  - YuNet-Inferenz in allen vier 90°-Drehungen (0°, 90°, 180°, 270°).
  - Exakte Rückabbildung der Rahmen und fünf Gesichtspunkte in die ungedrehten Bildkoordinaten und gemeinsame Non-Maximum-Suppression (IoU 0,3).
  - Interne Kandidatenschwelle `SCORE_THRESHOLD = 0.7` (ADR 0018).
- **Schnittstellen und Profile unverändert:**
  - WIT (`wasmgeohost:media@0.4.0`), `privacy-redact` und alle sieben `config*.yaml`-Profile bleiben unverändert.
- **Dokumentation:**
  - `docs/security_de.md` beschreibt die gedrehte Erkennung und die verbleibende Grenze (Gesichter, die der Detektor gar nicht erkennt).
  - `plugins/face-detection/README.md`, `docs/arc42.md` und `CHANGELOG.md` dokumentieren die Änderung (ADR 0018) und die gemessenen Laufzeiten.

## Nicht-Ziele

- **Kein neues Gesichtserkennungsmodell** und keine Erkennung beliebiger Zwischenwinkel (z. B. 45° Kachelung).
- **Keine WIT-Änderung** und keine Änderung der `min_confidence`-Werte in den sieben Profilen.
- **Keine automatische Neuverarbeitung** bestehender Bestände (dafür existiert `flagme-host reprocess --all`, ADR 0014).

## Akzeptanzkriterien

- **AC-1** Mit jedem der sieben Profile (`config.yaml` und die sechs Hardware-Profile) erhalten `apollo11-rot90.jpg`, `apollo11-rot90.heic` und `apollo11-rot90.avif` ein geschwärztes Bild, in dem alle Gesichter geschwärzt sind, die YuNet im aufrechten `apollo11.heic` findet.
- **AC-2** Die Thumbnails dieser Fotos entstehen aus dem geschwärzten Bild (`face_redaction = applied`, Gesichtsbereiche im Thumbnail weichen deutlich vom ungeschwärzten Arbeitsbild ab).
- **AC-3** Aufrechte Fotos behalten ihr Ergebnis (gleiche Gesichter in `apollo11.jpg` und `expedition64.jpg`, keine neuen Fehltreffer in `faces` bei den Profil-Schwellwerten sowie 0 Treffer auf Nicht-Gesichts-Fixtures).
- **AC-4** `docs/security_de.md` benennt die verbleibende Grenze (Gesichter, die der Detektor gar nicht erkennt), und `plugins/face-detection/README.md` sowie `CHANGELOG.md` dokumentieren ADR 0018 / #104.
- **AC-5** Auch um 180° (überkopf) und 270° gedrehte Gesichter (`apollo11.png`) werden mit allen 3 Gesichtern oberhalb der Profil-Schwellwerte (`>= 0.90`) erkannt.
