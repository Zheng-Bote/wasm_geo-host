---
feature: serve-bind-docs
status: active
archive-after:
touches:
  - docs/prd/serve-bind-docs.md
  - README.md
  - docs/deployment-guide.md
  - docs/security_de.md
  - docs/arc42.md
  - crates/host/tests/serve_bind_docs_test.rs
  - CHANGELOG.md
---

# PRD — Standard-Bind von `serve` dokumentieren (`serve-bind-docs`)

## Problem

`flagme-host serve` lauscht ohne `--bind` auf `0.0.0.0:8080`, also auf allen Netzwerkschnittstellen (`crates/host/src/main.rs`, `serve`). Der Server hat keine Anmeldung, kein TLS und keine Zugriffskontrolle (arc42, Risiken 20 und 25). Die Dokumentation verschweigt den Standard:

1. Das Beispiel in README §7 startet mit `--bind 0.0.0.0`; wer es kopiert, öffnet das Dashboard für das ganze Netz.
2. `docs/security_de.md` stellt `--bind 0.0.0.0` als bewusste Wahl dar.
3. `docs/deployment-guide.md` beschreibt `serve` gar nicht.

## Ziel

README, Deployment-Guide und Sicherheitshinweise nennen den Standard `0.0.0.0` deutlich und empfehlen `--bind 127.0.0.1`. Der Standard im Code bleibt (Entscheidung des Maintainers vom 2026-12-08). Ein Test schlägt fehl, wenn Code und Dokumentation beim Standard auseinanderlaufen.

## Nutzer

- **Betreiber**, die `serve` starten und wissen müssen, wer das Dashboard erreicht.
- **Entwickler**, die Beispiele aus der README kopieren.

## Umfang

- **README §7:** Beispiel mit `--bind 127.0.0.1`; ein Hinweis, dass `serve` ohne `--bind` auf `0.0.0.0` lauscht; der bestehende CAUTION-Block nennt den Standard.
- **Deployment-Guide:** neuer Abschnitt *Running the web dashboard (`serve`)* mit Standard `0.0.0.0:8080`, Empfehlung `--bind 127.0.0.1`, SSH-Tunnel (`ssh -L 8080:127.0.0.1:8080 <host>`) und Verweis auf `security_de.md`.
- **`docs/security_de.md`:** Zeile *Zugriff* und Empfehlung 1 nennen `0.0.0.0` als Standard ohne `--bind`.
- **arc42:** Risiko 25 nennt die Entscheidung und die Fundstellen; Risiko 20 nennt den Deployment-Guide als Quelle.
- **Test:** `crates/host/tests/serve_bind_docs_test.rs`.
- **Dokumentation:** `CHANGELOG.md` (`[Unreleased]`).

## Nicht-Ziele

- **Kein geänderter Standard** und keine Codeänderung; der Hilfetext von `flagme-host` bleibt.
- **Kein Container-Betrieb:** `Deployments/` wird nicht betrachtet.

## Akzeptanzkriterien

- **AC-1** In `README.md` steht keine Kommandozeile mit `serve` und `--bind 0.0.0.0`; das `serve`-Beispiel in Abschnitt 7 enthält `--bind 127.0.0.1`.
- **AC-2** `README.md`, `docs/deployment-guide.md` und `docs/security_de.md` nennen jeweils die Standard-Adresse, die `crates/host/src/main.rs` für `--bind` einsetzt, zusammen mit dem Wort `default` (englische Dateien) bzw. `Standard` (`security_de.md`) in derselben Zeile. Der Test liest die Standard-Adresse aus `main.rs` (das Literal in `unwrap_or_else(|| "…".to_string())` nach `"--bind"`), sodass eine Änderung im Code den Test scheitern lässt, bis die Dokumentation folgt.
- **AC-3** `docs/deployment-guide.md` hat eine Überschrift, die `serve` enthält; der Abschnitt darunter enthält `--bind 127.0.0.1`, `ssh -L` und einen Link auf `security_de.md`.
