---
status: accepted
date: 2026-12-08
supersedes: []
references:
  - constitution.md
---

# ADR 0019 — Code-Invarianten in die Verfassung; AGENTS.md führt nur noch die Arbeitsweise

## Kontext

`AGENTS.md` enthielt unter „Rust Project Guidelines" zweierlei: dauerhafte Code-Invarianten (Fehlerbehandlung ohne `.unwrap()`/`.expect()`, idiomatischer Stil) und Arbeitsweise (Build-/Test-Kommandos, Tooling & MCP, minimale Diffs). Die Verfassung (`constitution.md`) ist das ranghöchste Artefakt und soll die systemweiten, dauerhaften Regeln des Projekts enthalten; `AGENTS.md` ist die Hinweisdatei für Agenten. Dieselbe Regel an zwei Stellen zu führen, lässt sie auseinanderdriften: `_Strikte Regeln_ 1` verlangt zwar bereits „sicherem, idiomatischem Rust", präzisiert das aber nicht.

## Varianten

| Variante | Vorteile | Nachteile |
| :--- | :--- | :--- |
| **A. Alles in `AGENTS.md` lassen** | <ul><li>Keine Verfassungsänderung nötig.</li></ul> | <ul><li>Die konkreten Code-Regeln blieben außerhalb des ranghöchsten Artefakts; Agenten, die nur die Verfassung lesen, sähen sie nicht.</li><li>Die Trennung „Invariante vs. Arbeitsweise" bliebe ungelöst.</li></ul> |
| **B. Alles in die Verfassung** | <ul><li>Eine einzige Quelle für allen Stoff.</li></ul> | <ul><li>Tool-/Workflow-Tipps (`cargo search`, MCP-Nutzung, minimale Diffs) sind keine systemweiten Regeln und würden die Verfassung aufblähen.</li></ul> |
| **C. Aufteilen: Invarianten → Verfassung, Arbeitsweise → `AGENTS.md`** | <ul><li>Jede Datei führt, was in ihre Definition passt: Verfassung = dauerhafte Regeln, `AGENTS.md` = Arbeitsweise.</li><li>Die Invarianten sind jetzt versioniert gebunden (dieses ADR, `_Strikte Regeln_ 5–7`).</li></ul> | <ul><li>Verfassungsänderung nötig.</li></ul> |

## Entscheidung

Variante C.

1. **Verfassung, `_Strikte Regeln_ 5–7** (Ergänzung, keine Umnummerierung von 1–4, weil andere ADRs sich darauf beziehen, z. B. 0002, 0009, 0016):
   - **5.** Produktionscode enthält keine `.unwrap()`- oder `.expect()`-Aufrufe; Fehler werden mit `?` propagiert — `anyhow` für Binaries/Apps, `thiserror` für Libraries.
   - **6.** Idiomatischer Stil: Iteratoren statt manueller Index-Schleifen, Borrowing (`&T`/`&str`) statt unnötiger `.clone()`, explizite Typen, wenn Typinferenz die Lesbarkeit verschlechtert.
   - **7.** Vor jedem Merge durchlaufen `cargo clippy --workspace --all-targets -- -D warnings` und `cargo test --workspace` ohne Fehler; der Code ist mit `cargo fmt --all` formatiert.
2. **`AGENTS.md`** führt weiter nur die Arbeitsweise (Build-/Test-Kommandos, Tooling & MCP, minimale Diffs) und verweist für die Invarianten auf die Verfassung.
3. Die bestehenden `_Strikte Regeln_ 1–4` bleiben unverändert.

## Konsequenzen

- **Positiv:** Die Code-Invarianten sind an das ranghöchste Artefakt gebunden; jede Änderung daran braucht künftig ein ADR mit `references`-Verweis auf die Verfassung.
- **Positiv:** `AGENTS.md` und Verfassung widersprechen sich nicht mehr; die Unschärfe von `_Strikte Regeln_ 1` („sicherem, idiomatischem Rust") ist durch die konkreten Regeln 5–7 aufgelöst.
- **Negativ:** Regel 7 überlappt teilweise `_Strikte Regeln_ 4 (`sdd gate pre-merge`); vor dem Merge müssen beide Gates grün sein.
- Der Eintrag in `.sdd/adr-lock.json` wird vom Menschen gesetzt (`sdd baseline`).