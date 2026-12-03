# Screenshots — WASM Geo Host (`flagme-host serve`)

Visual overview of the embedded Axum web dashboard (`flagme-host serve`, developer tool for inspecting pipeline outputs, map markers, full-text search, and privacy redaction).

---

## 1. Interactive Map View & Media Gallery

Leaflet / OpenStreetMap view populated from `/api/map/markers` (GeoJSON), country and SQLite FTS5 search bar, and paginated gallery cards displaying redacted AVIF thumbnails, reverse-geocoded locations with country flags, camera metadata, historical Open-Meteo weather, OCR/face/redaction badges, and CLIP AI tags.

![Interactive Map View and Media Gallery](screenshots/Bildschirmfoto%202026-12-03%20um%2014.29.47.png)

---

## 2. Map Marker Popup & Face Redaction Inspector

Selecting a map marker shows a preview card with location and weather summary and opens the detail modal displaying the blurred preview (`yunet-2023mar`, `redacted_2_faces_via_blur`, `fuzzed_gps_precision_3_decimals`), capture timestamp (`exif_datetime_original`), perceptual hash (`dHash`), and the full `UnifiedDocument` JSON payload.

![Map Marker Popup and Face Redaction Inspector Modal](screenshots/Bildschirmfoto%202026-12-03%20um%2014.32.09.png)

---

## 3. Licence Plate Redaction Inspector

Detail modal for a photo without faces (`Faces: 0`, `no_faces`) where `ocr-text` (PP-OCRv5) detected the vehicle licence plate and `privacy-redact` automatically blurred it (`redacted_1_plates_via_blur`, `fuzzed_gps_precision_3_decimals`, [ADR 0015](adr/0015-redact-plates-from-ocr.md)), serving the redacted image for thumbnails via `display_source`.

![Licence Plate Redaction Inspector Modal](screenshots/Bildschirmfoto%202026-12-03%20um%2014.33.53.png)
