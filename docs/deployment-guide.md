# Deployment Guide — WASM Geo Host

## Architecture Overview

![WASM Geo Host Single-Node Deployment](architecture/07-deployment.svg)

*Single-node deployment topology: `flagme-host` runs as a self-contained Rust binary with embedded Wasmtime and bundled SQLite (`rusqlite`), loading the 12 `WIT 0.4` Wasm components and the external CLIP ONNX model from disk. On the local volume (unencrypted, see [security notes](security_de.md)), `media.db` stores library metadata, FTS5 indexes, vector embeddings, and the plugin `kv_store`, `cache/thumbnails/` holds redacted AVIF previews, `cache/components/` (`0700`) caches compiled Wasm modules, and `cache/working/` holds sensitive **unredacted** working JPEGs that are never served over HTTP ([ADR 0011](adr/0011-working-image-pure-rust-decoders.md)). Outbound HTTPS (`Nominatim` and `Open-Meteo`) is performed exclusively in-process via `ureq` against the system CA store ([ADR 0007](adr/0007-http-client-rust.md)).*

WASM Geo Host is deployed as a single, self-contained binary (`flagme-host`) accompanied by:
- Configuration file (`config.yaml`)
- Plugin components (`flagme_plugin_<name>.wasm`, see [Build Instructions](build-instructions.md)) in the directory named by `plugin_dir` in `config.yaml`
- SQLite database (`media.db`)

Runtime requirements on the host system: for plugins with the `http` grant, the system certificate store (macOS keychain; on Linux the `ca-certificates` package). Outbound HTTP runs in-process with a Rust client ([ADR 0007](adr/0007-http-client-rust.md)), and the storage uses SQLite built into the host ([ADR 0016](adr/0016-storage-rusqlite.md)); no external program is needed. The `sqlite3` command-line tool is optional, for queries by hand. The host exits with an error if it cannot create or open `database_path`.

## Production Deployment Steps

1. **Deploy Binary & Config**:
   Place `flagme-host` and `config.yaml` into your application directory (e.g., `/opt/wasm-geo-host/`).

2. **Deploy the Plugin Components**:
   Copy the `flagme_plugin_*.wasm` components into a directory and set `plugin_dir` in `config.yaml` to it (or `path` per plugin). The host refuses to start if an enabled plugin's component is missing; there is no native fallback ([ADR 0003](adr/0003-wasm-component-execution.md)).

3. **Component Cache**:
   Compiled components are cached in `component_cache_dir` (default `cache/components`, relative to the working directory; [ADR 0004](adr/0004-component-cache.md)). Cached entries are loaded as native code into the host, so the directory is a trust boundary: the host creates it with mode `0700` and uses it only if it is a real directory (no symbolic link) owned by the host user and not writable by group or others. Otherwise it logs `component cache disabled: '<dir>': <reason>` and compiles on every start. Point `component_cache_dir` at a directory owned by the service user (e.g. `/var/cache/wasm-geo-host/components`), or set `component_cache: false`. Deleting the directory clears the cache; entries of a changed component or another wasmtime version are never reused.

4. **Configure Security Capabilities and Limits**:
   Edit `config.yaml` to specify exact capability grants per plugin. Follow the principle of least privilege:
   - Only plugins requiring filesystem reads receive the `filesystem` capability.
   - Only plugins requiring geocoding receive the `http` capability.
   - `resource_limits.max_memory_bytes` and `timeout_ms` are enforced for every plugin call.
   - `plugins.<name>.resource_limits` gives one plugin its own `max_memory_bytes` and/or `timeout_ms` (higher or lower than the global values; missing fields inherit them). Give image-decoding plugins (`thumbnail`, `duplicate`, `privacy-redact`) more and metadata-only plugins less. Invalid values or unknown keys are logged as warnings at start and fall back to the global value; run with `RUST_LOG=flagme_host=debug` to see the effective limits per plugin.

5. **Model file of `ai-tagging`**:
   `ai-tagging` reads the CLIP model from `models/clip-vit-b32-vision-int8.onnx` (setting `model_path`, relative to the working directory; [ADR 0010](adr/0010-ai-tagging-clip.md)). The release packages contain it; from source run `make models`. The plugin checks its SHA-256; without a valid file it logs `CLIP model unavailable … (run \`make models\`)` and stores no tags or embeddings. The shipped configs give the plugin `max_memory_bytes: 536870912` and `timeout_ms: 30000`.

6. **Outbound HTTP (`http` capability)**:
   Requests run in-process (`ureq` with rustls, [ADR 0007](adr/0007-http-client-rust.md)) with fixed limits: **2 s** in total per request, at most **1 MiB** per response and at most **5 redirects** (http/https only). Exceeding a limit fails the request with an error that names it; the plugin then leaves its fields empty and warns. TLS certificates are always verified against the system certificate store (macOS keychain; Linux needs `ca-certificates`); there is no switch to disable verification, and an untrusted certificate fails the request. Proxies are taken from the environment of the host process, as with common command-line tools: `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` (requests through a proxy use an HTTP `CONNECT` tunnel). Every request sends `User-Agent: flagme-host/<version>`.

7. **Database Migration**:
   On first launch, `flagme-host` automatically executes embedded migrations (`migrations/20261125000000_init.sql`).

8. **Running the Pipeline**:
   ```bash
   flagme-host process /path/to/photo.jpg --config config.yaml
   ```

