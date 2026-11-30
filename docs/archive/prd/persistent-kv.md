---
feature: persistent-kv
status: archived
archive-after:
touches:
  - crates/host/src/**
  - crates/host/migrations/**
  - crates/host/tests/**
  - README.md
  - docs/deployment-guide.md
  - docs/plugin-development-guide.md
  - docs/security_de.md
  - docs/arc42.md
  - CHANGELOG.md
release: 0.9.0
---

# PRD — Persistenter KV-Speicher in media.db (`persistent-kv`)

## Problem

Der Speicher der Capability `kv` liegt nur im Arbeitsspeicher (Issue #99, arc42-Risiko 3). Nach jedem Neustart fragt `weather-enrich` das Open-Meteo-Archiv erneut ab, und `duplicate` vergisst seinen Index. Alle Plugins teilen sich einen Namensraum. Ein bloß dauerhafter Speicher würde außerdem veraltete Ortsnamen liefern, sobald sich Settings oder Ortsverzeichnis ändern ([ADR 0017](../../adr/0017-persistent-kv.md), Befund 2).

## Ziel

`kv-get`/`kv-set` lesen und schreiben die Tabelle `kv_store` in `media.db`, getrennt je Plugin und je Generation (Version der Komponente und Settings). Die Einträge überleben einen Neustart. Kein Plugin sieht die Einträge eines anderen, und nach einer Änderung von Version oder Settings sieht ein Plugin keine alten Einträge. WIT und Plugins bleiben unverändert.

## Nutzer

- **Betreiber:** weniger externe Abfragen, Duplikaterkennung über Läufe hinweg, ein Befehl zum Leeren.
- **Plugin-Entwickler:** dieselbe Schnittstelle; Einträge sind dauerhaft, privat und werden bei neuer Version oder neuen Settings verworfen.

## Umfang

- **Schema:** Migration `crates/host/migrations/20261130000000_kv_store.sql` mit der Tabelle `kv_store (plugin, generation, key, value, updated_at)`, Primärschlüssel `(plugin, key)`. `Storage::init_schema` wendet sie nach der ersten Migration an.
- **`KvStore`** (neues Modul `crates/host/src/kv.rs`):
  - hängt an `database_path`, eine Verbindung je Aufruf mit den Einstellungen aus ADR 0016;
  - `get(plugin, generation, key)` und `set(plugin, generation, key, value)` als Upsert in einer Transaktion;
  - `prune(plugin, generation)` löscht Einträge anderer Generationen;
  - `clear(plugin: Option<&str>)` gibt die Anzahl gelöschter Einträge zurück.
- **Generation:** SHA-256 über die `version` der Komponente und die nach Schlüssel sortierten Settings, als die ersten 16 Hex-Zeichen. `PluginRuntime::new` berechnet sie je geladenem Plugin und ruft `prune` auf.
- **`CapabilityManager`:** bekommt statt der `HashMap` den `KvStore` mit Plugin-Name und Generation. `kv_get`/`kv_set` prüfen den Grant wie bisher. Schlüssel sind höchstens 1 KiB lang, Werte höchstens 8 MiB; Überschreitungen und Datenbankfehler ergeben `Err(PluginError::Io)` mit Ursache.
- **CLI:** `flagme-host kv clear [--plugin <NAME>] [--config <CONFIG>]` gibt `Removed <n> KV entries` aus (mit `--plugin`: `… of plugin '<name>'`), Exit-Code `0`; ungültige Argumente: Exit-Code `2`.
- **Tests:** Bestehende Tests, die `CapabilityManager::new` mit einer `HashMap` aufrufen, bekommen einen `KvStore` auf einer temporären Datenbank. Ihre Kriterien-Kennungen bleiben.
- **Dokumentation:**
  - README: Capability `kv`, Befehl `kv clear`;
  - Deployment Guide: Inhalt von `media.db`, Leeren;
  - Plugin Development Guide: Lebensdauer und Trennung der Einträge, Grenzen;
  - `docs/security_de.md`: Cache-Daten in `media.db`;
  - arc42: Risiko 3, Bausteinsicht, ADR-Liste;
  - CHANGELOG.

## Nicht-Ziele

- Keine Ablaufzeit (TTL) und keine Gesamtgrenze je Plugin (ADR 0017, Punkte 3 und 4).
- Keine Änderung der WIT-Schnittstelle und der Plugins.
- Keine atomare Lese-Ändere-Schreibe-Operation. Der Index von `duplicate` kann bei parallelen Workern wie bisher eine Zeile verlieren.
- `reprocess` leert den Speicher nicht.
- Keine Übernahme von Einträgen über eine Änderung von Version oder Settings hinweg.

## Akzeptanzkriterien

- **AC-1** Ein Wert, den ein Plugin in einem Host-Prozess mit `kv-set` schreibt, liefert `kv-get` in einem neuen Host-Prozess mit derselben Konfiguration und derselben Datenbank.
- **AC-2** Schreiben zwei Plugins denselben Schlüssel, sieht jedes nur seinen eigenen Wert. Ein Plugin ohne Grant `kv` bekommt weiterhin `Err(PluginError::CapabilityDenied)`.
- **AC-3** Ändert sich ein Setting des Plugins oder die Version der Komponente, liefert `kv-get` für die alten Schlüssel `None`. Beim nächsten Start sind die alten Einträge des Plugins gelöscht, die anderer Plugins bleiben.
- **AC-4** `weather-enrich` fragt in einem zweiten Host-Prozess dieselbe Stelle und Stunde nicht noch einmal ab: Ein lokaler HTTP-Server zählt genau eine Anfrage für zwei Läufe über dasselbe Foto.
- **AC-5** `duplicate` meldet in einem zweiten Host-Prozess ein Foto als Duplikat eines im ersten Prozess importierten Fotos. Nach dem Löschen von `media.db` meldet es diese ID nicht mehr.
- **AC-6** `watch --once` mit 4 Workern auf 20 Dateien hinterlässt für jede Datei den Eintrag `sha256:<hash>` von `duplicate`, in 5 Wiederholungen ohne Verlust.
- **AC-7** Ein Schlüssel über 1 KiB und ein Wert über 8 MiB werden mit einem Fehler abgelehnt, der die Grenze nennt; ein vorhandener Wert bleibt erhalten. Ein Wert von genau 8 MiB wird gespeichert.
- **AC-8** `flagme-host kv clear` löscht alle Einträge, `kv clear --plugin weather-enrich` nur die dieses Plugins. Beide melden die Anzahl und enden mit Exit-Code `0`; ein unbekanntes Argument endet mit Exit-Code `2`.
- **AC-9** Eine `media.db` aus 0.8.0 (Testdatei `storage-0.8.0`) bekommt beim Start die Tabelle `kv_store`; ihre Dokumente bleiben unverändert.
- **AC-10** README, Deployment Guide, Plugin Development Guide, `docs/security_de.md`, arc42 und CHANGELOG beschreiben die Lebensdauer der Einträge, die Trennung je Plugin, die Grenzen und `kv clear`.
