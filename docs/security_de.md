# Sicherheitshinweise — WASM Geo Host

Stand: 2026-11-30 (Release 0.9.0)

## Einordnung

Die Pipeline und die Plugins (`process`, `stream`, `watch`, `search`, `similar`) sind für den Produktivbetrieb gedacht.

Das Web-Dashboard (`flagme-host serve`, Abschnitt 7 der README) ist dagegen eine **Entwicklerhilfe**: eine eingeschränkte Ansicht, um die Ergebnisse der Pipeline zu prüfen. Es ist **nicht** für den Produktivbetrieb gehärtet und nicht dafür gedacht, in einem fremden oder öffentlichen Netz erreichbar zu sein.

Wer Fotos mit personenbezogenen Daten (Gesichter, Orte, Seriennummern) verarbeitet, sollte `serve` nur lokal auf dem eigenen Rechner betreiben.

## Was der Host absichert

- **Sandbox je Plugin:** Jedes Plugin läuft als WebAssembly-Komponente in Wasmtime mit den Capabilities (`filesystem`, `http` …) und Ressourcengrenzen (Speicher, Zeit) aus `config.yaml` ([ADR 0003](adr/0003-wasm-component-execution.md)).
- **Thumbnails nur aus geschwärzten Bildern:** Ist `privacy-redact` mit `redact_faces` aktiv, entstehen Thumbnails nur aus dem geschwärzten Bild. Schlägt das Schwärzen fehl, gibt es kein Thumbnail. Das Original liefert der Server nie aus ([ADR 0012](adr/0012-redacted-avif-thumbnails.md)).
- **Kennzeichen:** Mit `redact_plates` (Standard) schwärzt `privacy-redact` zusätzlich die OCR-Textbereiche, die wie Kennzeichen aussehen, im selben Bild wie die Gesichter ([ADR 0015](adr/0015-redact-plates-from-ocr.md)).
- **Reihenfolge-Prüfung:** Der Host startet nicht, wenn `thumbnail` vor `privacy-redact` läuft, `face-detection` fehlt oder nach `privacy-redact` läuft, oder – solange `redact_plates` an ist – `ocr-text` fehlt oder nach `privacy-redact` läuft.
- **Neuverarbeitung:** `flagme-host reprocess --all` wendet geänderte Settings (etwa eine stärkere Schwärzung) auf alle erfassten Fotos an und löscht Thumbnails und geschwärzte Bilder, auf die kein Dokument mehr verweist ([ADR 0014](adr/0014-reprocess-full-pipeline.md)).

## Bekannte Einschränkungen

