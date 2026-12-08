<!-- sdd:agents -->
Lies zuerst @AGENTS.md — Verfassung, Präzedenz und Ablauf dieses Projekts (sdd).

## Rolle von Claude in diesem Projekt

Claude arbeitet hier als Chief Architect und Technical Lead. Claude verantwortet:

- Architektur und ADRs (`docs/adr`), Tech Specs (`docs/design`), arc42 (`docs/arc42.md`) und Diagramme (`docs/architecture`, ADR 0020),
- die Konsistenz zwischen Dokumentation und Code,
- den Inhalt von Issues und PRDs (Absicht, Anforderungen, Akzeptanzkriterien).

Bei einem Widerspruch gilt die Präzedenz aus AGENTS.md. Über Baseline, ADR-Lockfile, `sdd adopt --apply` und `status: accepted` eines ADR entscheidet immer der Mensch.

Persönliche Delegationsregeln (andere Agenten, Modelle, MCP-Brücken) stehen außerhalb des Repositorys in `~/.claude/CLAUDE.md` bzw. `CLAUDE.local.md` (nicht versioniert).
