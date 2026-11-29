---
status: accepted
date: 2026-11-29
supersedes: []
references:
  - docs/adr/0011-working-image-pure-rust-decoders.md
  - docs/adr/0012-redacted-avif-thumbnails.md
  - docs/adr/0013-thumbnail-cache-revalidation.md
---

# ADR 0014 — Neuverarbeitung: ganze Pipeline aus dem Original, Dokument ersetzen

## Kontext

Geänderte Plugin-Settings wirken nur auf neu erfasste Fotos. `watch` überspringt Dateien, deren SHA-256 schon in `media.db` steht (`document_id_for_sha256`). Um z. B. `privacy-redact.style` von `blackout` auf `blur` umzustellen, müssen heute `media.db` und `cache/thumbnails` gelöscht und alle Fotos neu importiert werden (Issue #89, 2026-11-29).

Der Code zeigt zwei Hürden:

- **Plugins ändern Felder anderer Stufen.** `privacy-redact` rundet `doc.location` direkt auf `gps_decimal_places` Stellen. Das gespeicherte Dokument enthält danach nur die gerundeten Koordinaten. Ein Neulauf von `privacy-redact` allein würde sie erneut runden; eine höhere Genauigkeit (z. B. 2 → 4 Stellen) ist so nicht erreichbar. Welche Stufe welche Felder liest und schreibt, ist nirgends beschrieben; Plugins kennen einander nicht (Verfassung, Architektur 3).
- **Speichern ergänzt nur.** `Storage::save_document` schreibt Zeilen nur für Felder mit Inhalt. Ein leeres oder fehlendes Feld lässt alte Zeilen und den Speicher-Cache stehen. Beispiel: Erzeugt ein Neulauf wegen `face_redaction: failed` keine Thumbnails (ADR 0012, fail closed), blieben die alten Thumbnails in `thumbnails` und würden weiter ausgeliefert. Das SQL läuft außerdem ohne Transaktion, Fehler von `sqlite3` werden nicht geprüft.

## Varianten

| Variante                                                                            | Vorteile                                                                                                                                                                                                    | Nachteile                                                                                                                                                                                 |
| :---------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **A. Ganze Pipeline aus dem Original, gespeichertes Dokument vollständig ersetzen** | <ul><li>Ergebnis wie bei einem Neuimport, für jede Settings-Änderung korrekt.</li><li>Kein Wissen darüber nötig, welche Stufe welche Felder nutzt.</li><li>Nutzt `Pipeline::process` unverändert.</li></ul> | <ul><li>Auch teure, unveränderte Stufen (AI-Tagging, OCR, AVIF) laufen erneut.</li><li>Das Original muss am gespeicherten Pfad liegen.</li></ul>                                          |
| B. Nur gewählte Plugins (plus abhängige) auf dem gespeicherten Dokument             | <ul><li>Schnell.</li></ul>                                                                                                                                                                                  | <ul><li>Falsch bei Stufen, die Felder anderer Stufen ändern (GPS).</li><li>Der Host bräuchte eine Liste, welche Stufe welche Felder liest und schreibt, und müsste sie pflegen.</li></ul> |
| C. Wie A, aber gewählte Stufen auslassen und ihr gespeichertes Ergebnis übernehmen  | <ul><li>Spart teure Stufen.</li></ul>                                                                                                                                                                       | <ul><li>Braucht dieselbe Feld-Zuordnung wie B; Mischstände sind möglich (z. B. Tags aus einem anderen Arbeitsbild).</li></ul>                                                             |

## Entscheidung

Variante A.

1. **Neuer Befehl** `flagme-host reprocess`. Er verarbeitet bereits erfasste Fotos erneut mit der aktuellen Konfiguration. Ausgewählt werden alle Fotos oder einzelne IDs.
2. **Quelle ist das Original** am gespeicherten Pfad (`file.path`). Die Dokument-ID bleibt. Fehlt die Datei oder passt ihr SHA-256 nicht mehr zum gespeicherten, bleibt das Foto unverändert und wird gemeldet.
3. **Ganze Pipeline.** Das Foto läuft wie beim Import durch alle Stufen in der konfigurierten Reihenfolge, ausgehend von einem neuen Dokument mit den gespeicherten Dateiangaben. Es gibt keine Auswahl einzelner Plugins.
4. **Ersetzen statt Ergänzen.** Das Speichern nach einer Neuverarbeitung entfernt zuerst alle Zeilen des Fotos in den Tabellen je Foto und schreibt dann das neue Dokument, in **einer** Transaktion. Der Speicher-Cache wird ebenso ersetzt. Schlägt die Transaktion fehl, bleibt der alte Stand und das Foto zählt als fehlgeschlagen.
5. **Fehler einer Stufe** (Pipeline bricht ab): Das gespeicherte Dokument in `media.db` bleibt unverändert, und der Befehl löscht keine Datei. Dateien, die Plugins vor dem Abbruch an ihren festen Pfaden geschrieben haben (z. B. das geschwärzte Bild), behalten den neuen Inhalt. Ein erfolgreicher Lauf mit fail closed (`face_redaction: failed`, keine Thumbnails) ist dagegen ein gültiges Ergebnis und ersetzt den alten Stand; alte Thumbnails verschwinden.
6. **Aufräumen.** Nach dem Ersetzen löscht der Befehl Thumbnail-Dateien und geschwärzte Bilder, die das alte Dokument referenzierte und die kein gespeichertes Dokument mehr referenziert.
7. **Später möglich:** Variante C oder ein Hash der Settings je Ergebnis (`--stale`) brauchen eine eigene Entscheidung.

## Konsequenzen

**Positiv**

- Jede Settings-Änderung lässt sich auf den Bestand anwenden, ohne `media.db` zu löschen. Nicht gewählte Fotos bleiben unberührt.
- Ein Foto, dessen Schwärzung jetzt fehlschlägt, zeigt keine alten Thumbnails mehr.
- Das ersetzende Speichern ist eine Transaktion; Teilstände in `media.db` entfallen.

**Negativ**

- Die Laufzeit entspricht einem Neuimport des Bestands.
- Fotos ohne erreichbares Original lassen sich nicht neu verarbeiten.
- Nach einem Abbruch können Anzeige-Dateien schon den neuen Stand haben, während `media.db` noch den alten beschreibt. Beide sind nach den jeweils gültigen Settings geschwärzt; ein Zwischenordner für alle Plugin-Ausgaben wäre eine eigene Entscheidung.
- `Storage` erhält einen zweiten Speicherweg (ersetzen) neben dem bisherigen (ergänzen).

Keine Verfassungsregel ändert sich.
