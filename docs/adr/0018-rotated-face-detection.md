---
status: accepted
date: 2026-12-03
supersedes: []
references:
  - docs/adr/0009-plugin-inference-rten.md
  - docs/adr/0011-working-image-pure-rust-decoders.md
  - docs/adr/0012-redacted-avif-thumbnails.md
---

# ADR 0018 — Gedrehte Gesichtserkennung (0°, 90°, 180°, 270°) mit NMS in face-detection

## Kontext

In allen sechs Hardware-Profilen (`config_cpu_*.yaml`, `config_mac-studio_*.yaml` mit `min_confidence: '0.80'`, `config_2cores_4GB.yaml` mit `min_confidence: '0.85'`) bleiben Gesichter, die im aufrechten Arbeitsbild seitlich liegen (90°/270° gedreht) oder auf dem Kopf stehen (180°), ungeschwärzt (Issue #104). Der eingebettete YuNet-Detektor (`face_detection_yunet_2023mar`, ADR 0009) ist auf aufrechte Gesichter trainiert und verliert bei gedrehten Köpfen drastisch an Konfidenz oder findet sie gar nicht.

**Befund aus den Testbildern (`crates/host/tests/fixtures/formats/`, gemessen am 2026-12-03):**

| Datei | Einzel-Pass 0° (`min_confidence: 0.0`, `SCORE_THRESHOLD: 0.6`) | Einzel-Pass 0° (Profile `0.80` / `0.85`) |
| :--- | :--- | :--- |
| `apollo11.heic` (aufrecht) | 3 Gesichter (`0,925`, `0,935`, `0,927`) | 3 Gesichter |
| `apollo11-rot90.jpg` (EXIF 6) | 1 echtes Gesicht (`0,742`) + **2 Fehltreffer** auf Raumanzügen (`0,620`, `0,601`) | **0 Gesichter** |
| `apollo11-rot90.heic` (`irot` 270°) | 1 echtes Gesicht (`0,741`) + 1 Fehltreffer (`0,636`); **2 Gesichter verfehlt** | **0 Gesichter** |
| `apollo11-rot90.avif` (`irot` 270°) | 1 echtes Gesicht (`0,734`) + 2 Fehltreffer (`0,621`, `0,624`) | **0 Gesichter** |

Im Einzel-Pass fallen zwei der drei Gesichter in `apollo11-rot90.jpg` / `.heic` / `.avif` sogar unter `0,6`; die Werte `0,601–0,636` waren Fehltreffer auf Raumanzügen. Deshalb reichen weder getrennte Schwellwerte noch ein niedrigeres `min_confidence` aus, um alle Gesichter zu schwärzen.

**Messung mit 4-fach gedrehter Erkennung (0°, 90°, 180°, 270° + NMS) am 2026-12-03 (Apple Silicon, Wasmtime + Wasm SIMD):**

- Decode und Skalierung auf ≤ 640 px laufen einmalig; die vier Orientierungen werden beim Befüllen des Eingabetensors `[1, 3, 640, 640]` direkt rotiert, die Kandidaten werden zurück in die ungedrehten Modellkoordinaten abgebildet und gemeinsam per Non-Maximum-Suppression (IoU 0,3) zusammengeführt.
- Bei `SCORE_THRESHOLD = 0.6` traten durch die vierfache Anzahl ausgewerteter Zellen (67.200 statt 16.800) auf den 640-px-Bildern die bekannten Raumanzug-Fehltreffer bei `0,601–0,633` auf (`apollo11.heic` 4 statt 3 Boxen, `apollo11-rot90.jpg` 5 statt 3 Boxen bei `min_confidence = 0.0`), während alle echten Gesichter bei `0,924–0,936` lagen.
- Mit `SCORE_THRESHOLD = 0.7` (weiterhin unter dem Schwellwert aller sechs Profile von `0,80`/`0,85`):

| Bild | Orientierung | Treffer | Konfidenzen | Laufzeit (Wasm-Gast) |
| :--- | :--- | ---: | :--- | ---: |
| `apollo11.heic` | 0° (aufrecht) | 3 | `0,925`, `0,935`, `0,927` | ≈ 365 ms |
| `apollo11-rot90.jpg` | 90° | 3 | `0,935`, `0,925`, `0,929` | 365 ms |
| `apollo11-rot90.heic` | 90° | 3 | `0,936`, `0,925`, `0,927` | 365 ms |
| `apollo11-rot90.avif` | 90° | 3 | `0,935`, `0,924`, `0,927` | 368 ms |
| `apollo11.png` (90° / 180° / 270°) | 90°, 180°, 270° | je 3 | `0,935`, `0,925`, `0,928` | nativ |
| `apollo11.jpg` (1600 × 1257) | 0° | 3 | min. `0,924` | — |
| `expedition64.jpg` (1600 × 1280) | 0° | 7 | min. `0,928` | — |
| `4000 × 3000` (hochskaliert) | 0° | 3 | ≥ `0,92` | 561 ms (Limit: 10 s) |
| 7 Bilder ohne Gesicht (`sample.jpg`, `ocr/*`, `plates/*`) | 0° | je 0 | — | — |

## Varianten

| Variante | Vorteile | Nachteile |
| :--- | :--- | :--- |
| **A. Getrennte Schwellwerte** (`privacy-redact` ab 0,6, `min_confidence` nur für Speicherung) | <ul><li>Keine zusätzliche Laufzeit.</li></ul> | <ul><li>Verfehlt echte seitliche Gesichter unter 0,6 (`apollo11-rot90.heic`) sowie 180°-Gesichter vollständig.</li><li>Erfordert WIT-Änderung (`@0.5.0`) oder Durchreichen von Plugin-Schwellwerten in `Storage` (Layering-Verletzung).</li><li>Schwärzt Raumanzug-Fehltreffer im Bereich `0,60–0,64`.</li></ul> |
| **B. Gedrehte Erkennungsläufe (0°, 90°, 180°, 270°) + gemeinsame NMS in `face-detection`** | <ul><li>Findet seitliche (90°/270°) und auf dem Kopf stehende (180°) Gesichter mit voller Konfidenz (> 0,92) — alle sieben Profile bleiben unverändert wirksam.</li><li>Kein WIT-Breaking-Change (`wasmgeohost:media@0.4.0` bleibt unverändert).</li><li>0 Fehltreffer auf allen aufrechten und Nicht-Gesichts-Fixtures.</li><li>Moderate Mehrzeit (+ ≈ 250–400 ms je Foto, ≈ 0,56 s gesamt bei 4000 × 3000 in Wasm, < 10 % der Gesamtpipeline).</li></ul> | <ul><li>Vierfache YuNet-Inferenzzeit gegenüber einem Einzel-Pass.</li><li>`SCORE_THRESHOLD` steigt von 0,6 auf 0,7; reale Gesichter zwischen 0,6 und 0,7 in allen vier Richtungen werden nicht mehr geliefert.</li><li>Schräge Zwischenwinkel (z. B. 45°), sehr kleine, stark verdeckte oder reine Profilgesichter bleiben eine Modellgrenze von YuNet.</li></ul> |
| **C. `min_confidence` in den Profilen senken** | <ul><li>Nur Konfigurationsänderung.</li></ul> | <ul><li>Verfehlt weiterhin seitliche Gesichter unter 0,6 und 180°-Gesichter.</li><li>Führt zu Fehltreffern in `faces` und widerspricht AC-3.</li></ul> |

## Entscheidung

Variante B.

1. **Vier Orientierungen je Bild.** `YuNetDetector::detect_rgb` skaliert das dekodierte Bild einmalig auf ≤ 640 px und führt die YuNet-Inferenz für alle vier 90°-Drehungen (0°, 90°, 180°, 270°) aus.
2. **Rückabbildung und gemeinsame NMS.** Jeder Kandidat (Rahmen und fünf Gesichtspunkte) wird aus den gedrehten Modellkoordinaten exakt in die ungedrehten Modellkoordinaten zurückgerechnet. Alle Kandidaten der vier Läufe werden gemeinsam per Non-Maximum-Suppression (IoU 0,3, höchster Score gewinnt) zusammengeführt. Bei einem aufrechten Gesicht gewinnt der 0°-Treffer (≈ 0,93) gegen eventuelle gedrehte Zweittreffer.
3. **Kandidaten-Schwelle `SCORE_THRESHOLD = 0.7`.** Wegen der vierfachen Zellenanzahl über alle Orientierungen steigt die interne Kandidatenschwelle von `0.6` auf `0.7`. Sie bleibt unter den Profil-Schwellwerten (`0.80` / `0.85`), schließt aber die gemessenen Hintergrund-Fehltreffer (`0,601–0,636`) auch bei `min_confidence = 0.0` aus.
4. **Schnittstellen und Profile unverändert.** WIT (`wasmgeohost:media@0.4.0`), `DetectedFace`, `FacesInfo`, `privacy-redact` und alle sieben Konfigurationsprofile bleiben unverändert.
5. **Restgrenze dokumentieren.** `docs/security_de.md`, `plugins/face-detection/README.md` und `docs/arc42.md` benennen die verbleibende Grenze (Gesichter, die YuNet in keiner der vier 90°-Drehungen erkennt) und die angepasste Laufzeit.

## Konsequenzen

**Positiv**

- Seitlich liegende (90°/270°) und auf dem Kopf stehende (180°) Gesichter werden in allen sieben Profilen mit voller Konfidenz erkannt, geschwärzt und nur geschwärzt in Thumbnails gezeigt (ADR 0012).
- Kein WIT-Breaking-Change; bestehende Profile und `min_confidence`-Werte funktionieren unverändert weiter.
- Keine neuen Fehltreffer auf aufrechten Porträts oder Nicht-Gesichts-Fotos.

**Negativ**

- `face-detection` benötigt je Foto etwa 0,36–0,56 s statt 0,10–0,20 s im Wasm-Gast (bleibt weit unter dem 10-s-Standardlimit).
- Gesichter, die YuNet in keiner der vier 90°-Drehungen mit Score ≥ 0,7 findet (sehr klein, stark verdeckt, extremes Profil, stark unscharf), bleiben ungeschwärzt (Restrisiko in `docs/security_de.md` und `docs/arc42.md`).
- Bestände aus Läufen vor ADR 0018 mit seitlichen Gesichtern benötigen `flagme-host reprocess --all` (ADR 0014).

Keine Verfassungsregel ändert sich.
