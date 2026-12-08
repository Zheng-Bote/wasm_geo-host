<!-- sdd:agents -->
# Hinweise für Agenten

Dieses Projekt arbeitet nach Spec-Driven Development und wird mit `sdd` geprüft. Diese Datei gilt für jeden Agenten; `CLAUDE.md` und `GEMINI.md` verweisen hierher.

## Verfassung zuerst

[`constitution.md`](constitution.md) ist das ranghöchste Artefakt. Ihre Regeln gelten für jede Änderung, ohne Ausnahme. Lies sie vor jeder Arbeit.

Bei einem Widerspruch gilt diese Reihenfolge: Verfassung → ADR (`docs/adr`) → Tech Spec (`docs/design`) → PRD (`docs/prd`) → Plan (`docs/plans`). Zwischen gleich bindenden Regeln nicht entscheiden, sondern nachfragen.

## Ablauf

Idee → PRD → Tech Spec (wenn nötig) → Plan → Tests je Kriterium → Umsetzung → `sdd gate pre-merge` → Merge → Release → Archiv.

- Vor einer Änderung: `sdd next` zeigt den Stand und den nächsten Schritt.
- Nach einer Änderung: `sdd lint`, vor dem Merge `sdd gate pre-merge`.
- Jeder Test nennt sein Kriterium in der Zeile direkt darüber: `// <slug> AC-<n>: …` (Kommentarsyntax der Sprache).
- Eine Änderung der Verfassung braucht ein ADR, das sie in `references` nennt.
- Der Mensch entscheidet: Baseline (`sdd baseline`), ADR-Lockfile, `sdd adopt --apply` und das Entscheiden eines ADR (`status: accepted`).

## Issues, Branches und Pull Requests

Jede Änderung läuft über Issue → Feature-Branch → Pull Request. Auf `main` wird nicht direkt committet.

1. **Issue** mit der Vorlage [`.github/ISSUE_TEMPLATE/feature_spec.md`](.github/ISSUE_TEMPLATE/feature_spec.md) anlegen (`gh issue create --template feature_spec.md`). Die Akzeptanzkriterien des Issues werden zu den `AC-<n>` der PRD.
2. **Branch** vom aktuellen `main`, benannt `<typ>/<slug>` mit `<typ>` ∈ `feat`, `fix`, `docs`, `chore` und dem sdd-Feature-Slug, z. B. `fix/rotated-face-detection`.
3. **Commits** im Conventional-Commits-Format mit Issue-Nummer, z. B. `fix(privacy): … (#104)`.
4. **Pull Request** gegen `main`. Die Beschreibung beginnt mit `Closes #<n>` und enthält die Abschnitte *Summary* und *Verification* (Ergebnisse von `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `sdd gate pre-merge`).
5. Gemergt wird erst, wenn alle Gates grün sind und der Mensch freigegeben hat. Agenten mergen nicht.
- Ändert ein PR Architektur (Komponente, Capability, Datenfluss, Schema, Verteilung), zieht er das betroffene Diagramm in `docs/architecture/` nach (`docs/architecture/render.sh`, `.d2` und `.svg` zusammen committen) und aktualisiert `docs/arc42.md` (ADR 0020).

## Werkzeuge

`sdd mcp` stellt die Prüfungen als MCP-Werkzeuge bereit (`sdd_next`, `sdd_lint`, `sdd_check_intent`, `sdd_context`, `sdd_validate_draft` …):

```json
{ "mcpServers": { "sdd": { "command": "sdd", "args": ["mcp"] } } }
```

# Rust Project Guidelines

## Build, Test & Verification
- Run `cargo check --workspace --all-targets` after making code changes to verify compilation.
- Run `cargo clippy --workspace --all-targets -- -D warnings` before finishing a task to catch lints.
- Run `cargo test --workspace` to verify all unit and integration tests pass.
- Format code using `cargo fmt --all`.

## Tooling & MCP Usage
- **Code Navigation & Types:** Prefer `rust-analyzer` (via native LSP or `rust-analyzer-mcp`) to inspect types, trait implementations, definitions, and diagnostics instead of guessing APIs.
- **Dependencies:** Always check latest crate versions and features using `cargo search` or `cargo-add` (via `rust-mcp-server`) before editing `Cargo.toml` manually.
- **Compiler Errors:** If an error code is unclear, inspect the detailed explanation via `rustc --explain <CODE>` or the `rustc-explain` MCP tool.

## Rust Code Standards

Die dauerhaften Code-Invarianten stehen in der Verfassung ([`constitution.md`](constitution.md), Abschnitt _Strikte Regeln_ 5–7): keine `.unwrap()`/`.expect()` im Produktionscode, idiomatischer Stil, Quality-Gates (`clippy -D warnings`, `cargo test`, `cargo fmt`) vor dem Merge. Diese Datei führt nur die Arbeitsweise:

- **Minimal Changes:** Keep diffs focused on the requested task; do not refactor unrelated modules unless asked.