| Bereich | Einschränkung | Stand |
| :--- | :--- | :--- |
| Zugriff | `serve` hat keine Anmeldung, kein TLS und keine Rechteprüfung. Ohne `--bind` lauscht `serve` auf `0.0.0.0` (Standard), also auf allen Netzwerkschnittstellen; dann kann jeder im Netz alle Daten und Thumbnails abrufen. | offen |
| GPS | `fuzz_gps` macht die Koordinaten in `locations` und auf der Karte ungenau. `metadata.raw_tags` bewahrt die Original-Metadaten verlustfrei, also auch die **exakten** EXIF-Werte `GPSLatitude`/`GPSLongitude`, und `GET /api/photos/:id` liefert sie mit aus. | bewusst ([ADR 0001](adr/0001-raw-tags-original-serial-stripping.md)) |
| Dashboard | Dateiname, OCR-Text, Orte und Tags werden per `innerHTML` ohne Entschärfung eingefügt (Cross-Site-Scripting). Text auf einem Foto kann so als Code im Browser landen. | offen |
| Browser-Cache | Thumbnails gehen mit `Cache-Control: private, no-cache` und einem ETag aus dem Inhalt hinaus; der Browser fragt bei jedem Seitenaufruf nach. Eine bereits geöffnete Seite zeigt geänderte Thumbnails erst nach dem Neuladen. | behoben ([#87](https://github.com/Zheng-Bote/wasm_geo-host/issues/87), [ADR 0013](adr/0013-thumbnail-cache-revalidation.md)) |
| Gesichtserkennung | `face-detection` sucht Gesichter in allen vier 90°-Drehungen (0°, 90°, 180°, 270°) mit YuNet (`SCORE_THRESHOLD = 0.7`, [ADR 0018](adr/0018-rotated-face-detection.md)), sodass auch seitlich oder auf dem Kopf liegende Gesichter geschwärzt werden. Gesichter, die der Detektor gar nicht erkennt (z. B. sehr kleine, stark verdeckte, stark unscharfe oder reine Profilgesichter sowie ungünstige Zwischenwinkel), bleiben ungeschwärzt. | teilweise behoben ([#104](https://github.com/Zheng-Bote/wasm_geo-host/issues/104), [ADR 0018](adr/0018-rotated-face-detection.md)); Restrisiko |
| Kennzeichen | `privacy-redact` schwärzt Kennzeichen, die `ocr-text` lesen kann (Text aus 3–10 Buchstaben und Ziffern). Sehr kleine, unscharfe oder verdeckte Kennzeichen bleiben sichtbar; Kennzeichen nur aus Ziffern oder nur aus Buchstaben werden nicht erkannt. | teilweise behoben ([#88](https://github.com/Zheng-Bote/wasm_geo-host/issues/88), [ADR 0015](adr/0015-redact-plates-from-ocr.md)); Restrisiko |
| Neuverarbeitung | Geänderte Plugin-Settings wirken erst nach `flagme-host reprocess --all` (oder `--id <ID>`) auf bereits erfasste Fotos; `media.db` muss nicht gelöscht werden. `reprocess` braucht die Originale am gespeicherten Pfad mit gleichem SHA-256, sonst wird das Foto übersprungen. Bricht eine Stufe ab, bleibt `media.db` unverändert, Dateien früherer Stufen (etwa das geschwärzte Bild) haben aber schon den neuen Inhalt; beide Stände sind geschwärzt. | behoben ([#89](https://github.com/Zheng-Bote/wasm_geo-host/issues/89), [ADR 0014](adr/0014-reprocess-full-pipeline.md)); Restrisiko |
| Externe Quellen | Das Dashboard lädt Tailwind und Leaflet von CDNs und Kartenkacheln von OpenStreetMap; diese Dienste sehen die Aufrufe. | offen |
| Datenablage | `media.db`, `cache/thumbnails` (geschwärzte Bilder und Thumbnails) und `cache/working` liegen unverschlüsselt im Dateisystem. `media.db` enthält in der Tabelle `kv_store` auch den Cache der Plugins: Ortsnamen, Wetterdaten und Hashes der Dateien ([ADR 0017](adr/0017-persistent-kv.md)). Das ist nichts, was nicht auch in den Dokumenten steht; `flagme-host kv clear` leert ihn. | bewusst |
| Arbeitsbilder | `cache/working` enthält je umgewandeltem Foto eine **ungeschwärzte** JPEG-Kopie (ohne EXIF, GPS und XMP, aber mit allen Gesichtern und Kennzeichen). Sie ist so schutzbedürftig wie das Original und wird beim Löschen von Fotos nicht entfernt ([ADR 0011](adr/0011-working-image-pure-rust-decoders.md)). Der Server liefert sie nicht aus. | bewusst; Restrisiko |

## Empfehlungen für den Betrieb

1. `serve` nur mit `--bind 127.0.0.1` starten: ohne `--bind` lauscht `serve` auf `0.0.0.0` (Standard), also auf allen Netzwerkschnittstellen. Für den Zugriff von einem anderen Gerät einen SSH-Tunnel nutzen (`ssh -L 8080:127.0.0.1:8080 <host>`), nicht `0.0.0.0`.
2. Den Port nicht ins Internet weiterleiten und keinen Reverse-Proxy ohne eigene Anmeldung davorsetzen.
3. Nur eigene Fotos und vertrauenswürdige Verzeichnisse verarbeiten.
4. `media.db`, `cache/` und die Ziel-Verzeichnisse von `watch --target-dir` wie die Originalfotos schützen (Dateirechte, verschlüsseltes Volume, Backups). Das gilt besonders für `cache/working` mit den ungeschwärzten Arbeitsbildern; nach dem Löschen von Fotos dort die zugehörigen `<sha256>.working.jpg` von Hand entfernen.
5. Nach einer Änderung der Schwärzung `flagme-host reprocess --all` ausführen und das Dashboard neu laden; eine schon geöffnete Seite zeigt sonst noch die alten Thumbnails.
6. API-Antworten und `media.db` nicht weitergeben: `raw_tags` enthalten die exakten GPS-Daten und weitere Original-Metadaten.
7. Bestände aus Läufen vor ADR 0015 mit `flagme-host reprocess --all` neu verarbeiten, damit auch ihre Kennzeichen geschwärzt werden. Der erkannte Kennzeichentext bleibt in `doc.ocr` und im Volltextindex.

## Sicherheitslücken melden

Sicherheitslücken bitte nicht als öffentliches Issue, sondern über „Report a vulnerability“ (GitHub Security Advisories) im Repository melden.
