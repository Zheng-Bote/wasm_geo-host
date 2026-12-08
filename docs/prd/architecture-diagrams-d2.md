---
feature: architecture-diagrams-d2
status: active
archive-after:
touches:
  - docs/prd/architecture-diagrams-d2.md
  - docs/adr/0020-architecture-diagrams-d2.md
  - .sdd/adr-lock.json
  - docs/architecture/**
  - docs/arc42.md
  - docs/img/**
  - README.md
  - docs/deployment-guide.md
  - docs/plugin-development-guide.md
  - AGENTS.md
  - .github/pull_request_template.md
  - crates/host/tests/architecture_docs_test.rs
  - CHANGELOG.md
---

# PRD — Architekturdiagramme mit D2 und C4 (`architecture-diagrams-d2`)

## Problem

Die Architektur war in zwei unverbundenen Bildsätzen dargestellt:

1. Sieben Mermaid-Blöcke in `docs/arc42.md` (Kontext, Bausteine, Ebene 2, drei Sequenzen, Verteilung).
2. Sechs handgezeichnete SVG/HTML-Bilder in `docs/img/` ohne bearbeitbare Quelle, eingebunden in README, Deployment-Guide und Plugin-Guide.

Beide überschneiden sich, und die Bilder in `docs/img/` widersprechen dem Code: Die Capability-Matrix unterschied Lesen und Schreiben, obwohl der Grant `filesystem` `fs-read`, `fs-write` und `fs-modified` nur gemeinsam erlaubt. Nichts prüft, ob die Bilder zum Code passen.

## Ziel

Jedes Architekturdiagramm gibt es genau einmal als D2-Quelle mit gerendertem SVG in `docs/architecture/` (ADR 0020). Der System Context hat zusätzlich eine C4-Ansicht mit Structurizr. `docs/arc42.md` bindet die SVGs ein und erklärt sie; `docs/architecture/README.md` ist nur Index. Ein Integrationstest prüft Vollständigkeit, Verweise und die Übereinstimmung der Capability-Matrix mit `config.yaml`.

## Nutzer

- **Entwickler und Agenten**, die die Architektur verstehen oder ändern wollen und eine bearbeitbare, belegte Quelle brauchen.
- **Reviewer**, die prüfen, ob ein PR Architektur und Diagramme zusammen ändert.

## Umfang

- **Diagramme:** `docs/architecture/00-system-context` bis `09-database-schema` (`.d2` + `.svg`), gemeinsame Klassen in `_classes.d2`, Layout TALA, englische Beschriftungen.
- **C4:** `docs/architecture/structurizr/workspace.dsl`, `SystemContext.svg`, `SystemContext-key.svg`, `render.sh`.
- **Rendern:** `docs/architecture/render.sh` rendert alle `NN-*.d2` und ruft `structurizr/render.sh` auf.
- **arc42:** alle Mermaid-Blöcke durch die SVGs ersetzt, je Diagramm 3–6 Erklärungspunkte; ADR 0020 in §9; neues Risiko 25 (Standard-Bind `0.0.0.0`).
- **Verweise:** README, Deployment-Guide und Plugin-Guide zeigen auf `docs/architecture/*.svg`; die sechs alten Diagramme in `docs/img/` (SVG und HTML) sind entfernt.
- **Arbeitsweise:** `AGENTS.md` und PR-Vorlage verlangen bei Architekturänderungen das Nachziehen von Diagramm und arc42.
- **Test:** `crates/host/tests/architecture_docs_test.rs`.
- **Dokumentation:** `CHANGELOG.md` (`[Unreleased]`).

## Nicht-Ziele

- **Kein Anwendungscode** wird geändert; der Befund zum Standard-Bind steht als Risiko in arc42 und wird eigens behandelt.
- **Kein Container-Betrieb:** `Deployments/` (Dockerfile, Docker/Podman) wird nicht betrachtet; die Verteilungssicht zeigt nur den Betrieb aus `dist/`.
- **Kein Rendern im Test:** Der Test prüft die committeten Dateien; er braucht weder `d2` noch `structurizr`.
- **Kein CI-Job** für das erneute Rendern; folgt mit dem CI-Issue.
- **Screenshots** in `docs/img/` bleiben unberührt.

## Akzeptanzkriterien

- **AC-1** Zu jeder Datei `docs/architecture/NN-*.d2` (zwei Ziffern, Bindestrich) gibt es daneben ein nicht leeres `NN-*.svg` mit `viewBox`, und zu jedem SVG in `docs/architecture/` gibt es die gleichnamige `.d2`-Quelle. `docs/architecture/structurizr/` enthält `workspace.dsl`, `SystemContext.svg` und `SystemContext-key.svg`. Jede `NN-*.d2` importiert `...@_classes`.
- **AC-2** `docs/arc42.md` enthält keinen Mermaid-Block und bindet jedes `docs/architecture/NN-*.svg` sowie `structurizr/SystemContext.svg` und `structurizr/SystemContext-key.svg` mindestens einmal ein.
- **AC-3** Jeder relative Link und jedes relative Bild in `docs/arc42.md`, `README.md`, `docs/deployment-guide.md`, `docs/plugin-development-guide.md` und `docs/architecture/README.md` zeigt auf eine vorhandene Datei, und keine dieser Dateien verweist auf `docs/img/architecture`, `pipeline-data-flow`, `sandbox-sequence`, `deployment`, `capability-security-matrix` oder `database-schema` (`.svg` oder `.html`).
- **AC-4** Kein SVG unter `docs/architecture/` enthält eine URL außer den Namensräumen `http://www.w3.org/2000/svg` und `http://www.w3.org/1999/xlink`; die Bilder laden nichts nach.
- **AC-5** Die Capability-Matrix `08-capability-matrix.d2` stimmt mit `config.yaml` überein: Für jedes Plugin aus `pipeline` steht seine Zeile mit derselben Positionsnummer, und eine Zelle `filesystem`, `http`, `kv` oder `secrets` ist genau dann `granted`, wenn das Plugin diesen Grant in `config.yaml` hat. Die Stufennummern in `03-pipeline-flow.d2` entsprechen derselben Reihenfolge.
- **AC-6** `docs/architecture/render.sh` und `docs/architecture/structurizr/render.sh` existieren und sind ausführbar.
