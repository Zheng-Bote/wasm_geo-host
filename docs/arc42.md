---
status: active
release: 0.9.0
---
<!--
Gliederung: arc42-Template 9.1, © Dr. Peter Hruschka, Dr. Gernot Starke und Mitwirkende, https://arc42.org
Lizenz: Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0), https://creativecommons.org/licenses/by-sa/4.0/
Geändert: deutsche Übersetzung der Gliederung, Hilfetexte gekürzt (SDD Studio, ADR 0006). Der Inhalt, den das Projekt einträgt, gehört dem Projekt.
-->

# Architekturdokumentation — wasm_geo-host

Gliederung nach dem [arc42](https://arc42.org)-Template 9.1 (© Dr. Peter Hruschka, Dr. Gernot Starke und Mitwirkende), lizenziert unter [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/); deutsche Fassung der Gliederung. `release:` im Kopf nennt den Stand, den diese Seite beschreibt. Diagramme als D2-Quellen und C4-Modell (Structurizr) in `docs/architecture/` (ADR 0020).

# Einführung und Ziele {#section-introduction-and-goals}

## Aufgabenstellung {#_requirements_overview}

WASM Geo Host (`flagme-host`) ist eine erweiterbare Medienverarbeitungsplattform in Rust. Sie reicht Fotos als `UnifiedDocument` durch eine konfigurierbare Pipeline von Plugins und speichert das Ergebnis in SQLite (Quelle: `docs/archive/prd/wasm-geo-host.md:26`).

Die Plugins in Release 0.9.0 und ihre Aufgaben (Quelle: `README.md`, Abschnitt *Included Plugins*):

| Plugin | Aufgabe |
|---|---|
| `metadata` | EXIF, IPTC, XMP |
| `image-convert` | Arbeitsbild: JPEG, PNG, TIFF, BMP, WebP, HEIC/HEIF und AVIF als aufrechtes JPEG für alle Bild-Plugins, Decoder in reinem Rust im Gast (ADR 0011, seit 0.5.0) |
| `reversegeo` | Ortsnamen offline (eingebettetes GeoNames-Ortsverzeichnis, seit 0.3.0) und online |
| `countryflag` | ISO-3166-Daten |
| `thumbnail` | Vorschaubilder als AVIF, nur aus geschwärzten Bildern, am Ende der Pipeline (ADR 0012, seit 0.5.0) |
| `duplicate` | SHA-256 und dHash |
| `timeline` | Aufnahmezeit |
| `weather-enrich` | historisches Wetter |
| `privacy-redact` | Schwärzung von Gesichtern und Kennzeichen (Kennzeichen aus den Textregionen von `ocr-text`, ADR 0015, seit 0.8.0), GPS-Unschärfe, Seriennummern |
| `face-detection` | Gesichtserkennung mit dem eingebetteten Modell YuNet über `rten` im Gast (ADR 0009, seit 0.4.0) |
| `ocr-text` | Texterkennung mit den eingebetteten Modellen PaddleOCR PP-OCRv5 (lateinische Schrift) über `rten` im Gast (ADR 0009, seit 0.4.0) |
| `ai-tagging` | Embeddings und Schlagwörter aus fester Liste mit OpenAI CLIP ViT-B/32 (int8) über `rten` im Gast; Modelldatei über `make models` (ADR 0010, seit 0.4.0) |

Dazu kommen Volltext- und Ähnlichkeitssuche, ein Verzeichnis-Watcher und eine eingebettete Web-Oberfläche (Quelle: `CHANGELOG.md`, Abschnitt 0.2.0 *Added*).

Bindend sind die Regeln der Verfassung (`constitution.md`).

## Qualitätsziele {#_quality_goals}

Die Priorität hat der Maintainer festgelegt (Quelle: Entscheidung des Maintainers vom 2026-11-26; noch keine `QA-<n>` in den PRDs).

| Priorität | Qualitätsziel | Begründung (Quelle) |
|---|---|---|
| 1 | **Sicherheit und Isolation der Plugins** | Plugins haben keine Ambient Authority. Jeder Ressourcenzugriff braucht einen Grant je Plugin. Gäste laufen mit Speicher- und Zeitgrenzen (`constitution.md:18-20`, ADR 0003). |
| 2 | **Korrektheit der Daten (nichts Erfundenes)** | Keine Mocks oder Stubs im Produktionspfad (`constitution.md:25`). Nicht bestimmbare Werte bleiben leer, mit Warnung (ADR 0002). `raw_tags` bleibt das Original (ADR 0001). |
| 3 | **Erweiterbarkeit durch Plugins** | Die Schnittstellen stehen in WIT. Plugins hängen nur vom SDK ab und kennen einander nicht (`constitution.md:12-13`). |
| 4 | **Nachvollziehbarkeit (Logs, Tests je Kriterium)** | Logs gehen auf stderr, mit dem Plugin-Namen (`docs/archive/prd/wasm-geo-host.md:61`). Jeder Test nennt sein Akzeptanzkriterium, und `sdd gate pre-merge` läuft vor jedem Merge (`constitution.md:26-27`). |

## Stakeholder {#_stakeholders}

| Rolle | Erwartung |
|---|---|
| Betreiber von `flagme-host` | verlassen sich auf die Sandbox und auf die Grants in `config.yaml` (Quelle: `docs/archive/prd/wasm-component-runtime.md:47`) |
| Plugin-Entwickler | implementieren nur `Plugin` und führen ihr Modul isoliert aus (Quelle: `docs/archive/prd/wasm-component-runtime.md:48`, `docs/archive/prd/wasm-geo-host.md:31`) |
| Entwickler von Medienplattformen und Geodiensten | wollen sichere Bildanalyse- und Tagging-Pipelines (Quelle: `docs/archive/prd/wasm-geo-host.md:30`) |
| Endanwender und Fotografen | wollen ihre Bibliothek im Browser sehen und einen Importordner automatisch verarbeiten lassen (Quelle: `docs/archive/prd/embedded-web-ui.md:27`, `docs/archive/prd/directory-watcher.md:27`) |
| Integratoren | wollen Metadaten über REST und GeoJSON abrufen (Quelle: `docs/archive/prd/embedded-web-ui.md:28`) |
| Fotografen, Verlage, Plattformbetreiber | wollen Bilder vor der Veröffentlichung DSGVO-konform anonymisieren (Quelle: `docs/archive/prd/privacy-redact.md:25`) |

# Randbedingungen {#section-architecture-constraints}

**Schichten** (Quelle: `constitution.md:11-14`)
- Es gibt die Schichten Host (`crates/host`), SDK (`crates/sdk`), Modelle (`crates/models`) und Plugins (`plugins/*`).
- Plugins laufen als Wasm-Komponenten mit WIT-Schnittstellen.
- Plugins hängen nur von SDK und Modellen ab.
- Daten fließen als `UnifiedDocument` durch die Pipeline.

**Security** (Quelle: `constitution.md:18-20`)
- Capability-based Security ohne Ambient Authority.
- Grants je Plugin in der Host-Konfiguration.
- Grenzen für Speicher und Laufzeit.

**Strikte Regeln** (Quelle: `constitution.md:24-27`)
- Produktionscode in sicherem, idiomatischem Rust.
- Keine Mocks, Stubs oder Pseudocode im Produktionspfad.
- Jeder Test nennt sein Akzeptanzkriterium.
- `sdd gate pre-merge` muss vor jedem Merge fehlerfrei sein.

**Prozess**
- Spec-Driven Development: Idee → PRD → Tech Spec → Plan → Tests → Umsetzung → Gate → Merge → Release → Archiv. Baseline, ADR-Lock und ADR-Entscheidungen trifft der Mensch (Quelle: `AGENTS.md`, Abschnitt *Ablauf*).

**Technik**
- Zielplattform der Plugins ist `wasm32-wasip2`. Sie werden mit dem Feature `component` gebaut (Quelle: `README.md:180-190`).
- Das Bauen braucht Rust 1.97 oder neuer, weil Wasmtime 51 das verlangt (Quelle: `CHANGELOG.md`, Abschnitt 0.2.0 *Breaking*).
- Zur Laufzeit startet der Host kein externes Programm. Der Speicher nutzt SQLite im Host-Prozess über `rusqlite` mit mitgebauter Bibliothek (ADR 0016; bis 0.8.0 das Kommandozeilenprogramm `sqlite3`). Die Capability `http` lief in 0.2.0 über ein externes Programm; seit 0.3.0 läuft sie im Host-Prozess mit `ureq` und den System-Zertifikaten (Quelle: `crates/host/src/storage.rs`, ADR 0007, ADR 0016).
- Zum Bauen ist ein C-Compiler nötig: für das mitgebaute SQLite und für `ring` (Quelle: `docs/build-instructions.md`).

**Nicht-Ziele** (Quelle: `docs/archive/prd/wasm-geo-host.md:47-48`)
- Kein Betrieb verteilt im Cluster.
- Keine proprietären Cloud-APIs im Kern.

# Kontextabgrenzung {#section-context-and-scope}

## Fachlicher Kontext {#_business_context}

Nutzer übergeben Fotos und bekommen angereicherte Dokumente, Suchergebnisse und eine Karten- und Galerieansicht zurück. Externe Dienste liefern Ortsnamen und Wetterdaten (Quelle: `crates/host/src/main.rs`, `crates/host/src/server.rs`, `plugins/reversegeo`, `plugins/weather-enrich`; `docs/archive/design/weather-enrich.md:20-35`).

![Systemkontext (D2)](architecture/00-system-context.svg)

- Im Mittelpunkt steht `flagme-host` als ein System: das Host-Binary mit den 12 Wasm-Plugins.
- Menschen nutzen es über die CLI (`process`, `stream`, `watch`, `search`, `similar`, `serve`, `reprocess`, `kv clear`) oder über HTTP (REST, GeoJSON, Web-UI).
- Dateien kommen aus dem Importordner und landen in der Zielbibliothek (Jahr/Monat/Land/Stadt); Dokumente stehen in `media.db`.
- Nach außen gehen nur zwei HTTPS-Verbindungen, beide nur mit dem Grant `http` (ADR 0007): Open-Meteo für Wetter und Nominatim als Rückfall, wenn das eingebettete GeoNames-Verzeichnis keinen Ort liefert (ADR 0006, ADR 0008; rot gestrichelt).

Dieselbe Abgrenzung als C4 System Context (Structurizr, Quelle `architecture/structurizr/workspace.dsl`), mit Legende:

![System Context (C4)](architecture/structurizr/SystemContext.svg)

![Legende System Context](architecture/structurizr/SystemContext-key.svg)

Das D2-Diagramm ist die kompakte Projektansicht mit den Klassen aller Diagramme; die C4-Ansicht folgt der C4-Notation (Person, Software System, Beschreibung und Technologie je Beziehung) für Leser außerhalb des Projekts. Inhaltlich sind beide gleich.

## Technischer Kontext {#_technical_context}

| Partner | Kanal | Quelle |
|---|---|---|
| Nutzer (CLI) | `flagme-host process\|stream\|search\|similar\|watch\|serve`; Dokument-JSON auf stdout, Logs auf stderr | `crates/host/src/main.rs:30-35`, `docs/archive/prd/wasm-geo-host.md:61` |
| Browser, Integratoren | HTTP: `/api/photos`, `/api/photos/:id`, `/api/photos/:id/thumbnail/:size`, `/api/map/markers` (GeoJSON), `/api/search` | `crates/host/src/server.rs:73-77` |
| Dateisystem | Medien lesen, Vorschaubilder und geschwärzte Bilder schreiben, Importordner überwachen (`notify`) | `crates/host/src/capabilities.rs`, `crates/host/src/watcher.rs:172` |
| Nominatim, Open-Meteo | HTTPS im Host-Prozess über `ureq` (seit 0.3.0; 2 s, 1 MiB, 5 Weiterleitungen, System-Zertifikate, Proxy aus der Umgebung), nur für Plugins mit dem Grant `http` | `crates/host/src/capabilities.rs`, ADR 0007 |
| SQLite (`media.db`) | im Host-Prozess über `rusqlite` (mitgebaut, FTS5), eine Verbindung je Operation, gebundene Parameter, Fremdschlüssel aus (ADR 0016) | `crates/host/src/storage.rs` (`open`, `write_document`) |

# Lösungsstrategie {#section-solution-strategy}

- **Plugins als eingebettete Wasm-Komponenten** (ADR 0003):
  - Wasmtime ist im Host eingebettet.
  - Der WIT-Vertrag ist typisiert und bildet `UnifiedDocument` vollständig ab.
  - Jeder Plugin-Aufruf bekommt einen frischen `Store`.
  - Es gibt keinen nativen Rückfall.
- **Capabilities statt Ambient Authority:** Datei-, HTTP-, KV- und Secret-Zugriffe gehen nur über die Imports `host-capabilities`. Der `CapabilityManager` prüft jeden Aufruf gegen die Grants des Plugins (Quelle: `wit/media-plugin.wit:172`, `crates/host/src/capabilities.rs`).
- **Ein Dokumentenmodell:** Alle Stufen lesen und schreiben `UnifiedDocument` (Quelle: `constitution.md:14`, `crates/models/src/lib.rs`).
- **Ehrliche Lücken:** Plugins ohne echte Engine liefern nichts. Nicht bestimmbare Werte bleiben `None` mit einer Warnung (ADR 0002). `raw_tags` bleibt das verlustfreie Original (ADR 0001).
- **Konfiguration statt Code:**
  - `config.yaml` legt fest: Pipeline-Reihenfolge, `enabled`, Grants, `settings` je Plugin, `resource_limits` (global und, seit 0.3.0, je Plugin), `plugin_dir`.
  - Die Settings liest das SDK nach gemeinsamen Regeln aus (Quelle: `docs/archive/design/plugin-settings.md:17-35`, `crates/host/src/config.rs`).

# Bausteinsicht {#section-building-block-view}

## Whitebox Gesamtsystem {#_whitebox_overall_system}

![Bausteine (D2)](architecture/01-building-blocks.svg)

- Der Host lädt die Plugins und ruft sie nur über den WIT-Vertrag `wasmgeohost:media@0.4.0` auf (ADR 0003, ADR 0015).
- Plugins hängen nur vom SDK ab; das SDK reicht `UnifiedDocument` aus `crates/models` weiter (Verfassung, Architektur 1–3).
- `wit/media-plugin.wit` ist der Vertrag für Host und SDK (gestrichelt); er wird nicht kompiliert, sondern gebunden.
- `tools/*` laufen nur beim Bauen und erzeugen eingebettete Daten (`places.bin`, `labels.bin`).

| Baustein | Verantwortung | Quelle |
|---|---|---|
| `crates/host` | CLI, Konfiguration, Komponenten-Runtime, Capabilities, Pipeline, Speicher, Watcher, Web-Server | `crates/host/src/lib.rs` |
| `crates/sdk` | `Plugin`-Trait, `HostCapabilities`, `PluginContext`, Settings-Leser, Komponenten-Adapter (`export_plugin!`) | `crates/sdk/src/lib.rs`, `crates/sdk/src/component.rs:77` |
| `crates/models` | `UnifiedDocument` und Unterstrukturen (Serde) | `crates/models/src/lib.rs` |
| `wit/` | Paket `wasmgeohost:media@0.4.0` (seit 0.8.0, ADR 0015; 0.5.0–0.7.0: `@0.3.0`; bis 0.4.0: `@0.2.0`): Interfaces `types`, `host-capabilities`, Welt `media-plugin` | `wit/media-plugin.wit:1`, `:5`, `:172`, `:193` |
| `plugins/*` | je ein Verarbeitungsschritt; hängt nur vom SDK ab | `constitution.md:13`, `README.md:127-137` |

## Ebene 2 {#_level_2}

Innere Struktur von `crates/host`:

![Host-Komponenten (D2)](architecture/02-host-components.svg)

- `main.rs` verteilt die Unterbefehle; `process`/`stream`, `watch` und `reprocess` laufen alle durch dieselbe `Pipeline`.
- Die Wasm-Ausführung (grün gestrichelt) kapselt `PluginRuntime`, `ComponentEngine` und `CapabilityManager`; jeder Host-Aufruf eines Gasts geht durch die Grant-Prüfung.
- Persistenz hat zwei Wege in `media.db`: `Storage` für Dokumente, `KvStore` für die Capability `kv` (ADR 0016, ADR 0017).
- Der Web-Server liest nur über `Storage`, er ruft keine Plugins auf.

| Baustein | Verantwortung | Quelle |
|---|---|---|
| `PluginRuntime` | lädt jedes aktivierte Plugin der Pipeline aus `path` oder `<plugin_dir>/flagme_plugin_<name>.wasm`, prüft den `name`-Export, berechnet je Plugin die Generation seiner KV-Einträge und löscht beim Start Einträge anderer Generationen (ADR 0017) | `crates/host/src/runtime.rs`, `crates/host/src/config.rs:203` |
| `KvStore` / `KvScope` | Speicher der Capability `kv` in der Tabelle `kv_store` von `media.db`: getrennt je Plugin und Generation (Version der Komponente + Settings), Schlüssel ≤ 1 KiB, Werte ≤ 8 MiB, legt nie eine Datenbank an; `flagme-host kv clear` leert ihn (ADR 0017) | `crates/host/src/kv.rs`, `crates/host/migrations/20261130000000_kv_store.sql` |
| `ComponentEngine` | Wasmtime-Engine, Linker (WASI + `host-capabilities`), Epoch-Ticker; `Store` je Aufruf mit Speichergrenze und Zeitgrenze | `crates/host/src/component.rs:23`, `:34`, `:43`, `:163-179` |
| `CapabilityManager` | prüft die Grants (`filesystem`, `http`, `kv`, `secrets`) und führt den Zugriff aus | `crates/host/src/capabilities.rs` |
| `Pipeline` | ruft die Stufen in der Reihenfolge von `config.pipeline` auf (`run`) und speichert das Ergebnis (`process`) | `crates/host/src/pipeline.rs` (`run`, `process`) |
| `Storage` | Schema aus `migrations/20261125000000_init.sql`: relationale Tabellen, FTS5 `photos_fts`, `photo_embeddings`, `documents_store`. Jedes Dokument wird in einer Transaktion (`BEGIN IMMEDIATE`) gespeichert, jede Verbindung wartet bis zu 10 s auf Sperren, Fehler werden gemeldet (seit 0.7.0, #91); `replace_document` ersetzt alle Zeilen eines Fotos (ADR 0014). SQLite läuft im Host-Prozess über `rusqlite` mit gebundenen Parametern (ADR 0016) | `crates/host/src/storage.rs` (`open`, `write`, `write_document`, `save_document`, `replace_document`), `crates/host/migrations/20261125000000_init.sql` |
| `DirectoryWatcher` | `notify`-Ereignisse mit Wartezeit bis zum fertigen Schreiben (`watch.settle_ms`, seit 0.6.0), Worker-Pool, Duplikatsprüfung über SHA-256, Einordnen in die Zielbibliothek, Zusammenfassung des ersten Scans und `--once` (seit 0.6.0) | `crates/host/src/watcher.rs` (`run`, `debounce`, `process_single_file`) |
| Reprocess | verarbeitet gespeicherte Fotos mit der aktuellen Konfiguration neu: ganze Pipeline aus dem Original, Dokument ersetzen, nicht mehr referenzierte Anzeige-Dateien löschen (ADR 0014, seit 0.7.0) | `crates/host/src/reprocess.rs` (`run`, `reprocess_one`) |
| Web-Server | REST- und GeoJSON-Routen, eingebettete Web-Oberfläche als Entwicklerhilfe; Thumbnails mit ETag aus dem Inhalt und Revalidierung (ADR 0013, seit 0.7.0) | `crates/host/src/server.rs:29`, `:73-77`, `:300` |

## Ebene 3 {#_level_3}

offen: keine weitere Verfeinerung nötig, solange keine Quelle sie verlangt.

# Laufzeitsicht {#section-runtime-view}

**Pipeline und Privacy-Gate** (Reihenfolge aus `config.yaml`)

Quelle: `config.yaml` (`pipeline`), `crates/host/src/config.rs` (`validate_privacy_order`), `crates/sdk/src/lib.rs` (`display_source`), ADR 0011, ADR 0012, ADR 0015.

![Pipeline (D2)](architecture/03-pipeline-flow.svg)

- Die zwölf Stufen laufen in der Reihenfolge von `config.pipeline`; die Nummern im Diagramm sind die Reihenfolge von `config.yaml`.
- `image-convert` schreibt das ungeschwärzte Arbeitsbild nach `cache/working`; alle Bild-Plugins lesen es (ADR 0011).
- `thumbnail` muss nach `privacy-redact` laufen, sonst lehnt der Host die Konfiguration ab (ADR 0012).
- `display_source` liefert das geschwärzte Bild, das Arbeitsbild, wenn nichts zu schwärzen war, oder nichts, wenn das Schwärzen von Gesichtern oder Kennzeichen scheiterte; dann entstehen keine Thumbnails (fail closed, rot; ADR 0012, ADR 0015).

**Ein Foto verarbeiten** (`flagme-host process <FILE>`; `stream` nimmt denselben Weg)

Quelle: `crates/host/src/main.rs`, `crates/host/src/pipeline.rs` (`process`, `run`), `crates/host/src/component.rs`, `docs/pipeline_host_supervisor.md` §1.

![Ein Foto verarbeiten (D2)](architecture/04-process-sequence.svg)

- Je Stufe bekommt der Gast einen frischen `Store` mit Speicher- und Zeitgrenze (ADR 0003).
- Jeder Zugriff auf Datei, HTTP oder KV geht an den `CapabilityManager`; fehlt der Grant, kommt `capability-denied` zurück, enthält ein Pfad `..`, ein `io`-Fehler (beides rot).
- Gespeichert wird erst nach der letzten Stufe, in einer Transaktion.

**Grenzüberschreitung eines Gasts**

Ein Gast, der `max_memory_bytes` oder `timeout_ms` überschreitet, endet mit einem Fehler, der die Grenze nennt. Das nächste Dokument läuft normal (Quelle: `docs/archive/prd/wasm-component-runtime.md`, AC-4; `crates/host/src/component.rs`).

**Importordner überwachen** (`flagme-host watch <DIR>`)

Quelle: `crates/host/src/watcher.rs` (`run`, `debounce`, `process_single_file`, `report_result`), `docs/archive/design/directory-watcher.md`, `docs/archive/design/watch-summary.md`, `docs/archive/design/watch-debounce.md`.

![Importordner überwachen (D2)](architecture/05-watch-sequence.svg)

- Der Entpreller gibt eine Datei erst frei, wenn sie `settle_ms` lang unverändert war, und einmal je Kopie.
- Duplikate erkennt der Worker am SHA-256, bevor die Pipeline läuft.
- Nach dem ersten Scan gibt es genau eine Zusammenfassung.

Mit `--once` gibt es keinen Beobachter und keinen Entpreller: Der erste Scan wird verarbeitet, die Zusammenfassung endet auf `done`, und der Exit-Code ist 1, wenn eine Datei fehlschlug (seit 0.6.0). Mehrere Worker speichern gleichzeitig; jeder wartet auf die Sperre des anderen, und ein gescheitertes Speichern ergibt eine `Failed`-Zeile (seit 0.7.0, #91).

**Bestand neu verarbeiten** (`flagme-host reprocess --all | --id <ID>`)

Quelle: `crates/host/src/reprocess.rs`, `crates/host/src/storage.rs` (`replace_document`), ADR 0014, `docs/archive/prd/reprocess.md`.

![Bestand neu verarbeiten (D2)](architecture/06-reprocess-sequence.svg)

- Neu verarbeitet wird nur, wenn das Original am gespeicherten Pfad noch denselben SHA-256 hat (ADR 0014).
- Bricht eine Stufe ab, bleibt `media.db` unverändert (rot); Dateien früherer Stufen können schon neu sein (Risiko 18).
- Bei Erfolg ersetzt `replace_document` alle Zeilen in einer Transaktion, danach werden nicht mehr referenzierte Anzeige-Dateien gelöscht.

# Verteilungssicht {#section-deployment-view}

## Infrastruktur Ebene 1 {#_infrastructure_level_1}

Ein Knoten mit dem Host-Binary, den Plugin-Komponenten, der Konfiguration und der SQLite-Datenbank (Quelle: `docs/deployment-guide.md`, `dist/`-Aufbau aus `Makefile:85`).

![Verteilung (D2)](architecture/07-deployment.svg)

- Ein Knoten: `bin/flagme-host`, die 12 Komponenten in `plugins/`, `config*.yaml` und die Modelldatei von CLIP in `models/` (ADR 0010).
- `serve` bindet ohne `--bind` an `0.0.0.0:8080`, also an alle Schnittstellen (siehe Risiko 25).
- Rot markiert sind die schutzbedürftigen Ablagen: `cache/working` mit ungeschwärzten Arbeitsbildern (Risiko 13) sowie Import- und Zielordner mit den Originalen. Ausgeliefert werden nur Thumbnails (ADR 0012).
- `cache/components` ist eine Vertrauensgrenze (`0700`, ADR 0004).
- Ins Netz geht nur der Host-Prozess mit `ureq` und System-Zertifikaten, und nur für Plugins mit Grant `http` (ADR 0007).

Die Release-Pakete erzeugt `make release`:
- `complete-bundle`;
- Plattformpaket;
- Komponenten;
- WASI-CLIs;
- `SHA256SUMS`.

Quelle: `Makefile:51`, `docs/build-instructions.md`, Abschnitt *Release Build*.

## Infrastruktur Ebene 2 {#_infrastructure_level_2}

offen: keine weiteren Infrastrukturelemente belegt.

# Querschnittliche Konzepte {#section-concepts}

- **Capability-Prüfung:** Jeder Import aus `host-capabilities` geht durch den `CapabilityManager` des Plugins. Pfade mit `..` lehnt er ab (Quelle: `crates/host/src/capabilities.rs`).
- **Sandbox des Gasts:**
  - keine vorab geöffneten Verzeichnisse, keine Umgebungsvariablen, kein stdin, kein Netzwerk; erlaubt sind nur Uhren, Zufall und stderr;
  - Speichergrenze über `ResourceLimiter`, Zeitgrenze über Epoch Interruption im 10-ms-Takt.

  Quelle: `crates/host/src/component.rs:34`, `:43`, `:163-179`.
- **Komponenten-Cache** (seit 0.3.0): Kompilierter Code liegt im Cache von wasmtime in `component_cache_dir`. Der Ordner ist eine Vertrauensgrenze; der Host prüft Besitzer, Rechte (`0700`, nicht für Gruppe oder andere beschreibbar) und dass er kein symbolischer Link ist (Quelle: ADR 0004, `crates/host/src/component.rs`, `prepare_cache_dir`).
- **Plugin-Settings:**
  - Werte sind Strings, ausgelesen nach gemeinsamen Regeln für Bool, Zahlen, Listen, Pfade und URLs; ungültige Werte werden mit einer Warnung ersetzt;
  - eine Settings-Warnung erscheint je Plugin und Meldung nur einmal.

  Quelle: `docs/archive/design/plugin-settings.md:17-35`, `crates/host/src/component.rs:104`.
- **Fehler und Logging:**
  - `PluginError` bleibt über die WIT-Grenze erhalten (`plugin-error`);
  - Host- und Plugin-Meldungen gehen auf stderr, mit dem Plugin-Namen; das Level steuert `RUST_LOG`, Standard `warn`.

  Quelle: `wit/media-plugin.wit:5`, `docs/archive/prd/wasm-geo-host.md:61`.
- **Keine erfundenen Daten:** Fehlt eine Engine, eine Quelle oder eine Antwort, bleibt das Feld leer und es gibt eine Warnung. `http_get` meldet Fehler, statt Antworten zu erfinden (Quelle: ADR 0002, `docs/archive/prd/honest-http-get.md`).
- **Versionierung:** Alle Crates teilen die Workspace-Version. Plugins melden sie über `CARGO_PKG_VERSION`. Der WIT-Vertrag hat eine eigene Version (`@0.4.0` seit dem Kennzeichen-Schwärzen, ADR 0015; `@0.3.0` seit dem Arbeitsbild, ADR 0011; vorher `@0.2.0`) (Quelle: `CHANGELOG.md`, `wit/media-plugin.wit:1`).
- **Test-Nachweis:** Jeder Test nennt sein Akzeptanzkriterium. Die Host-Tests laufen gegen die gebauten Komponenten (Quelle: `constitution.md:26`, `crates/host/tests/common/mod.rs`).

- **Capabilities je Plugin:** Die Grants aus `config.yaml` als Matrix. Ein Grant gilt für eine ganze Capability: `filesystem` erlaubt `fs-read`, `fs-write` und `fs-modified` zusammen; einen reinen Lese-Grant gibt es nicht. Kein Plugin hat `secrets` (Quelle: `config.yaml`, `wit/media-plugin.wit`, `crates/host/src/capabilities.rs`).

  ![Capability-Matrix (D2)](architecture/08-capability-matrix.svg)
- **Datenhaltung in `media.db`:** `photos` ist der Kern; `documents_store` hält das ganze Dokument als JSON, die übrigen Tabellen spiegeln Teile davon für Abfragen und Suche (FTS5 in `photos_fts`). Alle Fremdschlüssel auf `photos(id)` haben `ON DELETE CASCADE`, `faces.person_id` nicht; durchgesetzt wird keiner, weil `foreign_keys` aus ist (ADR 0016); `kv_store` hat keinen Fremdschlüssel (ADR 0017). Das Diagramm fasst die 1:1- und 1:n-Tabellen je Foto zusammen (Quelle: `crates/host/migrations/*.sql`).

  ![Datenbankschema (D2)](architecture/09-database-schema.svg)
- **Architekturdiagramme:** Jedes Diagramm hat genau eine Quelle in `docs/architecture/` (D2, C4 System Context mit Structurizr) und ein committetes SVG; `docs/architecture/render.sh` erzeugt alle neu (ADR 0020, Index in `docs/architecture/README.md`).

# Architekturentscheidungen {#section-design-decisions}

| ADR | Entscheidung |
|---|---|
| [0001](adr/0001-raw-tags-original-serial-stripping.md) | `raw_tags` bleibt das verlustfreie Original. Nur die angeforderte Entfernung von Seriennummern durch `privacy-redact` darf es ändern. |
| [0002](adr/0002-plugins-without-engine-no-output.md) | Plugins ohne echte Engine liefern keine Ergebnisse. Nicht bestimmbare Werte bleiben leer, mit Warnung. Die Experimente sind standardmäßig aus. |
| [0003](adr/0003-wasm-component-execution.md) | Plugins laufen als in den Host eingebettete Wasm-Komponenten. Der WIT-Vertrag ist typisiert, es gibt keinen nativen Modus, `stream` nutzt dieselbe Runtime, und die Grenzen setzen `ResourceLimiter` und Epoch Interruption durch. |
| [0004](adr/0004-component-cache.md) | Kompilierte Komponenten liegen im eingebauten Cache von wasmtime (kein `unsafe`), standardmäßig in `cache/components`. Der Host nutzt den Ordner nur, wenn allein der eigene Benutzer ihn beschreiben kann; sonst kompiliert er mit Warnung wie bisher. (Seit 0.3.0.) |
| [0005](adr/0005-geonames-gazetteer.md) | Abgelöst durch 0006. |
| [0006](adr/0006-geonames-gazetteer-names.md) | `reversegeo` bettet GeoNames `cities1000` als `places.bin` ein (committet, `make geonames`) und ordnet den nächsten Ort innerhalb von `city_radius_km` zu; Referenzstädte und Länder-Rechtecke entfallen. Lokale Namen: Landessprache, sonst GeoNames-Hauptname. Abgelöst durch 0008. |
| [0007](adr/0007-http-client-rust.md) | Die Capability `http` läuft im Host-Prozess mit `ureq` (rustls, System-Zertifikate), mit festen Grenzen (2 s, 1 MiB, 5 Weiterleitungen) und Proxy aus der Umgebung; ohne Rückfall auf ein externes Programm. (Seit 0.3.0.) |
| [0008](adr/0008-short-region-names.md) | Ersetzt 0006 und übernimmt dessen Regeln. Regionsnamen (englisch und lokal) nehmen die GeoNames-Kurzform, wenn sie im bisherigen Namen als ganze Wortfolge steht (Salzburg statt State of Salzburg); sonst bleibt der Name (State of Berlin). Kreise bleiben unverändert. (Seit 0.3.0.) |
| [0009](adr/0009-plugin-inference-rten.md) | Echte Engines laufen mit `rten` im Gast; Modelle mit freier Lizenz liegen mit Quelle im Repository und werden bis 16 MB eingebettet; Komponenten mit Wasm-SIMD. `face-detection` nutzt YuNet, `ocr-text` PaddleOCR PP-OCRv5. (Seit 0.4.0.) |
| [0010](adr/0010-ai-tagging-clip.md) | `ai-tagging` nutzt den Bildteil von CLIP ViT-B/32 (int8, MIT) als Modelldatei über `make models` (Ausnahme von der 16-MB-Grenze aus 0009), Schlagwörter aus fester Liste ohne Personenmerkmale, keine Bildbeschreibung. (Seit 0.4.0.) |
| [0011](adr/0011-working-image-pure-rust-decoders.md) | `image-convert` schreibt direkt nach `metadata` ein aufrechtes JPEG-Arbeitsbild (ohne EXIF/GPS, mit ICC), das alle Bild-Plugins über `pixel_source` lesen; fertige JPEGs ohne Drehung werden nicht neu kodiert. Decoder: `image`, `heic-rs` (=0.1.5), `oxideav-avif` (=0.0.18), alle in reinem Rust im Gast. WIT `@0.3.0`. (Seit 0.5.0.) |
| [0012](adr/0012-redacted-avif-thumbnails.md) | `thumbnail` läuft nach `privacy-redact` und liest über `display_source` das geschwärzte Bild; scheitert das Schwärzen (`face_redaction = failed`), entstehen keine Thumbnails (fail closed). Der Host lehnt eine andere Reihenfolge ab. Der Server liefert nur Thumbnail-Dateien (`404` statt Original oder Ersatzbild, `private`). Thumbnails sind AVIF (`oxideav-avif`), `format: jpeg` wählbar. (Seit 0.5.0.) |
| [0013](adr/0013-thumbnail-cache-revalidation.md) | Thumbnails gehen mit einem ETag aus dem SHA-256 ihres Inhalts und `Cache-Control: private, no-cache` hinaus; ein passendes `If-None-Match` ergibt `304`. Ersetzt in 0012 nur die Zeile zu `max-age`. |
| [0014](adr/0014-reprocess-full-pipeline.md) | `reprocess` lässt die ganze Pipeline aus dem Original laufen und ersetzt das gespeicherte Dokument in einer Transaktion; keine Auswahl einzelner Plugins, weil Plugins Felder früherer Stufen ändern (GPS). |
| [0015](adr/0015-redact-plates-from-ocr.md) | `privacy-redact` schwärzt Kennzeichen aus den Textregionen von `ocr-text` (3–10 Buchstaben und Ziffern, je mindestens eins), ohne eigenes Modell; neues Feld `plate_redaction`, WIT `@0.4.0`; `display_source` nimmt das geschwärzte Bild bei Gesichtern **oder** Kennzeichen und keines, wenn eines davon scheitert. |
| [0016](adr/0016-storage-rusqlite.md) | `Storage` nutzt SQLite im Host-Prozess über `rusqlite` (Feature `bundled`) statt der `sqlite3`-CLI; eine Verbindung je Operation, gebundene Parameter, Fremdschlüssel ausdrücklich aus, Busy-Timeout 10 s, Schema und Dateiformat unverändert; `init_schema` scheitert erkennbar. (Seit 0.9.0.) |
| [0017](adr/0017-persistent-kv.md) | Die Capability `kv` speichert in der Tabelle `kv_store` von `media.db`; der Host trennt nach Plugin und nach Generation (SHA-256 aus Version der Komponente und Settings), löscht beim Start Einträge anderer Generationen, begrenzt Schlüssel auf 1 KiB und Werte auf 8 MiB; `flagme-host kv clear` leert den Speicher. (Seit 0.9.0.) |
| [0018](adr/0018-rotated-face-detection.md) | `face-detection` führt YuNet nach einmaligem Skalieren in allen vier 90°-Drehungen (0°, 90°, 180°, 270°) aus, bildet alle Kandidaten zurück und führt sie per NMS (IoU 0,3, `SCORE_THRESHOLD = 0.7`) zusammen; WIT und Profile bleiben unverändert. |
| [0019](adr/0019-rust-code-invariants-constitution.md) | Die Code-Invarianten stehen in der Verfassung (_Strikte Regeln_ 5–7): kein `.unwrap()`/`.expect()` im Produktionscode, idiomatischer Stil, vor dem Merge grüne `cargo clippy -D warnings`, `cargo test` und `cargo fmt`. `AGENTS.md` führt nur die Arbeitsweise. |
| [0020](adr/0020-architecture-diagrams-d2.md) | Architekturdiagramme liegen als D2-Quellen mit gerenderten SVGs in `docs/architecture/`, der System Context zusätzlich als C4-Ansicht mit Structurizr; arc42 bindet die SVGs ein und erklärt sie, Mermaid-Blöcke und Bilder in `docs/img` entfallen; Beschriftungen englisch. |

# Qualitätsanforderungen {#section-quality-scenarios}

## Übersicht der Qualitätsanforderungen {#_quality_requirements_overview}

Die Qualitätsanforderungen konkretisieren die vier Qualitätsziele aus Abschnitt 1. Die Szenarien unten hat der Maintainer am 2026-11-26 bestätigt. Sie stützen sich auf getestete Akzeptanzkriterien. Eigene `QA-<n>` in den PRDs gibt es noch nicht.

## Qualitätsszenarien {#_quality_scenarios}

| Ziel | Szenario | Erwartete Reaktion | Beleg |
|---|---|---|---|
| 1 Sicherheit und Isolation | Ein Plugin ohne Grant `filesystem` versucht, eine Datei zu lesen. | `fs-read` liefert `capability-denied`. Dateisystem, Umgebungsvariablen und Netzwerk sind über WASI nicht erreichbar. | `wasm-component-runtime` AC-3, `crates/host/tests/component_runtime_test.rs` |
| 1 Sicherheit und Isolation | Ein Gast belegt mehr als `max_memory_bytes` oder läuft länger als `timeout_ms`. | Der Aufruf endet mit einem Fehler, der die Grenze nennt. Das nächste Dokument läuft normal. | `wasm-component-runtime` AC-4, `crates/host/tests/component_runtime_test.rs` |
| 2 Korrektheit der Daten | Ein HTTP-Abruf scheitert: Server nicht erreichbar, HTTP 404 oder 500. | Das Feld bleibt leer. Es gibt eine Warnung mit der Ursache, und nichts landet im Cache. | `honest-http-get` AC-3, `crates/host/tests/http_get_test.rs` |
| 1 Sicherheit und Isolation | Ein Foto mit Gesichtern durchläuft die Pipeline mit `face-detection` und `privacy-redact`. | Die Gesichter werden erkannt und in der geschwärzten Kopie unkenntlich gemacht; die Pixel innerhalb der Rahmen ändern sich. | `face-detection-yunet` AC-5, `crates/host/tests/face_yunet_test.rs` |
| 1 Sicherheit und Isolation | Ein Foto mit Gesichtern wird in der Oberfläche oder über die API angezeigt; einmal gelingt das Schwärzen, einmal scheitert es. | Alle Vorschauen zeigen die Gesichter geschwärzt. Scheitert das Schwärzen, gibt es keine Vorschau (fail closed), und der Server liefert `404` statt des Originals. | `redacted-avif-thumbnails` AC-1, AC-3, AC-5, `crates/host/tests/redacted_thumbnails_test.rs` (seit 0.5.0) |
| 1 Sicherheit und Isolation | Ein Foto mit Gesichtern liegt als HEIC, AVIF oder WebP vor. | `image-convert` wandelt es in ein Arbeitsbild; die Gesichter werden erkannt und geschwärzt wie bei JPEG. | `image-convert` AC-8, `crates/host/tests/image_convert_test.rs` (seit 0.5.0) |
| 2 Korrektheit der Daten | Ein Modell findet nichts, oder seine Datei fehlt (`ai-tagging`). | Ohne Treffer bleibt die Liste leer (kein erfundenes Schlagwort); ohne gültige Modelldatei bleibt `ai` leer, mit Warnung. | `ai-tagging-clip` AC-3/AC-4, `crates/host/tests/clip_test.rs` |
| 2 Korrektheit der Daten | Eine Datei wird in Stücken in den beobachteten Ordner kopiert. | Sie wird erst nach dem Schreiben und genau einmal verarbeitet; es entsteht kein Dokument aus dem halb geschriebenen Inhalt. | `watch-debounce` AC-1, AC-2, `crates/host/tests/watch_debounce_test.rs` (seit 0.6.0) |
| 3 Erweiterbarkeit | Ein neues Plugin implementiert `Plugin` und ruft `export_plugin!` auf. | Der Host lädt die Komponente aus `plugin_dir`, ohne selbst neu gebaut zu werden. | `wasm-component-runtime` AC-1/AC-2, `crates/host/tests/component_runtime_test.rs` |
| 4 Nachvollziehbarkeit | Ein Plugin warnt während `process`. | Die Warnung steht mit dem Plugin-Namen auf stderr. stdout enthält nur das Dokument-JSON. | `wasm-geo-host` AC-10, `crates/host/tests/logging_test.rs` |
| 4 Nachvollziehbarkeit | `flagme-host watch` verarbeitet einen Importordner mit neuen Bildern, schon vorhandenen Bildern und versteckten Dateien. | Jede Datei hat eine Zeile auf stdout, Duplikate nennen das vorhandene Dokument. Nach dem ersten Scan zählt genau eine Zusammenfassung alle Fälle. Mit `--once` zeigt der Exit-Code, ob eine Datei fehlschlug. | `watch-summary` AC-1, AC-2, AC-4, `crates/host/tests/watch_summary_test.rs` (seit 0.6.0) |
| 2 Korrektheit der Daten | `flagme-host watch` importiert mit vier Workern viele Dateien gleichzeitig. | Jedes Dokument steht vollständig in `media.db`; ein Speichern, das trotz Wartezeit scheitert, ergibt eine `Failed`-Zeile und hinterlässt nichts. | `storage-concurrent-save` AC-1 bis AC-3, `crates/host/tests/storage_concurrent_save_test.rs` (seit 0.7.0) |
| 1 Sicherheit und Isolation | Nach einem Wechsel von `privacy-redact.style` oder `gps_decimal_places` wird der Bestand mit `reprocess` neu verarbeitet. | Schwärzung und Koordinaten entsprechen den neuen Settings, berechnet aus dem Original; nicht mehr referenzierte Thumbnails sind gelöscht; der Browser zeigt beim nächsten Seitenaufruf die neuen Thumbnails. | `reprocess` AC-1 bis AC-3, `thumbnail-cache-revalidation` AC-1, AC-3, `crates/host/tests/reprocess_test.rs`, `crates/host/tests/thumbnail_cache_test.rs` (seit 0.7.0) |
| 1 Sicherheit und Isolation | Ein Foto mit lesbarem Kfz-Kennzeichen, aber ohne Gesicht wird angezeigt; einmal fehlt das OCR-Ergebnis. | Das Kennzeichen ist im geschwärzten Bild und in allen Thumbnails unkenntlich; die Thumbnails kommen aus dem geschwärzten Bild. Ohne OCR-Ergebnis gibt es keine Vorschau (fail closed). | `redact-plates` AC-2, AC-4, AC-7, `crates/host/tests/redact_plates_test.rs` (seit 0.8.0) |
| 2 Korrektheit der Daten | Dateiname, OCR-Text oder ein Tag enthalten Anführungszeichen, Tabulatoren, Zeilenumbrüche oder SQL-Fragmente; ein Suchbegriff enthält `'`. | Alle Werte kommen unverändert zurück, keine Tabelle ändert sich; die Suche liefert ein Ergebnis oder einen Fehler. Der Host braucht dafür kein `sqlite3`. | `storage-rusqlite` AC-1, AC-3, `crates/host/tests/storage_rusqlite_test.rs` (seit 0.9.0) |
| 2 Korrektheit der Daten | Nach einer Änderung der Settings von `reversegeo` oder `weather-enrich` (oder einem Update) startet der Host neu und verarbeitet Fotos erneut. | Das Plugin sieht keine Cache-Einträge der alten Settings oder Version; beim Start sind sie gelöscht. Unveränderte Plugins behalten ihren Cache, `weather-enrich` fragt eine Stelle und Stunde nur einmal ab. | `persistent-kv` AC-3, AC-4, `crates/host/tests/persistent_kv_test.rs` (seit 0.9.0) |

# Risiken und technische Schulden {#section-technical-risks}

Die Reihenfolge hat der Maintainer am 2026-11-26 bestätigt. Höchste Priorität zuerst, gemessen an den Qualitätszielen aus Abschnitt 1:

1. **Keine echten Engines** (Ziel 2), behoben in 0.4.0:
   - `face-detection` erkennt Gesichter mit YuNet (ADR 0009); damit schwärzt `privacy-redact` echte Gesichter.
   - `ocr-text` liest Text mit PaddleOCR PP-OCRv5.
   - `ai-tagging` liefert Embeddings und Schlagwörter mit CLIP (ADR 0010).
   - Restrisiko: Die Modellkarte von CLIP rät vom produktiven Einsatz ab; das Projekt nutzt eine feste Begriffsliste ohne Personenmerkmale.

   Quelle: ADR 0002, *Konsequenzen*; ADR 0009; ADR 0010.
2. **Externes Programm zur Laufzeit** — behoben in 0.9.0 (ADR 0016):
   - Der Speicher hing bis 0.8.0 vom Kommandozeilenprogramm `sqlite3` ab. Jetzt nutzt er SQLite im Host-Prozess über `rusqlite` mit mitgebauter Bibliothek.
   - HTTP lief in 0.2.0 über ein externes Programm. Seit 0.3.0 läuft es im Host-Prozess mit `ureq`, mit festen Grenzen (2 s, 1 MiB, 5 Weiterleitungen; ADR 0007).
   - Restrisiko: Sicherheitsupdates von SQLite kommen nur mit einem Update von `rusqlite`/`libsqlite3-sys`, nicht über das Betriebssystem.

   Quelle: `crates/host/src/storage.rs`, ADR 0007, ADR 0016.
3. **KV-Speicher** — behoben in 0.9.0 (ADR 0017): Bis 0.8.0 lag der Cache für Ortsnamen, Wetter und Duplikate nur im Arbeitsspeicher und ging mit dem Prozess verloren. Jetzt liegt er in der Tabelle `kv_store` von `media.db`, getrennt je Plugin und gültig nur für die aktuelle Version und die aktuellen Settings des Plugins.
   - Restrisiko: Jede neue Version und jeder Profilwechsel mit anderen Settings leert den Speicher der betroffenen Plugins. Der Duplikatindex erkennt danach erst wieder Duplikate zu neu importierten oder neu verarbeiteten Fotos (`reprocess --all`).
   - `kv-get` und `kv-set` sind getrennte Aufrufe; der pHash-Index von `duplicate` kann bei parallelen Workern eine Zeile verlieren.

   Quelle: `crates/host/src/kv.rs`, ADR 0017.
4. **Globale Ressourcengrenzen — behoben in 0.3.0:** Jedes Plugin kann eigene Grenzen bekommen (`plugins.<name>.resource_limits`); ohne Eintrag gilt die globale Grenze (Quelle: `docs/archive/prd/plugin-resource-limits.md`).
5. **Startzeit — behoben in 0.3.0, mit Restrisiko:** Der Komponenten-Cache (ADR 0004) erspart ab dem zweiten Start das Kompilieren. Ein Prozess desselben Benutzers kann aber Code über den Cache-Ordner einschleusen (Quelle: ADR 0004, *Konsequenzen*; `docs/archive/prd/component-cache.md`).
6. **Veraltete Archivtexte:** Die archivierte Tech Spec `wasm-geo-host` nennt noch `sqlx`-Migrationen und ältere WIT-Namen (Quelle: `docs/archive/design/wasm-geo-host.md:29`, `:53`, `:57-60`). Umgesetzt sind `rusqlite` (seit 0.9.0, ADR 0016; vorher die `sqlite3`-CLI) mit den Migrationen `20261125000000_init.sql` und `20261130000000_kv_store.sql` und WIT `wasmgeohost:media@0.4.0`.
7. **Ortszuordnung nach Punkten** (Ziel 2, neu in 0.3.0):
   - `reversegeo` nimmt den nächsten GeoNames-Ort, nicht die Gemeinde, in der der Punkt liegt.
   - In Grenznähe kann der Ort im Nachbarland liegen (Trastevere → Vatican City); manche Stadtteile führt GeoNames als eigene Orte (Královské Vinohrady).
   - Mehrsprachige Länder bekommen lokale Namen in ihrer ersten Sprache (Genf → „Genf“).

   Quelle: ADR 0006, ADR 0008, `plugins/reversegeo/README.md` §7.
8. **Datenstand des Ortsverzeichnisses** (Ziel 2, neu in 0.3.0): `places.bin` hat den Stand der GeoNames-Dumps vom 2026-11-27 und wird nur von Hand aktualisiert (`make geonames`). Jede Aktualisierung vergrößert die Git-Historie um etwa 7 MB (Quelle: ADR 0005, ADR 0008, `docs/build-instructions.md`).

Die Punkte 7 und 8 sind mit 0.3.0 hinzugekommen; ihre Einordnung am Ende hat der Maintainer am 2026-11-27 bestätigt.

9. **Modelldatei außerhalb der Komponente** (Ziel 2, neu in 0.4.0): `ai-tagging` braucht `models/clip-vit-b32-vision-int8.onnx` (89 MB, `make models` oder Release-Paket). Fehlt sie, liefert das Plugin nichts; die SHA-256-Prüfung verhindert, dass eine falsche Datei geladen wird (Quelle: ADR 0010).
10. **Laufzeit und Speicher je Foto** (neu in 0.4.0): Die drei Modelle verlängern die Verarbeitung je Foto auf etwa 1–5 s und brauchen bis zu einige hundert MB; große Bestände dauern entsprechend (Quelle: `docs/archive/design/face-detection-yunet.md`, `docs/archive/design/ocr-text-paddle.md`, `docs/archive/design/ai-tagging-clip.md`, jeweils *Messwerte*).
11. **Einsatzhinweis der CLIP-Modellkarte** (neu in 0.4.0): OpenAI rät vom produktiven Einsatz ohne gründlich getestete, feste Begriffsliste ab und warnt vor Verzerrungen bei Personen. Gemindert durch die feste Liste ohne Personenmerkmale und den rein lokalen Einsatz (Quelle: ADR 0010, `plugins/ai-tagging/README.md` §8).

Die Punkte 9–11 sind mit 0.4.0 hinzugekommen; ihre Einordnung am Ende hat der Maintainer am 2026-11-27 bestätigt.

12. **Junge Bild-Decoder** (Ziel 1 und 2, neu in 0.5.0): `heic-rs` und `oxideav-avif` sind erst seit Herbst 2026 verfügbar und wenig verbreitet. Fehler in seltenen Varianten (10-Bit-HEIC, Alpha, Kachel-AVIF) sind wahrscheinlich. Gemindert durch feste Versionen, die Sandbox mit eigenen Grenzen (1 GB, 30 s) und Tests mit Testbildern (Quelle: ADR 0011, `crates/host/tests/image_convert_test.rs`).
13. **Ungeschwärztes Arbeitsbild im Cache** (Ziel 1, neu in 0.5.0; die Thumbnails sind seit ADR 0012 geschwärzt): `cache/working` enthält je umgewandeltem Foto eine ungeschwärzte JPEG-Kopie ohne EXIF/GPS. Sie ist so schutzbedürftig wie das Original und wird beim Löschen von Fotos nicht entfernt (Quelle: ADR 0011, PRD `image-convert`, *Nicht-Ziele*).

14. **Laufzeit der AVIF-Thumbnails** (neu in 0.5.0): AVIF kostet im Gast ≈ 2,2 s je Foto für 128/512/1024 px, 2048 px ≈ 9,4 s; die Profile enden deshalb bei 1024 px, `format: jpeg` bleibt als Ausweg (Quelle: ADR 0012).
15. **Ungeschwärzte Thumbnails aus älteren Läufen** (Ziel 1, neu in 0.5.0; seit 0.7.0 behebbar): Dokumente vor ADR 0012 behalten ihre JPEG-Thumbnails aus dem Original, bis sie neu verarbeitet werden. Seit 0.7.0 erledigt das `flagme-host reprocess --all`, solange die Originale da sind (Quelle: PRD `redacted-avif-thumbnails`, *Nicht-Ziele*; ADR 0014).

Die Punkte 12–15 sind mit 0.5.0 hinzugekommen (12 und 13 mit dem Arbeitsbild, 14 und 15 mit ADR 0012); ihre Einordnung am Ende hat der Maintainer am 2026-11-28 bestätigt.

16. **Wartezeit als Faustregel** (Ziel 2, neu in 0.6.0): `watch` hält eine Datei für fertig geschrieben, wenn sie `watch.settle_ms` lang unverändert war (Standard 2000 ms, `config_2cores_4GB.yaml` 5000 ms). Ein Programm, das länger pausiert (langsames Netzlaufwerk, unterbrochene Übertragung), kann eine Datei zu früh freigeben; dann entsteht wie vor 0.6.0 ein Dokument aus dem Teil. Gemindert durch die einstellbare Wartezeit und `--settle-ms` (Quelle: `docs/archive/prd/watch-debounce.md`, *Nicht-Ziele*).

Punkt 16 ist mit 0.6.0 hinzugekommen; seine Einordnung am Ende hat der Maintainer am 2026-11-28 bestätigt.

17. **Unvollständige Bibliotheken aus Läufen vor 0.7.0** (Ziel 2, neu in 0.7.0): `watch` mit mehreren Workern konnte bis 0.6.0 Dokumente verlieren oder nur teilweise speichern (#91). Solche Bibliotheken bleiben unvollständig, bis sie geprüft und mit `reprocess --all` oder einem neuen `watch --once` über den Bibliotheksordner ergänzt werden; es gibt keine automatische Reparatur (Quelle: `docs/archive/prd/storage-concurrent-save.md`, *Nicht-Ziele*; README Abschnitt 6).
18. **Mischstand nach abgebrochener Neuverarbeitung** (Ziel 2, neu in 0.7.0): Bricht bei `reprocess` eine Stufe ab, bleibt `media.db` unverändert, aber Dateien, die frühere Stufen schon geschrieben haben (z. B. das geschwärzte Bild), haben den neuen Inhalt. Beide Stände sind geschwärzt; ein Zwischenordner für alle Plugin-Ausgaben ist nicht entschieden (Quelle: ADR 0014, *Konsequenzen*).
19. **Neuverarbeitung braucht die Originale** (Ziel 2, neu in 0.7.0): `reprocess` liest jedes Foto am gespeicherten Pfad und vergleicht den SHA-256; verschobene oder geänderte Originale werden übersprungen, und die Laufzeit entspricht einem vollständigen Import (Quelle: ADR 0014).
20. **Web-Dashboard als Entwicklerhilfe** (Ziel 1, neu in 0.7.0 dokumentiert): `serve` hat keine Anmeldung, kein TLS und keine Zugriffskontrolle und liefert `raw_tags` mit exakten GPS-Werten aus (ADR 0001). Gemindert nur durch den Betrieb auf `127.0.0.1` (Quelle: `docs/security_de.md`, README Abschnitt 7, `docs/deployment-guide.md`).

Die Punkte 17–20 sind mit 0.7.0 hinzugekommen; ihre Einordnung am Ende hat der Maintainer am 2026-11-29 bestätigt.

21. **Kennzeichen nur, soweit OCR sie liest** (Ziel 1, neu in 0.8.0): `privacy-redact` schwärzt nur Kennzeichen, deren Text `ocr-text` erkennt. Sehr kleine, unscharfe oder verdeckte Kennzeichen sowie Kennzeichen nur aus Ziffern oder nur aus Buchstaben bleiben sichtbar; andere kurze Texte aus Buchstaben und Ziffern werden mitgeschwärzt. In der Messung mit zehn Commons-Fotos wurden alle neun lesbaren Kennzeichen gefunden (Quelle: ADR 0015, *Konsequenzen*; `docs/archive/prd/redact-plates.md`, *Nicht-Ziele*).
22. **Kennzeichentext bleibt gespeichert** (Ziel 1, neu in 0.8.0): Der erkannte Text eines Kennzeichens steht weiter in `doc.ocr`, im Volltextindex und im OCR-Badge des Dashboards; geschwärzt werden nur die Pixel (Quelle: `docs/archive/prd/redact-plates.md`, *Nicht-Ziele*; `docs/security_de.md`).
23. **Bestände vor 0.8.0** (Ziel 1, neu in 0.8.0): Dokumente früherer Läufe haben keine geschwärzten Kennzeichen und kein `plate_redaction`, bis sie mit `flagme-host reprocess --all` neu verarbeitet werden (Quelle: ADR 0015, *Konsequenzen*; ADR 0014).

Die Punkte 21–23 sind mit 0.8.0 hinzugekommen; ihre Einordnung am Ende hat der Maintainer am 2026-11-29 bestätigt.

24. **Gesichter außerhalb der Modellgrenzen von YuNet** (Ziel 1, neu dokumentiert mit ADR 0018): `face-detection` erkennt seit ADR 0018 auch seitlich (90°/270°) und auf dem Kopf (180°) liegende Gesichter. Sehr kleine, stark verdeckte, stark unscharfe oder reine Profilgesichter sowie ungünstige Zwischenwinkel, die YuNet in keiner der vier 90°-Drehungen mit Score ≥ 0,7 findet, bleiben ungeschwärzt (Quelle: ADR 0018, *Konsequenzen*; `docs/security_de.md`). Bestände aus Läufen vor ADR 0018 mit gedrehten Gesichtern benötigen `flagme-host reprocess --all` (ADR 0014).

25. **Web-Server bindet standardmäßig an alle Schnittstellen** (Ziel 1, gefunden mit ADR 0020): Ohne `--bind` lauscht `serve` auf `0.0.0.0:8080` (`crates/host/src/main.rs`, `serve`). Die Minderung aus Punkt 20 (Betrieb auf `127.0.0.1`) greift also nur, wenn der Betreiber `--bind 127.0.0.1` angibt. Entschieden am 2026-12-08: Der Standard bleibt; README Abschnitt 7, `docs/deployment-guide.md` und `docs/security_de.md` nennen ihn und empfehlen `--bind 127.0.0.1`, ein Test hält Code und Dokumentation gleich (#116, `crates/host/tests/serve_bind_docs_test.rs`).

Punkt 25 ist mit ADR 0020 hinzugekommen; seine Einordnung am Ende hat der Maintainer am 2026-12-08 bestätigt.

# Glossar {#section-glossary}

| Begriff | Definition |
|---|---|
| `UnifiedDocument` | einheitliches, serialisierbares Dokument, das alle Pipeline-Stufen lesen und schreiben (Quelle: `crates/models/src/lib.rs`) |
| Komponente | Wasm-Komponente eines Plugins (`flagme_plugin_<name>.wasm`, Welt `media-plugin`), gebaut mit dem Feature `component` (Quelle: ADR 0003, `README.md:180-190`) |
| Capability / Grant | benannte Berechtigung (`filesystem`, `http`, `kv`, `secrets`), die `config.yaml` einem Plugin gewährt (Quelle: `constitution.md:19`) |
| Ambient Authority | Zugriff auf Ressourcen ohne ausdrückliche Freigabe; für Plugins ausgeschlossen (Quelle: `constitution.md:18`) |
| `plugin_dir` | Verzeichnis, aus dem der Host Komponenten ohne eigenes `path` lädt (Quelle: `crates/host/src/config.rs:42`, `:203`) |
| `raw_tags` | verlustfreies Original aller Metadaten-Tags (Quelle: ADR 0001) |
| Epoch Interruption | Wasmtime-Mechanismus, mit dem der Host Gäste nach `timeout_ms` abbricht (Quelle: ADR 0003) |
| WIT | WebAssembly Interface Types; die Vertragssprache in `wit/media-plugin.wit` (Quelle: `constitution.md:12`) |