9. **Importing and Watching Directories (`flagme-host watch`)**:
   - **Daemon:** `flagme-host watch <DIR> --target-dir <LIBRARY> --config config.yaml --workers <N>` processes the existing files, prints one summary line `[watcher] Initial scan of "<DIR>": <n> files: <p> processed, <d> already ingested (skipped), <i> ignored (hidden/unsupported), <f> failed; watching for new files (Ctrl+C to stop)` and then waits for new files. Run it under a service manager (systemd, launchd) that restarts it.
   - **Batch import:** add `--once` for cron jobs or one-off imports. It processes the existing files, prints the summary ending in `done` and exits. **Exit code** `0` means no file failed, `1` means at least one failed; each failure has a `[watcher] Failed '<name>': …` line.
   - **Output:** per-file lines and the summary go to stdout, logs to stderr. Redirect them separately, e.g. `>> watch.log 2>> watch.err`.
   - **Duplicates:** files whose SHA-256 is already in `media.db` are reported as `already ingested as <id>` and **stay in the source directory** (they are not organized). Remove or archive them yourself.
   - **Settle time:** new files are processed only after they have been unchanged for `watch.settle_ms` (default **2000** ms, range 100–600000), so copies in progress are not read half-written. On slow or network disks raise it in the config (`config_2cores_4GB.yaml` uses 5000) or per run with `--settle-ms <MS>`; the command line wins over the config. An invalid value in the config is logged as a warning and the default applies; an invalid `--settle-ms` stops with exit code 2.
   - **Ignored files** (hidden, `._*`, `*.redacted.jpg`, `*.working.jpg`, `cache/`, unsupported extensions) are counted in the summary; `RUST_LOG=info` lists them.
   - **Several workers:** documents are saved in one transaction each, and every database connection waits up to 10 s for a lock. A save that fails anyway gives a `[watcher] Failed` line (with `--once`: exit code 1) and stores nothing. Libraries imported with several workers before the fix for #91 may contain lost or incomplete documents. Find incomplete ones with the optional `sqlite3` tool: `sqlite3 media.db "SELECT photo_id FROM documents_store WHERE photo_id NOT IN (SELECT id FROM photos); SELECT id FROM photos WHERE id NOT IN (SELECT photo_id FROM documents_store);"` and repair them with `flagme-host reprocess --all` (step 10); run `watch --once` over the library directory (without `--target-dir`) to import photos that are missing completely.

10. **Applying Changed Settings to the Library (`flagme-host reprocess`)**:
   - After changing plugin settings (redaction style, `gps_decimal_places`, thumbnail `variants`, models), run `flagme-host reprocess --all --config config.yaml --workers <N>` instead of deleting `media.db`. `--id <ID>` (repeatable) limits it to single photos; `--dry-run` lists them and changes nothing ([ADR 0014](adr/0014-reprocess-full-pipeline.md)).
   - Every selected photo runs through the **whole pipeline** from its original at the stored path; plan for the time of a full import. The originals must still be there and unchanged (same SHA-256); otherwise the photo is skipped.
   - The stored document is replaced in one transaction; unreferenced thumbnails and redacted images are deleted. If a stage fails, `media.db` keeps the previous state and the photo is reported as `Failed`.
   - Exit code `0` without failures, `1` if a photo failed, `2` for invalid arguments (`--all` and `--id` together or neither, `--workers` outside 1–64).
   - Restart a running `serve` afterwards so that its in-memory cache shows the new metadata.
11. **Plugin Cache (`kv` capability)**:
   - The cache of `reversegeo`, `duplicate` and `weather-enrich` is the table `kv_store` in `media.db` ([ADR 0017](adr/0017-persistent-kv.md)); back it up and protect it with the library. It holds place names, weather data and file hashes, nothing that is not also in the documents.
   - Entries are separated per plugin and valid only for the current component version and plugin settings; at start the host deletes the entries of other versions or settings. Two processes with different settings on the same `media.db` delete each other's entries.
   - `flagme-host kv clear [--plugin <NAME>] --config config.yaml` empties it and prints the number of removed entries.

## Running the web dashboard (`serve`)

`flagme-host serve` starts the embedded HTTP dashboard (Axum server with a Leaflet world map, gallery view, full-text search and REST/GeoJSON API; see README §7). It has **no authentication, no TLS and no access control**: anyone who can reach the port can read all photo metadata (including exact GPS in `raw_tags`) and thumbnails.

- **Default bind address:** without `--bind` the server listens on `0.0.0.0` (the default), i.e. on all network interfaces, at port `8080` (also the default); the default address is therefore `0.0.0.0:8080`.
- **Recommendation:** start it with `--bind 127.0.0.1` to restrict access to the local machine.
- **Remote access:** do not open the port to the network; use an SSH tunnel instead: `ssh -L 8080:127.0.0.1:8080 <host>`, then open `http://localhost:8080` on your machine.
- Further known limitations and recommendations: [security notes](security_de.md).

## Database Schema Overview

![SQLite media.db Core Database Schema](architecture/09-database-schema.svg)

*Core persistence subsystem of `media.db` (all 18 tables defined in `crates/host/migrations/20261125000000_init.sql` and `20261130000000_kv_store.sql`; the 1:1 and 1:n child tables per photo are grouped, `photos_fts` is the FTS5 virtual table). All per-photo tables reference `photos(id)` with `ON DELETE CASCADE`; at runtime `PRAGMA foreign_keys` stays `OFF` ([ADR 0016](adr/0016-storage-rusqlite.md)) and `Storage::replace_document` deletes and re-inserts all child rows explicitly within a single `BEGIN IMMEDIATE` transaction. `kv_store` ([ADR 0017](adr/0017-persistent-kv.md)) is intentionally decoupled from `photos` and keys cached plugin entries by `(plugin, key)` with automatic invalidation on `generation` changes.*
