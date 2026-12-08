# Architecture diagrams

Index of the architecture diagrams of `wasm_geo-host`. The explanations live in [arc42](../arc42.md); this file only lists the diagrams, their sources and how to render them (ADR [0020](../adr/0020-architecture-diagrams-d2.md)).

State: 2026-12-08, based on `main` at `4b35b6e`.

## Diagrams

| No. | Diagram | Focus | arc42 section | SVG |
|---|---|---|---|---|
| 00 | System context | Users, files, database and external services around `flagme-host` | §3 Fachlicher Kontext | [00-system-context.svg](00-system-context.svg) |
| 00 | System context (C4) | Same scope in C4 notation, Structurizr | §3 Fachlicher Kontext | [SystemContext.svg](structurizr/SystemContext.svg), [legend](structurizr/SystemContext-key.svg) |
| 01 | Building blocks | Crates, WIT contract, 12 plugins, tools | §5 Whitebox Gesamtsystem | [01-building-blocks.svg](01-building-blocks.svg) |
| 02 | Host components | Modules of `crates/host` | §5 Ebene 2 | [02-host-components.svg](02-host-components.svg) |
| 03 | Pipeline flow | Stage order, working image, privacy gate (fail closed) | §6 Laufzeitsicht | [03-pipeline-flow.svg](03-pipeline-flow.svg) |
| 04 | Process sequence | One photo through the sandbox and capability check | §6 Laufzeitsicht | [04-process-sequence.svg](04-process-sequence.svg) |
| 05 | Watch sequence | Debounce, duplicate check, filing | §6 Laufzeitsicht | [05-watch-sequence.svg](05-watch-sequence.svg) |
| 06 | Reprocess sequence | Replacing a stored document | §6 Laufzeitsicht | [06-reprocess-sequence.svg](06-reprocess-sequence.svg) |
| 07 | Deployment | Single node, local volume, sensitive storage | §7 Verteilungssicht | [07-deployment.svg](07-deployment.svg) |
| 08 | Capability matrix | Default grants per plugin | §8 Querschnittliche Konzepte | [08-capability-matrix.svg](08-capability-matrix.svg) |
| 09 | Database schema | Tables of `media.db` | §8 Querschnittliche Konzepte | [09-database-schema.svg](09-database-schema.svg) |

`_classes.d2` holds the shared layout settings and styles; every diagram imports it.

## Sources

Each `.d2` file names its sources in its header comment. The main ones:

- `Cargo.toml`, `constitution.md`, `wit/media-plugin.wit`
- `config.yaml` (pipeline, grants, limits), `Makefile`
- `crates/host/src/`: `main.rs`, `config.rs`, `pipeline.rs`, `runtime.rs`, `component.rs`, `capabilities.rs`, `kv.rs`, `storage.rs`, `watcher.rs`, `reprocess.rs`, `server.rs`
- `crates/sdk/src/lib.rs` (`display_source`)
- `crates/host/migrations/20261125000000_init.sql`, `crates/host/migrations/20261130000000_kv_store.sql`
- ADRs 0003, 0004, 0006–0018, 0020

## Rendering

Requirements: [D2](https://d2lang.com) 0.10 or later (TALA layout built in) and the [Structurizr CLI](https://docs.structurizr.com/cli).

```bash
docs/architecture/render.sh
```

The script renders every `NN-*.d2` file to SVG and then runs `structurizr/render.sh` (validate and export of `workspace.dsl`). Commit the `.d2`/`.dsl` source together with the rendered SVG.
