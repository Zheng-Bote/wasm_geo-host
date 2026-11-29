---
status: accepted
date: 2026-11-29
supersedes: []
references:
  - docs/adr/0012-redacted-avif-thumbnails.md
---

# ADR 0013 — Thumbnails: Inhalts-ETag und Revalidierung statt max-age

## Kontext

ADR 0012 (Entscheidung 7) legt für `GET /api/photos/:id/thumbnail/:size` `Cache-Control: private, max-age=86400` fest. Als `ETag` sendet der Server `thumb.cache_key`.

Am 2026-11-29 zeigte das Dashboard nach einem Wechsel von `privacy-redact.style` auf `blur` und erneuter Verarbeitung weiterhin schwarze Balken über den Gesichtern. Im neuen Tab erschien dasselbe Thumbnail korrekt geblurrt (Issue #87). Ursachen:

- **Gleiche URL:** Die Dokument-ID stammt aus dem SHA-256 der Originaldatei, die Größe heißt weiter `medium`. Nach einer Neuverarbeitung bleibt die URL gleich.
- **Gleiches ETag:** `cache_key` ist ein Hash aus dem Pfad des Quellbilds (`cache/thumbnails/<id>.redacted.jpg`) und der Größe, nicht aus dem Inhalt. ETag und Dateiname ändern sich nicht, wenn sich die Schwärzung ändert.
- **Keine Nachfrage:** Mit `max-age=86400` verwendet der Browser das Bild bis zu 24 h, ohne den Server zu fragen.
- **Keine Revalidierung:** Der Server ignoriert `If-None-Match` und schickt immer die ganze Datei.

Damit gilt die Zusage aus ADR 0012 („keine Vorschau zeigt ein ungeschwärztes Gesicht, auch nicht über den Browser-Cache“) nicht, sobald sich Thumbnails eines bereits angezeigten Fotos ändern. Zum Beispiel, wenn eine Konfiguration korrigiert wird, die vorher nicht geschwärzt hat.

Das Dashboard ist eine Entwicklerhilfe (README, Abschnitt 7). Thumbnails sind klein (AVIF, bei 1024 px etwa 30–75 KB) und werden meist lokal abgerufen.

## Varianten

| Variante                                                                                            | Vorteile                                                                                                                                                                                                                     | Nachteile                                                                                                                                                                  |
| :-------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **A. ETag aus dem Inhalt, `Cache-Control: private, no-cache`, `304` bei passendem `If-None-Match`** | <ul><li>Nur der Server ändert sich; Plugin, Modell und Oberfläche bleiben.</li><li>Jede Änderung der Bytes ändert das ETag, egal wodurch.</li><li>Unveränderte Thumbnails kosten nur eine kurze Anfrage ohne Body.</li></ul> | <ul><li>Eine Anfrage je Bild und Seitenaufruf.</li><li>Der Server hasht die Datei bei jeder Anfrage (wenige KB, vernachlässigbar).</li></ul>                               |
| B. Version in der URL (`?v=<inhalt>`), `immutable`                                                  | <ul><li>Keine Anfrage für bekannte Bilder.</li></ul>                                                                                                                                                                         | <ul><li>Dokument-JSON, Oberfläche und eventuell `thumbnail` (Dateinamen) ändern sich.</li><li>Inhaltsbasierte Dateinamen lassen alte Dateien liegen (Issue #89).</li></ul> |
| C. ETag aus Größe und Änderungszeit, `no-cache`                                                     | <ul><li>Kein Hashen.</li></ul>                                                                                                                                                                                               | <ul><li>Grobe Zeitauflösung auf manchen Dateisystemen; Kopien behalten die Zeit; gleiche Größe ist bei AVIF möglich.</li></ul>                                             |
| D. `Cache-Control: no-store`                                                                        | <ul><li>Einfachste Regel.</li></ul>                                                                                                                                                                                          | <ul><li>Jeder Aufruf lädt jedes Bild vollständig.</li></ul>                                                                                                                |

## Entscheidung

Variante A. Sie ersetzt in ADR 0012, Entscheidung 7 die Zeile „`Cache-Control` ist `private, max-age=86400`“; alle anderen Entscheidungen aus ADR 0012 gelten weiter.

1. **ETag aus dem Inhalt.** Das `ETag` eines Thumbnails ist ein starkes ETag aus dem SHA-256 der ausgelieferten Bytes, als die ersten 32 Hex-Zeichen in Anführungszeichen. `thumb.cache_key` wird dafür nicht mehr verwendet.
2. **Immer nachfragen.** `Cache-Control` ist `private, no-cache`. Der Browser darf das Bild speichern, muss vor jeder Verwendung aber beim Server nachfragen.
3. **Revalidierung.** Enthält `If-None-Match` das aktuelle ETag (auch als Liste, mit `W/`-Präfix oder als `*`), antwortet der Server mit `304 Not Modified` ohne Body, mit `ETag` und `Cache-Control`. Sonst kommt `200` mit den aktuellen Bytes.
4. **Unverändert:** `404` ohne Thumbnail-Datei, kein Rückfall auf Original oder Ersatzbild, `Content-Type` nach Datei (ADR 0012).

## Konsequenzen

**Positiv**

- Nach einer Neuverarbeitung zeigt der nächste Seitenaufruf das aktuelle Thumbnail. Ein veraltetes, schwächer oder nicht geschwärztes Bild bleibt nicht bis zu 24 h sichtbar.
- Unveränderte Thumbnails werden nicht erneut übertragen.
- Keine Änderung an WIT, Modell, Plugins oder Oberfläche.

**Negativ**

- Je Bild und Seitenaufruf eine Anfrage an den Server, auch wenn sich nichts geändert hat.
- Innerhalb einer bereits geöffneten Seite kann der Browser ein schon geladenes Bild ohne Nachfrage weiterverwenden (Liste der verfügbaren Bilder im HTML-Standard). Erst ein Neuladen der Seite zeigt den neuen Stand.

Keine Verfassungsregel ändert sich.
