---
feature: thumbnail-cache-revalidation
status: archived
archive-after:
touches:
  - crates/host/src/server.rs
  - crates/host/tests/**
  - README.md
  - CHANGELOG.md
  - docs/security_de.md
release: 0.7.0
---

# PRD — Thumbnails zeigen nach Neuverarbeitung den aktuellen Stand (`thumbnail-cache-revalidation`)

## Problem

Nach einer Änderung der Schwärzung (z. B. `privacy-redact.style` von `blackout` auf `blur`) und erneuter Verarbeitung zeigt das Dashboard weiterhin die alten Thumbnails aus dem Browser-Cache. Öffnet man dasselbe Bild im neuen Tab, erscheint der aktuelle Stand (Issue #87, gemeldet vom Maintainer am 2026-11-29 mit `config_mac-studio_32GB.yaml`).

Die Datei auf der Platte war korrekt geblurrt (`cache/thumbnails/4cf633bf73b93ff8_512.avif`, `doc_36931b943728`, `redacted_2_faces_via_blur`). Ursachen (ADR 0013, Kontext):

- `GET /api/photos/:id/thumbnail/:size` sendet `Cache-Control: private, max-age=86400`; der Browser fragt 24 h lang nicht nach;
- URL und ETag bleiben nach einer Neuverarbeitung gleich, weil das ETag (`cache_key`) nur aus Quellpfad und Größe entsteht;
- `If-None-Match` wird ignoriert.

Damit kann ein veraltetes, schwächer oder gar nicht geschwärztes Thumbnail bis zu 24 h sichtbar bleiben.

## Ziel

Nach einer Neuverarbeitung zeigt das Dashboard beim nächsten Seitenaufruf das aktuelle Thumbnail. Unveränderte Thumbnails werden nicht erneut übertragen.

## Nutzer

- **Entwickler und Maintainer**, die Plugin-Einstellungen ändern und das Ergebnis im Dashboard prüfen.

## Umfang

Nach ADR 0013, Variante A, nur im Server (`crates/host/src/server.rs`, `get_photo_thumbnail`):

- **ETag aus dem Inhalt:** starkes ETag aus dem SHA-256 der ausgelieferten Bytes, die ersten 32 Hex-Zeichen in Anführungszeichen;
- **`Cache-Control: private, no-cache`** statt `private, max-age=86400`;
- **`304 Not Modified`** ohne Body, wenn `If-None-Match` das aktuelle ETag enthält. Erkannt werden eine Liste mit Kommas, das Präfix `W/` und `*`. Die `304`-Antwort trägt `ETag` und `Cache-Control`;
- sonst `200` mit den aktuellen Bytes, `Content-Type`, `ETag` und `Cache-Control`;
- **Dokumentation:** README-Abschnitt 7 (Endpunkt), CHANGELOG, `docs/security_de.md` (Zeile Browser-Cache und Empfehlung 5).

## Nicht-Ziele

- **Keine Änderung** am Plugin `thumbnail`, an `cache_key`, an Dateinamen, an WIT, am Modell oder an der Oberfläche.
- **Keine Aktualisierung innerhalb einer schon geöffneten Seite.** Ein bereits geladenes Bild kann der Browser bis zum Neuladen der Seite weiterverwenden.
- **Keine Neuverarbeitung** bereits erfasster Fotos (Issue #89).
- **Keine Änderung** an `404`, `Content-Type` und dem Verbot von Original und Ersatzbild (ADR 0012).
- **Keine Caching-Änderung** an anderen Endpunkten.

## Akzeptanzkriterien

- **AC-1** Ändern sich die Bytes einer Thumbnail-Datei (bei gleichem Dokument, gleicher Größe und gleichem Pfad), ändert sich das `ETag` der Antwort.
- **AC-2** Bei unveränderten Bytes bleibt das `ETag` gleich. Es hat die Form `"<32 Hex-Zeichen>"` und entspricht dem Anfang des SHA-256 der ausgelieferten Bytes.
- **AC-3** Eine Anfrage mit `If-None-Match` gleich dem aktuellen ETag ergibt `304` ohne Body, mit `ETag` und `Cache-Control`. Das gilt auch für eine Liste, die das ETag enthält, für die Form mit `W/` und für `*`.
- **AC-4** Eine Anfrage mit einem anderen `If-None-Match` (z. B. dem ETag vor einer Änderung) oder ohne den Header ergibt `200` mit den aktuellen Bytes.
- **AC-5** Jede Antwort mit `200` oder `304` trägt `Cache-Control: private, no-cache`; `max-age` kommt nicht mehr vor.
- **AC-6** `404` ohne Thumbnail-Datei und `Content-Type` nach Datei bleiben wie in redacted-avif-thumbnails AC-5; deren Tests bleiben grün (mit angepasstem `Cache-Control`).
- **AC-7** README-Abschnitt 7, CHANGELOG und `docs/security_de.md` nennen das neue Verhalten; ADR 0013 ist verlinkt.
