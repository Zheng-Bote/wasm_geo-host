---
status: accepted
date: 2026-11-30
supersedes: []
references:
  - docs/adr/0014-reprocess-full-pipeline.md
  - docs/adr/0016-storage-rusqlite.md
---

# ADR 0017 — Persistenter KV-Speicher in media.db

## Kontext

Die Capability `kv` (`kv-get`/`kv-set` in `wit/media-plugin.wit`) ist eine `HashMap` im Arbeitsspeicher (`PluginRuntime.kv_store`, `crates/host/src/runtime.rs:21`). Ihr Inhalt geht mit dem Prozess verloren (Issue #99, arc42-Risiko 3). Alle sieben Profile geben `kv` an drei Plugins:

| Plugin           | Schlüssel                                      | Inhalt                                            | hängt ab von                                                                                                                                     |
| :--------------- | :--------------------------------------------- | :------------------------------------------------ | :----------------------------------------------------------------------------------------------------------------------------------------------- |
| `weather-enrich` | `weather:<lat>:<lon>:<YYYY-MM-DD-HH>`          | `WeatherInfo` aus dem Open-Meteo-Archiv           | Endpunkt (`endpoint`); die Koordinaten-Genauigkeit steckt im Schlüssel                                                                           |
| `reversegeo`     | `geo:<lat>:<lon>`                              | fertige Ortsnamen (`LocationInfo`)                | eingebettetes GeoNames-Verzeichnis (ADR 0005/0006/0008), `city_radius_km`, `offline_lookup`, `online_lookup`, `nominatim_url`, `accept_language` |
| `duplicate`      | `sha256:<hash>`, `phash:<hash>`, `phash:index` | Foto-ID je Hash; Index aller pHashes als ein Wert | nur vom Bestand der Bibliothek                                                                                                                   |

Daraus folgen vier Befunde:

1. **Wiederholte Abfragen.** Nach jedem Neustart von `watch` und bei jedem `process`/`reprocess` fragt `weather-enrich` das Open-Meteo-Archiv erneut ab.
2. **Ein dauerhafter Cache kann veralten.** Heute ist der Neustart die einzige Invalidierung. Wird der Speicher dauerhaft, liefert `reversegeo` nach einer Änderung von `city_radius_km` oder einem neuen Ortsverzeichnis die alten Namen. Auch `flagme-host reprocess --all`, das gerade geänderte Settings anwenden soll (ADR 0014), bekäme die alten Ergebnisse.
3. **Gemeinsamer Namensraum.** Die Schlüssel sind nicht nach Plugin getrennt. Jedes Plugin mit `kv` kann die Einträge der anderen lesen und überschreiben. Im Arbeitsspeicher eines Laufs ist das ein kleines Risiko; dauerhaft gespeichert wird es größer.
4. **Duplikatindex.** `duplicate` hält im KV-Speicher einen Index der Fotos. Dauerhaft gespeichert erkennt es Duplikate über Läufe hinweg; das ist gewollt. Der Index gehört aber zu genau einer Bibliothek (`media.db`). Wird `media.db` gelöscht, während der Index bleibt, meldet `duplicate` Fotos, die es nicht mehr gibt.

Diese ADR klärt fünf Fragen:

1. Wo liegt der Speicher?
2. Wie werden die Plugins getrennt?
3. Wann ist ein Eintrag gültig?
4. Welche Grenzen gelten?
5. Wie leert man den Speicher?

## Varianten

### Frage 1 — Ort

| Variante                                 | Vorteile                                                                                                                                                                                                                                  | Nachteile                                                                                                                      |
| :--------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------- |
| **A. Tabelle `kv_store` in `media.db`**  | <ul><li>Lebt und stirbt mit der Bibliothek: Wer `media.db` löscht, löscht auch den Duplikatindex (Befund 4).</li><li>Eine Datei, eine Sicherung; dieselbe `rusqlite`-Anbindung, Sperren und Wartezeit wie `Storage` (ADR 0016).</li></ul> | <ul><li>Erweitert das Schema um eine Tabelle.</li><li>Cache-Daten vergrößern die Bibliotheksdatei.</li></ul>                   |
| **B. Eigene Datei, z. B. `cache/kv.db`** | <ul><li>Leicht getrennt zu löschen.</li></ul>                                                                                                                                                                                             | <ul><li>Zwei Dateien müssen zusammenpassen; Befund 4 bleibt bestehen.</li><li>Ein zweiter Pfad in der Konfiguration.</li></ul> |

### Frage 2 — Trennung der Plugins

| Variante                                 | Vorteile                                                                                                                                                                      | Nachteile                                                                                            |
| :--------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------- |
| **A. Der Host trennt nach Plugin-Namen** | <ul><li>Die WIT-Schnittstelle bleibt gleich; kein Plugin muss geändert werden.</li><li>Kein Plugin kann Einträge eines anderen lesen oder schreiben (_Security_ 1).</li></ul> | <ul><li>Plugins können keine Daten mehr über den KV-Speicher teilen. Heute tut das keines.</li></ul> |
| **B. Gemeinsamer Namensraum wie heute**  | <ul><li>Nichts zu ändern.</li></ul>                                                                                                                                           | <ul><li>Befund 3 bleibt.</li></ul>                                                                   |

### Frage 3 — Gültigkeit

| Variante                                                          | Vorteile                                                                                                                                                                                                                                                   | Nachteile                                                                                                                                                                                                                                                                |
| :---------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **A. Unbegrenzt**                                                 | <ul><li>Einfach; maximale Ersparnis.</li></ul>                                                                                                                                                                                                             | <ul><li>Befund 2: veraltete Orte nach Änderungen von Settings oder Ortsverzeichnis; `reprocess` wirkt für `reversegeo` nicht mehr.</li></ul>                                                                                                                             |
| **B. Generation aus Plugin-Version und Settings** (Fingerabdruck) | <ul><li>Ändern sich die Version der Komponente oder ihre Settings, sieht das Plugin einen leeren Speicher. Damit gibt es nie ein veraltetes Ergebnis, und `reprocess` wirkt wie heute.</li><li>Kein Plugin muss etwas über Invalidierung wissen.</li></ul> | <ul><li>Jede neue Version leert den Speicher. Für `weather-enrich` (Archivdaten) und den Duplikatindex ist das unnötig; der Duplikatindex baut sich erst wieder auf.</li><li>Ein Profilwechsel mit anderen Settings verwirft die Einträge des anderen Profils.</li></ul> |
| **C. Ablaufzeit (TTL) je Plugin in `config.yaml`**                | <ul><li>Fein einstellbar.</li></ul>                                                                                                                                                                                                                        | <ul><li>Löst Befund 2 nicht: Innerhalb der TTL bleiben Einträge veraltet.</li><li>Mehr Konfiguration.</li></ul>                                                                                                                                                          |

### Frage 4 — Grenzen

Ein Wert ist heute unbegrenzt. Der pHash-Index von `duplicate` wächst um etwa 35 Byte je Foto, also etwa 3,5 MB bei 100.000 Fotos. Ohne Grenze kann ein Plugin die Datenbank beliebig füllen; das berührt _Security_ 3 (begrenzte Ressourcen).

### Frage 5 — Leeren

Ohne `sqlite3` (ADR 0016) braucht es einen Weg, den Speicher ohne Zusatzprogramm zu leeren: einen Unterbefehl, oder das Löschen von `media.db`, das aber die Bibliothek mitnimmt.

## Entscheidung

1. **Tabelle in `media.db` (1A).** Neue Migration `migrations/20261130000000_kv_store.sql`:

   ```sql
   CREATE TABLE IF NOT EXISTS kv_store (
       plugin     TEXT NOT NULL,
       generation TEXT NOT NULL,
       key        TEXT NOT NULL,
       value      TEXT NOT NULL,
       updated_at TEXT NOT NULL,
       PRIMARY KEY (plugin, key)
   );
   ```

   `init_schema` wendet beide Migrationen an. Ältere Hosts ignorieren die zusätzliche Tabelle.

2. **Trennung nach Plugin (2A).** Der Host setzt `plugin` aus dem konfigurierten Namen. Ein Plugin sieht nur seine eigenen Einträge. WIT und Plugins bleiben unverändert.
3. **Generation (3B).** `generation` ist der SHA-256, gekürzt auf 16 Hex-Zeichen, über die `version` der Komponente und die nach Schlüssel sortierten Settings des Plugins aus `config.yaml`.
   - `kv-get` liefert einen Eintrag nur, wenn seine Generation die aktuelle ist; sonst `None`.
   - `kv-set` schreibt mit der aktuellen Generation (Upsert).
   - Beim Start von `PluginRuntime` löscht der Host die Einträge jedes geladenen Plugins mit anderer Generation. Damit wächst der Speicher nicht über veraltete Einträge.
   - Weitere Invalidierung gibt es nicht, auch keine Ablaufzeit (Variante C ist eine spätere Erweiterung).
4. **Grenzen.** Ein Schlüssel hat höchstens 1 KiB, ein Wert höchstens 8 MiB. Überschreitungen liefern `Err(PluginError::Io)` mit der Grenze; der alte Wert bleibt. Pro Plugin gibt es keine Gesamtgrenze, weil Befund 2 durch die Generation begrenzt ist.
5. **Leeren per Unterbefehl.** `flagme-host kv clear [--plugin <NAME>] [--config <CONFIG>]` löscht alle Einträge bzw. die eines Plugins und meldet die Anzahl. `reprocess` leert den Speicher **nicht**: Für veränderte Settings sorgt die Generation, und der Duplikatindex soll bleiben.
6. **Zugriff.** Jeder Aufruf öffnet eine Verbindung mit den Einstellungen aus ADR 0016 (Wartezeit 10 s, Fremdschlüssel aus). `kv-set` läuft in einer eigenen Transaktion. Ein Datenbankfehler wird zu `Err(PluginError::Io)`. Die Plugins behandeln das schon heute wie einen fehlenden Cache-Eintrag.

Die Umsetzung folgt als Feature `persistent-kv` mit PRD.

## Konsequenzen

**Positiv**

- `weather-enrich` fragt einen Ort und eine Stunde nur einmal je Generation ab, auch über Neustarts hinweg.
- `duplicate` erkennt Duplikate über Läufe hinweg, solange Version und Settings gleich bleiben. Der Index gehört zur Bibliothek und verschwindet mit ihr.
- Veraltete Ergebnisse sind ausgeschlossen: Neue Settings, eine neue Version oder ein neues Ortsverzeichnis (kommt mit einer neuen Version) ergeben eine neue Generation. `reprocess` verhält sich wie heute.
- Plugins sind voneinander getrennt; Werte sind begrenzt.

**Negativ**

- Jede neue Version und jeder Profilwechsel mit anderen Settings leert den Speicher der betroffenen Plugins. Der Duplikatindex erkennt danach nur Duplikate neu importierter oder neu verarbeiteter Fotos. Wer den Index vollständig haben will, führt `reprocess --all` aus.
- Zwei Prozesse mit unterschiedlichen Settings auf derselben `media.db` verwerfen beim Start gegenseitig ihre Einträge.
- `media.db` enthält Cache-Daten: Wetter, Ortsnamen und Hashes. Sie sind nicht schutzbedürftiger als die Dokumente selbst; `docs/security_de.md` nennt sie.
- Schemaerweiterung um `kv_store`; die Fremdschlüssel bleiben aus (ADR 0016).
- Unverändert und nicht Teil dieser ADR: `kv-get` und `kv-set` sind zwei getrennte Aufrufe. Der Index von `duplicate` kann bei parallelen Workern eine Zeile verlieren, wie heute im Arbeitsspeicher.

**Verfassung**

- Keine Regel ändert sich. _Security_ 1–2 werden gestärkt (Trennung je Plugin; `kv` bleibt eine ausdrückliche Freigabe), _Security_ 3 durch die Größengrenzen.
