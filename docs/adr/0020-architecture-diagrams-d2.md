---
status: accepted
date: 2026-12-08
supersedes: []
references:
  - docs/arc42.md
---

# ADR 0020 — Architekturdiagramme als D2-Quellen; arc42 bleibt das einzige Architekturdokument

## Kontext

Die Architektur ist heute in zwei Diagrammbeständen dokumentiert, die nicht miteinander verbunden sind:

- **7 Mermaid-Diagramme** stehen direkt in `docs/arc42.md` (§3 Kontextabgrenzung, §5 Bausteinsicht, §6 Laufzeitsicht, §7 Verteilungssicht). GitHub rendert sie, aber Layout und Gestaltung lassen sich kaum steuern.
- **6 handgezeichnete SVG/HTML-Diagramme** liegen in `docs/img/` (PR #108): `architecture`, `pipeline-data-flow`, `sandbox-sequence`, `deployment`, `capability-security-matrix`, `database-schema`. README, Deployment-Guide und Plugin-Guide binden sie ein. Diese Bilder haben keine bearbeitbare Quelle und lassen sich nicht reproduzierbar neu erzeugen.

Dieselben Inhalte (Kontext, Bausteine, Pipeline, Deployment) existieren damit doppelt, und keine der beiden Fassungen lässt sich gegen den Code prüfen oder automatisch neu erzeugen. Ein dritter Bestand, etwa eine eigenständige `docs/architecture/README.md` mit eigenen Erklärungen, würde die Abweichung vergrößern.

Lokal verfügbar und getestet sind D2 v0.10.1 mit der Layout-Engine TALA (rendert ohne Wasserzeichen) sowie die Structurizr-CLI.

## Varianten

| Variante | Vorteile | Nachteile |
| :--- | :--- | :--- |
| **A. Status quo** (Mermaid in arc42 + `docs/img`) | <ul><li>Kein Aufwand.</li><li>Mermaid rendert ohne Build-Schritt auf GitHub.</li></ul> | <ul><li>Zwei Quellen je Diagramm; `docs/img` ist nicht reproduzierbar.</li><li>Schwaches Layout bei größeren Diagrammen.</li></ul> |
| **B. Alles in Mermaid** | <ul><li>Eine Textquelle, kein Render-Schritt.</li></ul> | <ul><li>Layout und Gestaltung reichen für Bausteinsicht, Capability-Matrix und Schema nicht aus.</li><li>Kein C4-Modell.</li></ul> |
| **C. D2 als einzige Quelle, SVG committet, arc42 erklärt** | <ul><li>Eine Textquelle je Diagramm, versionierbar und im Review lesbar.</li><li>Gutes Layout (TALA), einheitliche Gestaltung über Klassen.</li><li>Erklärungen an genau einer Stelle (arc42).</li></ul> | <ul><li>Render-Schritt nötig; die SVGs müssen nach jeder Änderung neu erzeugt und committet werden.</li><li>Zwei neue Werkzeuge in der Doku-Kette (D2, Structurizr).</li></ul> |
| **D. Wie C, aber mit eigenständiger `docs/architecture/README.md` als Hauptdokument** | <ul><li>Entspricht der Vorlage „Architektur-Diagramme mit D2“ unverändert.</li></ul> | <ul><li>Konkurriert mit arc42 (`artifacts.architecture`); Erklärungen an zwei Stellen.</li></ul> |

## Entscheidung

Variante C.

1. **Quelle:** Jedes Architekturdiagramm existiert genau einmal als D2-Datei unter `docs/architecture/`, fortlaufend nummeriert und in kebab-case (`00-system-context.d2` …). Daneben liegt das gerenderte `.svg`, das committet wird. Layout-Engine ist TALA (`d2 --layout=tala`), Theme `0`. Die SVGs sind eigenständig: keine externen Fonts, Icons oder URLs.
2. **Beschriftungen auf Englisch**, auch wenn arc42 deutsch ist. So können README und die englischen Guides dieselben SVGs einbinden.
3. **C4 Level 1:** Der Systemkontext liegt zusätzlich als Structurizr-Modell unter `docs/architecture/structurizr/` (`workspace.dsl`, `SystemContext.svg`, `SystemContext-key.svg`, `render.sh`). Er ist die zweite Darstellung von `00-system-context` und bekommt keine eigene Nummer.
4. **arc42 bleibt das einzige Architekturdokument.** Es bindet die SVGs in den passenden Abschnitten ein und erklärt sie. `docs/architecture/README.md` ist nur Index (Tabelle der Diagramme mit arc42-Abschnitt), Render-Anleitung und Quellenliste.
5. **Ablösung:** Die 7 Mermaid-Blöcke in `docs/arc42.md` und die 6 Bilder in `docs/img/` (`.svg` und `.html`) werden durch D2-Diagramme ersetzt und entfernt. README, `docs/deployment-guide.md` und `docs/plugin-development-guide.md` verweisen danach auf `docs/architecture/*.svg`. Die Bildschirmfotos (`docs/screenshots/`) sind keine Architekturdiagramme und bleiben.
6. **Belegpflicht:** Jedes Element eines Diagramms ist durch Code, Konfiguration, Tests oder ein ADR belegt. Vermutungen werden mit `?` markiert und in arc42 als Annahme geführt.
7. **Pflege:** Ein PR, der Architektur ändert (Komponente, Capability, Datenfluss, Schema, Deployment), passt die betroffene `.d2` an, rendert mit `docs/architecture/render.sh` neu und aktualisiert arc42. Die PR-Vorlage bekommt dafür eine Checkbox. Das Review (Agy) prüft Diagramm ↔ Code.

## Konsequenzen

- **Positiv:** Eine Quelle je Diagramm, reproduzierbar und im Diff prüfbar; arc42 und Diagramme bleiben gemeinsam aktuell, auch bei der Nachführung je Release (`artifacts.architecture`).
- **Positiv:** Einheitliche Gestaltung über alle Diagramme.
- **Negativ:** Wer Diagramme ändert, braucht lokal D2 ≥ 0.10 und für C4 die Structurizr-CLI. Die CI rendert vorerst nicht; ein Drift-Check (neu rendern und `git diff --exit-code`) ist ein mögliches Folge-Issue.
- **Negativ:** Mermaid-Diagramme rendern auf GitHub ohne Build-Schritt; dieser Komfort entfällt.
- **Neutral:** Keine Auswirkung auf Code, WIT oder Laufzeit.
