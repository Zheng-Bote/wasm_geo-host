# WASM Geo Host

[![Rust](https://img.shields.io/badge/rust-1.97%2B-orange.svg)](https://www.rust-lang.org/)
[![WebAssembly Component Model](https://img.shields.io/badge/wasm-component--model-purple.svg)](https://component-model.bytecodealliance.org/)
[![Wasmtime](https://img.shields.io/badge/runtime-wasmtime-blue.svg)](https://wasmtime.dev/)
[![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green.svg)](NOTICE)

**WASM Geo Host** is a production-ready media processing and ingestion platform written in 100% Rust. It executes image enrichment, geolocation, computer vision tagging, duplicate detection, weather context, OCR, face detection, and privacy redaction inside isolated WebAssembly Components using Wasmtime and WASI 0.2.

---

<!-- START doctoc generated TOC please keep comment here to allow auto update -->

<details>
<summary>Table of Contents</summary>

- [Architecture (C4 Model)](#architecture-c4-model)
- [Pipeline Execution Workflow](#pipeline-execution-workflow)
- [Included Plugins (12 WASI Plugins)](#included-plugins-12-wasi-plugins)
- [Setup & Prerequisites](#setup-prerequisites)
  - [macOS](#macos)
  - [Linux (Ubuntu / Debian / RHEL)](#linux-ubuntu-debian-rhel)
- [Build & Test](#build-test)
- [Usage & CLI Commands](#usage-cli-commands)
  - [1. Configure Capabilities and Pipeline (`config.yaml`)](#1-configure-capabilities-and-pipeline-configyaml)
  - [2. Hardware Profiles](#2-hardware-profiles)
  - [3. Single Media Processing (`flagme-host process`)](#3-single-media-processing-flagme-host-process)
  - [3b. Streaming Mode (`flagme-host stream`)](#3b-streaming-mode-flagme-host-stream)
  - [4. Full-Text Search FTS5 (`flagme-host search`)](#4-full-text-search-fts5-flagme-host-search)
  - [5. Vector Similarity Search (`flagme-host similar`)](#5-vector-similarity-search-flagme-host-similar)
  - [6. Directory Watcher & Batch Ingest (`flagme-host watch`)](#6-directory-watcher-batch-ingest-flagme-host-watch)
  - [6b. Reprocess Ingested Photos (`flagme-host reprocess`)](#6b-reprocess-ingested-photos-flagme-host-reprocess)
  - [6c. Plugin Cache (`kv` capability, `flagme-host kv clear`)](#6c-plugin-cache-kv-capability-flagme-host-kv-clear)
  - [7. Embedded Web Dashboard & REST/GeoJSON API (`flagme-host serve`)](#7-embedded-web-dashboard-restgeojson-api-flagme-host-serve)
    - [REST & GeoJSON Endpoints:](#rest-geojson-endpoints)
- [Dual-Mode & Advanced Pipeline Execution Models](#dual-mode-advanced-pipeline-execution-models)
  - [Advanced Pipeline Models](#advanced-pipeline-models)
- [Documentation & Spec-Driven Development (SDD)](#documentation-spec-driven-development-sdd)
- [License & Attribution](#license-attribution)

</details>

<!-- END doctoc generated TOC please keep comment here to allow auto update -->

---

## Architecture (C4 Model)

![WASM Geo Host System Architecture](docs/img/architecture.svg)

*System architecture of `flagme-host`: the Rust host process supervises all media ingestion (`CLI` / `watch`), runs each of the 12 plugins inside an isolated Wasmtime WASI 0.2 sandbox via the typed `WIT 0.4` contract (`wit/media-plugin.wit`), and mediates every filesystem, outbound HTTPS (`ureq`), and persistent KV request through the `Capability Guard` (zero ambient authority). Enriched `UnifiedDocument` payloads are persisted transactionally in `media.db` via bundled `rusqlite` (FTS5 + vector embeddings) and served locally by the optional Axum developer dashboard.*

```mermaid
flowchart TD
    user["User / Browser / Ingest Client"]

    subgraph Platform["WASM Geo Host Platform (flagme-host)"]
        cli["CLI Engine\n(process, stream, search, similar, watch, serve)"]
        web["Embedded Axum Web Server\n(Dashboard, REST, GeoJSON)"]
        watcher["Directory Watcher\n(notify + Worker Task Pool)"]
        config["Config Manager\n(config.yaml)"]
        cap_manager["Capability Sandbox\n(Least Privilege Guard)"]
        orchestrator["Pipeline Orchestrator\n(Sequential / Chained)"]
        runtime["WASM Component Runtime\n(Wasmtime + WASI 0.2)"]
        storage["Storage Engine\n(SQLite media.db + FTS5 + Vector Embeddings)"]
    end

    subgraph Plugins["WASM Component Plugins (wit/media-plugin.wit)"]
        p_meta["metadata.wasm"]
        p_geo["reversegeo.wasm"]
        p_flag["countryflag.wasm"]
        p_thumb["thumbnail.wasm"]
        p_ai["ai-tagging.wasm"]
        p_dup["duplicate.wasm"]
        p_time["timeline.wasm"]
        p_weather["weather-enrich.wasm"]
        p_ocr["ocr-text.wasm"]
        p_face["face-detection.wasm"]
        p_privacy["privacy-redact.wasm"]
    end

    subgraph External["Host System & External Services"]
        fs["Host Filesystem\n(Incoming Media / Library)"]
        net["External APIs\n(Nominatim / Open-Meteo)"]
        db[("media.db\n(SQLite + FTS5 + Vectors)")]
    end

    user -->|"CLI / Web / Import"| cli & web
    cli --> watcher
    watcher --> orchestrator
    cli --> orchestrator
    orchestrator -->|"Enforces Limits & Grants"| cap_manager
    cap_manager -->|"Invokes via WIT"| runtime
    runtime --> Plugins

    cap_manager -.->|"Authorized fs_read/fs_write"| fs
    cap_manager -.->|"Authorized http_get"| net
    orchestrator -->|"Persists UnifiedDocument"| storage
    storage --> db
    web --> storage
```

---

## Pipeline Execution Workflow

![Media Pipeline Data Flow and Privacy Gate](docs/img/pipeline-data-flow.svg)

*Role-scoped data flow across the 12-stage pipeline: the host first validates stage ordering and capability grants before running metadata extraction, upright working-image conversion (`image-convert` → unredacted `cache/working/`), and the 8 enrichment/ML stages (reverse geocoding, CLIP tagging, duplicate hashing, timeline, weather, PP-OCRv5, and 4-orientation YuNet face detection). `privacy-redact` acts as the fail-closed privacy gate for faces, licence plates, and GPS fuzzing; `thumbnail` reads exclusively via `display_source` to emit redacted AVIF previews before `Storage` commits the document to `media.db`.*

Every media file is passed as a `UnifiedDocument` through the configured plugin pipeline:

```mermaid
flowchart LR
    photo["Input Photo"] --> meta["1. metadata\n(EXIF, IPTC, XMP)"]
    meta --> conv["2. image-convert\n(Working Image JPEG)"]
    conv --> geo["3. reversegeo\n(Coordinates to City)"]
    geo --> flag["4. countryflag\n(ISO Code to Flag Emoji)"]
    flag --> ai["5. ai-tagging\n(CLIP)"]
    ai --> dup["6. duplicate\n(SHA256 & pHash Indexing)"]
    dup --> time["7. timeline\n(Timestamp Resolution)"]
    time --> weather["8. weather-enrich\n(Open-Meteo Historical)"]
    weather --> ocr["9. ocr-text\n(PP-OCRv5)"]
    ocr --> face["10. face-detection\n(YuNet)"]
    face --> privacy["11. privacy-redact\n(Pixelate / Blur / GPS Fuzz)"]
    privacy --> thumb["12. thumbnail\n(AVIF from the redacted image)"]
    thumb --> db[("SQLite Persistence\n(FTS5 & Vector Embeddings)")]
```

---

## Included Plugins (12 WASI Plugins)

| Plugin | Capability Requirements | Description |
| :--- | :--- | :--- |
| **`metadata`** | `filesystem` | Lossless extraction of EXIF, IPTC, and XMP tags; preserves all vendor metadata in `raw_tags`. |
| **`image-convert`** | `filesystem` | Turns JPEG, PNG, TIFF, BMP, WebP, HEIC/HEIF and AVIF into one upright JPEG working image (EXIF orientation or HEIF `irot`/`imir` applied, ICC profile kept, no EXIF/GPS) with the pure-Rust decoders `image`, `heic-rs` and `oxideav-avif`. All pixel plugins read it ([ADR 0011](docs/adr/0011-working-image-pure-rust-decoders.md)). |
| **`reversegeo`** | `http`, `kv` | Resolves lat/lon coordinates to country, region, county, and city via an embedded offline GeoNames gazetteer (162k places, CC BY 4.0) and an optional online OSM/Nominatim fallback. |
| **`countryflag`** | _(none)_ | Completely offline ISO-3166 database returning localized country names, Unicode flag emojis (e.g. 🇩🇪), continents, and regions. |
| **`thumbnail`** | `filesystem` | Runs last and writes **AVIF** previews (128px, 512px, 1024px; `format: jpeg` optional) in pure Rust. With redacted faces it scales the redacted image; if redaction was required but failed it writes none (fail closed, [ADR 0012](docs/adr/0012-redacted-avif-thumbnails.md)). |
| **`ai-tagging`** | `filesystem` | Image embeddings and tags from a fixed list with OpenAI CLIP ViT-B/32 (int8, MIT) via `rten` in the sandbox; the model file comes from `make models` ([ADR 0010](docs/adr/0010-ai-tagging-clip.md)). Powers `flagme-host similar`. |
| **`duplicate`** | `filesystem`, `kv` | Generates cryptographic SHA256 and perceptual difference hashes (`phash`) to detect duplicates. |
| **`timeline`** | `filesystem` | Resolves and normalizes conflicting timestamps (EXIF original vs. XMP authoring vs. filesystem modtime). |
| **`weather-enrich`** | `http`, `kv` | Historical weather enrichment via Open-Meteo API (temperature, WMO weather codes, weather emojis, humidity). |
| **`ocr-text`** | `filesystem` | Reads text (Latin script incl. umlauts and ß) with the embedded PaddleOCR PP-OCRv5 models (Apache-2.0) via `rten` in the sandbox: lines with boxes and confidences, indexed into full-text search ([ADR 0009](docs/adr/0009-plugin-inference-rten.md)). |
| **`face-detection`** | `filesystem` | Detects faces with the embedded YuNet model (MIT) via the pure-Rust engine `rten` in the sandbox: normalised boxes, confidences and five landmarks; `privacy-redact` uses them to obfuscate faces ([ADR 0009](docs/adr/0009-plugin-inference-rten.md)). |
| **`privacy-redact`** | `filesystem` | Privacy sanitization: visual obfuscation of detected faces and licence plates (pixelate/blur/blackout; plates are the OCR text regions of `ocr-text` that look like a plate, [ADR 0015](docs/adr/0015-redact-plates-from-ocr.md)), EXIF serial stripping, and GPS coordinate fuzzing. |

---

## Setup & Prerequisites

### macOS

1. **Install Rust**:
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
2. **Add WASM target**:
   ```bash
   rustup target add wasm32-wasip2
   ```
   A C compiler is needed for the bundled SQLite and the TLS library (`xcode-select --install` if the Xcode Command Line Tools are missing). No `sqlite3` program is needed: the host has SQLite built in ([ADR 0016](docs/adr/0016-storage-rusqlite.md)).

### Linux (Ubuntu / Debian / RHEL)

1. **Install Rust and build essentials**:
   ```bash
   # Debian / Ubuntu
   sudo apt update && sudo apt install -y build-essential pkg-config libssl-dev curl ca-certificates  # build-essential: C compiler for the bundled SQLite; curl only for rustup; ca-certificates for HTTPS of the http capability
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
2. **Add WASM target**:
   ```bash
   rustup target add wasm32-wasip2
   ```

---

## Build & Test

Build the entire workspace:

```bash
cargo build --all
```

Build everything for a release (sdd gates, tests, host, plugin components, WASI and native plugin CLIs, packages in `dist/packages`) with `make release`; `make help` lists the single steps (`make host`, `make components`, …).

Compile all plugins to WebAssembly Components (`wasm32-wasip2`, `media-plugin` world). `flagme-host` loads plugins **only** from these components ([ADR 0003](docs/adr/0003-wasm-component-execution.md)); `plugin_dir` in `config.yaml` points at the output directory `target/wasm32-wasip2/release`:

```bash
cargo build --release --target wasm32-wasip2 --lib --features component \
  -p flagme-plugin-metadata -p flagme-plugin-image-convert -p flagme-plugin-reversegeo -p flagme-plugin-countryflag \
  -p flagme-plugin-thumbnail -p flagme-plugin-ai-tagging -p flagme-plugin-duplicate \
  -p flagme-plugin-timeline -p flagme-plugin-weather-enrich -p flagme-plugin-ocr-text \
  -p flagme-plugin-face-detection -p flagme-plugin-privacy-redact
```

The result is `target/wasm32-wasip2/release/flagme_plugin_<name>.wasm` per plugin. Without `--features component` the same command builds plain libraries, which the host rejects.

Run the complete test suite; the host tests build the components themselves (same command as above) and run against them:

```bash
cargo test --workspace
```

---

## Usage & CLI Commands

Run `flagme-host --help` (`-h`, `help`) to list all subcommands or `flagme-host --version` (`-V`) to print the version (exit code `0`, without reading `config.yaml` or creating `media.db` / `cache/`). An unknown leading option (starting with `-`) prints an error and the usage on stderr and exits with code `2`.

### 1. Configure Capabilities and Pipeline (`config.yaml`)

Edit `config.yaml` to specify which plugins are enabled, execution order, and granted sandbox permissions. Each enabled plugin is loaded from `plugins.<name>.path` if set, else from `<plugin_dir>/flagme_plugin_<name>.wasm` (`-` → `_`); a missing component stops the host. `resource_limits` cap the linear memory (`max_memory_bytes`) and run time (`timeout_ms`) of every plugin call; `plugins.<name>.resource_limits` replaces either value for one plugin (higher or lower), missing fields inherit the global value, and an invalid value or unknown key is reported as a warning and falls back to the global value. Compiled components are cached in `component_cache_dir` ([ADR 0004](docs/adr/0004-component-cache.md)), so later starts skip compilation; the host creates the directory with mode `0700` and uses it only if it is a real directory owned by the host user that neither group nor others can write; otherwise it warns and compiles on every start. `component_cache: false` turns the cache off:

```yaml
database_path: 'media.db'
plugin_dir: 'target/wasm32-wasip2/release' # components: flagme_plugin_<name>.wasm
component_cache: true # default
component_cache_dir: 'cache/components' # default, relative to the working directory

resource_limits:
  max_memory_bytes: 268435456 # 256 MB
  timeout_ms: 10000 # 10s

pipeline:
  - metadata
  - image-convert
  - reversegeo
  - countryflag
  - ai-tagging
  - duplicate
  - timeline
  - weather-enrich
  - ocr-text
  - face-detection
  - privacy-redact
  - thumbnail # after privacy-redact; the host rejects another order while redact_faces is on (ADR 0012)

plugins:
  metadata:
    enabled: true
    capabilities: ['filesystem']
  reversegeo:
    enabled: true
    capabilities: ['http', 'kv']
  countryflag:
    enabled: true
    capabilities: []
  thumbnail:
    enabled: true
    capabilities: ['filesystem']
    resource_limits: # optional, overrides the global values for this plugin
      max_memory_bytes: 1073741824 # 1 GB
      timeout_ms: 30000
  ai-tagging:
    enabled: true
    capabilities: ['filesystem']
  duplicate:
    enabled: true
    capabilities: ['filesystem', 'kv']
  timeline:
    enabled: true
    capabilities: ['filesystem']
  weather-enrich:
    enabled: true
    capabilities: ['http', 'kv']
  ocr-text:
    enabled: true
    capabilities: ['filesystem']
  face-detection:
    enabled: true
    capabilities: ['filesystem']
  privacy-redact:
    enabled: true
    capabilities: ['filesystem']
```

---

### 2. Hardware Profiles

`config.yaml` is the default. Six more profiles are tuned to the hardware; all of them enable every plugin, including `image-convert` ([ADR 0011](docs/adr/0011-working-image-pure-rust-decoders.md)).

| Profile | Hardware | Global limit per sandbox | `image-convert` | Recommended `watch --workers` | Notes |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `config.yaml` | default | 256 MB, 10 s | 1 GB, 30 s, up to 50 MP | 4 (default) | Thumbnails 128/512/1024 px |
| `config_2cores_4GB.yaml` (formerly `config.docker.yaml`) | 2 CPU cores, 4 GB RAM (small VM, mini PC, NAS) | 256 MB, 20 s | 1 GB, 60 s, up to 50 MP | 1 (2 for photos up to 24 MP) | Longer timeouts (OCR, CLIP, AVIF thumbnails 60 s); thumbnails 128/512/1024 px, AVIF quality 60 |
| `config_cpu_8GB.yaml` | CPU-only, 4–8 cores, 8 GB RAM (x86-64 or ARM) | 256 MB, 15 s | 1 GB, 45 s, up to 50 MP | 4 | OCR and CLIP 45 s, thumbnails 30 s; 128/256/512/1024 px, AVIF quality 70 |
| `config_cpu_32GB.yaml` (new) | CPU-only, 8–16 cores, 32 GB RAM (x86-64 or ARM) | 1 GB, 30 s | 3 GB, 60 s, up to 100 MP | 8 | OCR and CLIP 45 s (CLIP 1 GB), thumbnails 30 s; 128/256/512/1024 px, AVIF quality 75 |
| `config_cpu_64GB.yaml` (new) | CPU-only, 16–32 cores, 64 GB RAM (x86-64 or ARM) | 2 GB, 30 s | 4 GB, 60 s, up to 100 MP | 12 | As 32 GB, plus 8 tags and up to 500 OCR lines |
| `config_mac-studio_32GB.yaml` (formerly `config.mac-studio.yaml`) | Apple Silicon, 32 GB unified memory | 4 GB, 60 s | 4 GB, 120 s, up to 100 MP | 6 | Thumbnails up to 1024 px, AVIF quality 80; `privacy-redact` blackout, GPS to 4 decimals |
| `config_mac-studio_64GB.yaml` | Mac Studio M5 Max, 64 GB unified memory | 4 GB, 60 s | 6 GB, 120 s, up to 100 MP | 8 | Thumbnails up to 1024 px, AVIF quality 80; 8 tags; up to 500 OCR lines |

Limits apply per plugin sandbox and are upper bounds, not reservations. Each watcher worker runs one plugin at a time, so the peak memory is about *workers × largest limit* plus ≈ 0.5 GB for the host. The worker count is set only with `flagme-host watch --workers <N>`; every profile names its recommendation in its header comment. The smaller profiles use longer timeouts because inference and AVIF encoding on few cores are slower. Each plugin runs single-threaded in its sandbox, so the larger CPU profiles use their cores for more parallel workers, not for a faster single photo. All profiles write AVIF thumbnails of at most 1024 px: a 2048 px AVIF takes ≈ 9 s per photo ([ADR 0012](docs/adr/0012-redacted-avif-thumbnails.md)). The values of `config_2cores_4GB.yaml`, `config_cpu_8GB.yaml`, `config_cpu_32GB.yaml`, `config_cpu_64GB.yaml` and `config_mac-studio_64GB.yaml` are derived from the measurements in ADR 0011 and [`docs/archive/design/image-convert.md`](docs/archive/design/image-convert.md), not measured on that hardware.

```bash
cargo run -p flagme-host -- process /media/photo.heic --config config_cpu_8GB.yaml
cargo run -p flagme-host -- watch /media/inbox --config config_mac-studio_64GB.yaml --workers 8
```

---

### 3. Single Media Processing (`flagme-host process`)

Processes a single media file through the configured pipeline of Wasm components and stores the result in `media.db`. Every plugin call runs in a fresh Wasmtime store without ambient authority (no preopened directories, environment, stdin or sockets); file, HTTP, KV and secret access goes only through the capabilities granted in `config.yaml`:

```bash
cargo run -p flagme-host -- process Examples/sample.jpg --config config.yaml
```

**Logging:** host and plugin messages go to **stderr** (with the plugin name), the document JSON to **stdout**. The level comes from `RUST_LOG` (default `warn`):

```bash
RUST_LOG=info cargo run -p flagme-host -- process photo.jpg --config config.yaml 2>run.log >doc.json
```

---

### 3b. Streaming Mode (`flagme-host stream`)

Runs the same embedded component pipeline as `process` (one store per stage) and prints the final document; no external `wasmtime` CLI is needed. See [docs/pipeline_host_supervisor.md](docs/pipeline_host_supervisor.md) for a real example output:

```bash
cargo run -p flagme-host -- stream Examples/sample.jpg --config config.yaml
```

---

### 4. Full-Text Search FTS5 (`flagme-host search`)

Queries the built-in SQLite FTS5 full-text index across AI tags, locations, country, camera model, description, and OCR text with BM25 ranking:

```bash
cargo run -p flagme-host -- search "Berlin Sony sunset" --config config.yaml
```

---

### 5. Vector Similarity Search (`flagme-host similar`)

Finds similar photos using cosine similarity ranking over stored 512-D embedding vectors. Embeddings come from the `ai-tagging` vision model; without one (default, [ADR 0002](docs/adr/0002-plugins-without-engine-no-output.md)) no embeddings are stored and `similar` finds nothing:

```bash
cargo run -p flagme-host -- similar "doc_photo_1" --limit 10 --config config.yaml
```

---

### 6. Directory Watcher & Batch Ingest (`flagme-host watch`)

Runs a real-time event-driven directory ingestion daemon (using `notify`) with concurrent worker task pools, duplicate skipping, and automatic target directory organization:

```bash
cargo run -p flagme-host -- watch /media/import/ \
  --target-dir /media/library/ \
  --organize-by "{year}/{month}/{country}/{city}" \
  --workers 4 \
  --config config.yaml
```

`{year}`/`{month}` come from the capture time (`timeline.taken_at`). Photos without a capture time go to `Unknown_Year/00/…` (missing location: `Unknown_Country`/`Unknown_City`); the import time is never used as capture time.

**What you see.** Each file gets one line on **stdout**; log messages (`RUST_LOG`, default `warn`) go to stderr:

```text
[watcher] Processed 'IMG_0412.heic' -> id=doc_3f0c9a1e77b2 (Munich)
[watcher] Skipped 'IMG_0399.jpg': already ingested as doc_a32fabb4eb92 (not organized)
[watcher] Failed 'broken.jpg': <reason>
[watcher] Initial scan of "/media/import/": 44 files: 1 processed, 21 already ingested (skipped), 22 ignored (hidden/unsupported), 0 failed; watching for new files (Ctrl+C to stop)
```

- **Summary:** once all files that existed at start are processed, exactly one `Initial scan of …` line counts them; the daemon then keeps watching for new files.
- **Duplicates:** a file whose SHA-256 is already in `media.db` is not processed again and **stays where it is** (it is not organized); its line names the stored document.
- **Ignored files:** hidden files, macOS AppleDouble files (`._*`), derived files (`*.redacted.jpg`, `*.working.jpg`), anything below `cache/` and unsupported extensions are only counted; `RUST_LOG=info` lists each one.
- **Files still being written:** a new or changed file is processed only after it has been unchanged (no event, same size and modification time) for the settle time, and only once per copy. Files deleted before that are dropped; files that stay empty are ignored. The settle time is `watch.settle_ms` in the config (default **2000** ms; `config_2cores_4GB.yaml` uses 5000 for slow or network disks); `--settle-ms <MS>` on the command line wins (100–600000). The initial scan and `--once` do not wait.
- **Batch import with `--once`:** processes the existing files, prints the summary (ending in `done`) and exits without watching. The exit code is `0` if no file failed and `1` otherwise, so scripts and cron jobs can check it:

```bash
flagme-host watch /media/import/ --target-dir /media/library/ --config config.yaml --once || echo "some files failed"
```

- **Several workers, one database:** each document is saved in one transaction; a worker waits up to 10 s for another one's lock. A save that still fails is reported as `Failed` and stores nothing. Before the fix for #91, concurrent workers could lose documents or store them only partly while reporting `Processed`. Check an existing `media.db` with the optional `sqlite3` command-line tool (the host itself does not need it, ADR 0016)

  ```bash
  sqlite3 media.db "SELECT photo_id FROM documents_store WHERE photo_id NOT IN (SELECT id FROM photos);
                    SELECT id FROM photos WHERE id NOT IN (SELECT photo_id FROM documents_store);"
  ```

  Any id it prints is incomplete; `flagme-host reprocess --all` repairs it while the original is still there (section 6b). Photos missing completely are imported by the next `watch` run over their directory.

---

### 6b. Reprocess Ingested Photos (`flagme-host reprocess`)

Applies the **current** configuration to photos that are already in `media.db`, e.g. after changing `privacy-redact.style`, `gps_decimal_places` or the thumbnail `variants` ([ADR 0014](docs/adr/0014-reprocess-full-pipeline.md)):

```bash
flagme-host reprocess --all --config config.yaml --workers 4
flagme-host reprocess --id doc_36931b943728 --id doc_ede90d2409c7 --config config.yaml
flagme-host reprocess --all --config config.yaml --dry-run
```

- **Selection:** `--all` or one or more `--id <ID>` (exactly one of both). `--workers <N>` (1–64, default 1) processes photos in parallel; `--dry-run` only lists what would happen and changes nothing.
- **Whole pipeline from the original:** each photo runs through all stages again, read from its stored path; the document id stays. There is no selection of single plugins, because plugins change fields of earlier stages (e.g. `privacy-redact` rounds the coordinates).
- **Replaced, not merged:** the stored document is replaced in one database transaction; results that are now empty (e.g. fewer thumbnails) leave no old rows. Thumbnail files and redacted images that no document references any more are deleted.
- **Skipped:** a photo whose original is missing, empty or changed (SHA-256 differs) stays unchanged. **Failed:** if a stage fails, `media.db` keeps the previous state and nothing is deleted; files a stage wrote before the failure keep their new content.
- **Output:** one line per photo and a summary on stdout; exit code `0`, or `1` if a photo failed; invalid arguments exit with `2`.

```text
[reprocess] Processed 'apollo11.jpg' (doc_36931b943728)
[reprocess] Skipped 'IMG_0399.jpg' (doc_a32fabb4eb92): original not found at /media/library/2026/11/IMG_0399.jpg
[reprocess] 2 photos: 1 processed, 1 skipped, 0 failed
```

The run takes as long as importing the photos again. A running `serve` shows changed metadata only after a restart; changed thumbnails appear on the next page load ([ADR 0013](docs/adr/0013-thumbnail-cache-revalidation.md)).

### 6c. Plugin Cache (`kv` capability, `flagme-host kv clear`)

Plugins with the `kv` grant (`reversegeo`, `duplicate`, `weather-enrich`) keep their cache in the table `kv_store` of `media.db` ([ADR 0017](docs/adr/0017-persistent-kv.md)). It survives restarts, so `weather-enrich` asks Open-Meteo only once per place and hour, and `duplicate` finds duplicates of photos imported in earlier runs.

- **Per plugin:** a plugin sees only its own entries.
- **Per version and settings:** entries belong to a *generation* (component version + plugin settings). After an update or a settings change the plugin starts with an empty cache, and its old entries are deleted at the next start, so `reprocess` never gets stale place names. A new release therefore also empties the duplicate index; `reprocess --all` rebuilds it.
- **Limits:** keys up to 1 KiB, values up to 8 MiB.
- **Clear it** without extra tools:

```bash
flagme-host kv clear --config config.yaml                          # all plugins
flagme-host kv clear --plugin weather-enrich --config config.yaml  # one plugin
```

Deleting `media.db` removes the cache together with the library.

---

### 7. Embedded Web Dashboard & REST/GeoJSON API (`flagme-host serve`)

Launches the embedded HTTP web server powered by Axum with an interactive Leaflet world map, gallery view, full-text search, and REST/GeoJSON endpoints:

```bash
cargo run -p flagme-host -- serve --port 8080 --bind 0.0.0.0 --config config.yaml
```

Open your browser at `http://localhost:8080` to view the media dashboard (see [docs/screenshots.md](docs/screenshots.md) for screenshots of the map, gallery, and privacy redaction inspector).

> [!CAUTION]
> **The web dashboard (`serve`) is a developer tool**, a limited view for inspecting the pipeline results; unlike the pipeline and the plugins it is not production-ready. It has no authentication, TLS or access control: `--bind 0.0.0.0` makes all photos, metadata and thumbnails reachable for everyone on the network; prefer `--bind 127.0.0.1` and an SSH tunnel. Details: [security notes (German)](docs/security_de.md).

#### REST & GeoJSON Endpoints:
- `GET /api/photos?page=1&limit=50`: Paginated list of unified media documents.
- `GET /api/photos/:id`: Detailed `UnifiedDocument` JSON payload.
- `GET /api/photos/:id/thumbnail/:size`: Thumbnail file (`image/avif` or `image/jpeg`) with `Cache-Control: private, no-cache` and an `ETag` from the SHA-256 of the file content; a matching `If-None-Match` gets `304 Not Modified`, so reprocessed thumbnails show up on the next page load ([ADR 0013](docs/adr/0013-thumbnail-cache-revalidation.md)). Without a thumbnail file it answers `404`; it never serves the original or a placeholder ([ADR 0012](docs/adr/0012-redacted-avif-thumbnails.md)).
- `GET /api/map/markers`: GeoJSON `FeatureCollection` containing all geotagged photos with GPS Point coordinates and metadata.
- `GET /api/search?q=:query`: FTS5 full-text search API.

---

## Dual-Mode & Advanced Pipeline Execution Models

Every plugin in `plugins/*` supports **Dual-Mode** compilation:

1. **Wasm Component (`cdylib`, feature `component`)**: Exports the `media-plugin` world of [`wit/media-plugin.wit`](wit/media-plugin.wit) via `flagme_sdk::export_plugin!`; `flagme-host` loads it into its embedded Wasmtime runtime with capabilities and resource limits. Plugin crates are not linked into the host.
2. **Standalone WASI CLI Binary (`bin`)**: Executable directly via `wasmtime run -S cli-exit-with-code <plugin>.wasm` (built without the `component` feature; uses its own standalone capabilities, not the host sandbox).

### Advanced Pipeline Models

- **[Model 2a: Unix CLI Streaming Pipeline](docs/pipeline_unix_pipes.md)** — Pipe plugins together using standard shell pipes (`|`):
  ```bash
  wasmtime run -S cli-exit-with-code --dir Examples::/media \
      target/wasm32-wasip2/release/flagme-plugin-metadata.wasm /media/sample.jpg \
    | wasmtime run -S cli-exit-with-code target/wasm32-wasip2/release/flagme-plugin-reversegeo.wasm \
    | wasmtime run -S cli-exit-with-code target/wasm32-wasip2/release/flagme-plugin-countryflag.wasm \
    | jq .
  ```
- **[Model 2b: Component Composition](docs/pipeline_component_composition.md)** — Statically compose plugins into a single component (`wac compose` or `wasm-tools compose`) for zero-copy memory execution.
- **[Model 2c: `flagme-host stream`](docs/pipeline_host_supervisor.md)** — The embedded component runtime of the host, with capabilities, settings and resource limits from `config.yaml`.

---

## Documentation & Spec-Driven Development (SDD)

This repository strictly adheres to **Spec-Driven Development (SDD)** with zero-tolerance for untested code or specification drift:

- [Project Constitution](constitution.md)
- [Agent Guidelines (AGENTS.md)](AGENTS.md)
- [Build Instructions](docs/build-instructions.md)
- [Deployment Guide](docs/deployment-guide.md)
- [Plugin Development Guide](docs/plugin-development-guide.md)
- [Pipeline Model 2a: Unix CLI Streaming](docs/pipeline_unix_pipes.md)
- [Pipeline Model 2b: Component Composition](docs/pipeline_component_composition.md)
- [Pipeline Model 2c: `flagme-host stream`](docs/pipeline_host_supervisor.md)
- **PRD Specifications**: `docs/prd/*.md`
- **Technical Design Specs**: `docs/design/*.md`
- **Implementation Plans**: `docs/plans/*.md`

---

## License & Attribution

Licensed under the MIT or Apache 2.0 license. See [NOTICE](NOTICE) for third-party component acknowledgments.
