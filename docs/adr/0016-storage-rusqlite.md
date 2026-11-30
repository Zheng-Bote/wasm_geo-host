---
status: accepted
date: 2026-11-30
supersedes: []
references:
  - docs/adr/0007-http-client-rust.md
  - docs/adr/0014-reprocess-full-pipeline.md
---

# ADR 0016 — SQLite im Host-Prozess mit rusqlite statt sqlite3-CLI

## Kontext

`Storage` (`crates/host/src/storage.rs`) liest und schreibt `media.db` über das Systemprogramm `sqlite3`. Jede Operation startet einen Prozess (`Command::new("sqlite3")`, `storage.rs:378`). Schreibende Skripte gehen über stdin, Lesezugriffe als Argument, und die Ergebnisse werden aus der Textausgabe zerlegt. Issue #98 nennt die Folgen; arc42 führt das als Risiko 2:

| Bereich              | Befund                                                                                                                                                                                                                                 |
| :------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Laufzeitabhängigkeit | `sqlite3` muss auf dem `PATH` liegen. Version und FTS5-Unterstützung hängen vom System ab. Fehlt das Programm, protokolliert `init_schema` nur, und jedes Speichern scheitert.                                                         |
| SQL als Text         | Werte werden mit `escape_sql` (Verdoppeln von `'`) in SQL eingesetzt, an 87 Stellen. Die Korrektheit hängt an jeder einzelnen Stelle.                                                                                                  |
| Ausgabe zerlegen     | Lesezugriffe trennen Spalten an Tabulatoren und Zeilen an Zeilenumbrüchen und kürzen Leerraum (`trim`). Werte mit Tabulator, Zeilenumbruch oder Leerraum am Rand kommen verändert zurück. Embeddings laufen als Hex-Text durch stdout. |
| Fehler               | Schreibfehler werden aus Exit-Status und stderr erkannt (#91). Lesefehler werden still zu `None` oder einer leeren Liste.                                                                                                              |
| Kosten               | Ein Prozessstart je Aufruf; `load_existing_from_disk` startet vier Prozesse.                                                                                                                                                           |
| Verfassung           | _Strikte Regeln_ 1 verlangt Rust im Produktionscode. Ein externes C-Programm im Speicherpfad liegt außerhalb davon; ADR 0007 hat dasselbe für `curl` gelöst und `sqlite3` als eigenes Thema offen gelassen.                            |

**Prototyp am 2026-11-30** (`rusqlite` 0.43 mit Feature `bundled`, SQLite 3.54.1, Release-Build, macOS, Kopie einer `media.db` aus 0.8.0 mit 26 Fotos):

| Prüfung                                                         | Ergebnis                                                                                                              |
| :-------------------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------------- |
| Schema `migrations/20261125000000_init.sql` auf neuer Datenbank | ok, inklusive FTS5 (`photos_fts`)                                                                                     |
| bestehende `media.db` lesen                                     | ok: 26 Dokumente aus `documents_store` in 1,7 ms, Embedding als 2048-Byte-BLOB, FTS5-`MATCH` mit gebundenem Parameter |
| 100 × Verbindung öffnen, Busy-Timeout setzen, `count(*)`        | 21 ms; mit der `sqlite3`-CLI 461 ms                                                                                   |
| Größe einer eigenständigen Binärdatei                           | ≈ 2,3 MB                                                                                                              |
| `PRAGMA foreign_keys`                                           | **1**. Das `bundled`-SQLite wird mit `SQLITE_DEFAULT_FOREIGN_KEYS=1` gebaut; die CLI liefert 0.                       |

Der letzte Punkt ist entscheidend. Das Schema deklariert `REFERENCES photos(id) ON DELETE CASCADE` für alle Tabellen je Foto, wirksam war das bisher nie. Mit eingeschalteten Fremdschlüsseln löscht `INSERT OR REPLACE INTO photos` beim Ersetzen die alte Zeile und damit per Kaskade alle Kindzeilen des Fotos. Felder, die `save_document` nicht neu schreibt (ADR 0014, „Speichern ergänzt nur“), gingen verloren.

Diese ADR klärt vier Fragen:

1. Welche Bibliothek ersetzt die CLI?
2. Woher kommt die SQLite-Bibliothek?
3. Wie werden Verbindungen verwaltet?
4. Welche Verbindungseinstellungen gelten?

## Varianten

### Frage 1 — Bibliothek

| Variante                                            | Vorteile                                                                                                                                                                                                 | Nachteile                                                                                                                                                           |
| :-------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **A. `rusqlite`**                                   | <ul><li>Synchron; passt zu `Storage`, das heute blockierend arbeitet.</li><li>Gebundene Parameter, Transaktionen, BLOBs, Busy-Timeout eingebaut.</li><li>Weit verbreitet, im Prototyp geprüft.</li></ul> | <ul><li>Bindet C-Code (SQLite) ein.</li></ul>                                                                                                                       |
| **B. `sqlx`**                                       | <ul><li>Asynchron, Migrationen eingebaut; stand in der archivierten Tech Spec `wasm-geo-host`.</li></ul>                                                                                                 | <ul><li>Braucht eine async-Laufzeit in jedem Aufruf von `Storage`; `watch` und `reprocess` arbeiten synchron.</li><li>Mehr Abhängigkeiten.</li></ul>                |
| **C. SQLite-Nachbau in Rust** (z. B. `limbo`/Turso) | <ul><li>Kein C-Code.</li></ul>                                                                                                                                                                           | <ul><li>Noch nicht als stabil freigegeben.</li><li>Nicht geprüft, ob FTS5 (vom Schema genutzt) und bestehende Datenbanken vollständig unterstützt werden.</li></ul> |

### Frage 2 — Herkunft der SQLite-Bibliothek

| Variante                                | Vorteile                                                                                                             | Nachteile                                                                                                                                                                                   |
| :-------------------------------------- | :------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **A. Mitgebaut** (Feature `bundled`)    | <ul><li>Keine Laufzeitvoraussetzung; dieselbe Version und dieselben Optionen (FTS5) auf allen Plattformen.</li></ul> | <ul><li>Längere erste Kompilierung (C-Compiler nötig, der für `ring` ohnehin gebraucht wird).</li><li>Sicherheitsupdates von SQLite kommen nur mit einem Update der Abhängigkeit.</li></ul> |
| **B. System-Bibliothek** (`libsqlite3`) | <ul><li>Updates über das Betriebssystem.</li></ul>                                                                   | <ul><li>Wieder eine Laufzeitvoraussetzung; FTS5 und Version hängen vom System ab.</li></ul>                                                                                                 |

### Frage 3 — Verbindungen

| Variante                                      | Vorteile                                                                                                                                                                  | Nachteile                                                                                                                  |
| :-------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | :------------------------------------------------------------------------------------------------------------------------- |
| **A. Eine Verbindung je Operation**           | <ul><li>Verhält sich wie heute (jeder CLI-Aufruf war eine Verbindung); kein geteilter Zustand zwischen `watch`-Workern.</li><li>Im Prototyp ≈ 0,2 ms je Öffnen.</li></ul> | <ul><li>Schema wird je Verbindung neu gelesen; bei sehr vielen kleinen Abfragen messbar.</li></ul>                         |
| **B. Eine Verbindung je `Storage` mit Mutex** | <ul><li>Kein wiederholtes Öffnen.</li></ul>                                                                                                                               | <ul><li>Serialisiert alle Zugriffe im Prozess, auch Lesezugriffe von `serve`.</li><li>Mehr Zustand in `Storage`.</li></ul> |

### Frage 4 — Verbindungseinstellungen

Fremdschlüssel, Journal-Modus und Busy-Timeout bestimmen das Verhalten der bestehenden Datenbanken. Es gibt nur die Wahl, das bisherige Verhalten **ausdrücklich** festzuschreiben, oder es zu ändern (Fremdschlüssel an, WAL). Eine Änderung verändert, welche Zeilen beim Speichern bleiben (siehe Prototyp) und welche Dateien neben `media.db` entstehen (`-wal`, `-shm`).

## Entscheidung

1. **`rusqlite` (1A).** `Storage` nutzt ausschließlich `rusqlite`. `Command::new("sqlite3")` und `escape_sql` entfallen; es gibt keinen Rückfall auf die CLI und keinen zweiten Pfad (wie ADR 0003 und ADR 0007).
2. **Mitgebaut (2A).** Feature `bundled`. Die SQLite-Version steht damit im `Cargo.lock` und wird mit den übrigen Abhängigkeiten aktualisiert.
3. **Eine Verbindung je Operation (3A).** Schreibende Operationen öffnen mit `READ_WRITE | CREATE`, lesende mit `READ_ONLY`. Eine fehlende Datenbank wird nur von `init_schema` und von schreibenden Operationen angelegt, nie von einer Leseabfrage. Variante 3B ist eine spätere Optimierung, falls Messungen sie verlangen.
4. **Bisheriges Verhalten festschreiben (Frage 4).** Jede Verbindung setzt:
   - `PRAGMA foreign_keys = OFF`, wie die CLI. Das Schema bleibt unverändert; die Klauseln `ON DELETE CASCADE` bleiben wirkungslos, wie bisher;
   - Busy-Timeout 10 s (`BUSY_TIMEOUT_MS`, #91);
   - Journal-Modus unverändert (`DELETE`, der Standard). WAL ist eine eigene Entscheidung.

   Schreibende Operationen laufen in einer Transaktion mit `BEGIN IMMEDIATE` (`TransactionBehavior::Immediate`), wie heute.

5. **Gebundene Parameter.** Alle Werte gehen als Parameter (`?1` …) in die Abfragen, auch der Suchbegriff von FTS5-`MATCH`. Tabellennamen bleiben Konstanten im Code. Embeddings werden als BLOB geschrieben und gelesen, nicht als Hex-Text.
6. **Fehlervertrag.**
   - Schreiben (`save_document`, `replace_document`) wie #91: bei jedem Fehler wird nichts gespeichert, Rückgabe `Err` mit der Meldung von SQLite.
   - `init_schema` gibt `Err` zurück, wenn die Datenbank nicht geöffnet oder das Schema nicht angelegt werden kann (heute nur eine Warnung).
   - Lesezugriffe mit `Result` geben den Fehler zurück. Lesezugriffe mit `Option` oder ohne Rückgabe (`load_existing_from_disk`, `get_embedding`, `document_id_for_sha256`) behalten ihre Signatur und protokollieren den Fehler als Warnung, statt ihn still zu verschlucken.
7. **Datei und Schema bleiben gleich.** Eine `media.db` aus 0.8.0 wird ohne Migration weiterverwendet, und eine Datenbank des neuen Hosts bleibt mit der `sqlite3`-CLI lesbar. Die CLI ist nur noch ein optionales Werkzeug für Abfragen von Hand (README, Deployment Guide).

Die Umsetzung folgt als Feature `storage-rusqlite` mit PRD und Tech Spec. Das Tech Spec misst Laufzeit von `watch --once` und `reprocess` sowie die Größe des Host-Binarys vor und nach dem Wechsel.

## Konsequenzen

**Positiv**

- Kein externes Programm mehr zur Laufzeit; `sqlite3` ist keine Voraussetzung mehr. Damit ist arc42-Risiko 2 erledigt.
- Kein SQL aus Text mit Benutzerdaten mehr; Dateinamen, OCR-Text und Tags kommen unverändert zurück, auch mit Tabulator, Zeilenumbruch oder Leerraum am Rand.
- Lesefehler werden sichtbar, `init_schema` scheitert erkennbar.
- Deutlich weniger Kosten je Datenbankzugriff (Prototyp: etwa Faktor 20).
- Die Tests brauchen die CLI nicht mehr; sie prüfen `media.db` mit `rusqlite`.

**Negativ**

- Neue Abhängigkeiten `rusqlite` und `libsqlite3-sys` mit dem C-Code von SQLite (Public Domain). Wie `ring` in ADR 0007 ist das eine geprüfte Bibliothek, nicht Projektcode; _Strikte Regeln_ 1 betrifft den Code des Projekts.
- Das Host-Binary wird größer (Prototyp ≈ 2,3 MB eigenständig); die erste Kompilierung dauert länger.
- Sicherheitsupdates von SQLite kommen nur mit einem Update von `rusqlite`/`libsqlite3-sys`, nicht über das Betriebssystem.
- Die Fremdschlüssel im Schema bleiben wirkungslos. Wer sie einschalten will, muss vorher `save_document` und `replace_document` darauf prüfen (eigenes ADR).
- Fehlertexte ändern sich (Meldungen von SQLite statt stderr der CLI); Tests, die sie prüfen, werden angepasst.

**Verfassung**

- Keine Regel ändert sich. Die Entscheidung setzt _Strikte Regeln_ 1 für den Speicherpfad um.
