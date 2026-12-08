# Plugin Development Guide — WASM Geo Host

## Runtime Execution & Capability Mediation

![Wasmtime Sandbox Execution and Capability Sequence](architecture/04-process-sequence.svg)

*Per-stage execution lifecycle ([ADR 0003](adr/0003-wasm-component-execution.md)): for every plugin stage, `PluginRuntime` creates a fresh Wasmtime `Store` enforcing the plugin's memory limit (`ResourceLimiter`) and execution timeout (epoch interruption). Inside the guest component, all I/O calls (`fs_read`, `fs_write`, `fs_modified`, `http_get`, `kv_get`, `kv_set`, `secret_get`) cross back into the host's `CapabilityManager`, which either executes the request or returns `Err(capability-denied)` (and rejects path traversal containing `..`). Once the stage returns an updated `UnifiedDocument`, the store is dropped and `Pipeline` commits the final document in a single SQLite transaction ([ADR 0016](adr/0016-storage-rusqlite.md)).*

## Creating a New Plugin

Every WASM Geo Host plugin is an isolated component depending exclusively on `flagme-sdk`.

### 1. Define Cargo.toml

```toml
[package]
name = "flagme-plugin-mycustom"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib", "rlib"]

[features]
# Export the `media-plugin` component (ADR 0003); build with `--lib --features component`.
component = []

[dependencies]
flagme-sdk = { path = "../../crates/sdk" }
```

### 2. Implement the Plugin Trait

```rust
use flagme_sdk::{Plugin, PluginContext, PluginResult, UnifiedDocument};

pub struct MyCustomPlugin;

impl Plugin for MyCustomPlugin {
    fn name(&self) -> &'static str {
        "mycustom"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn process(&self, mut doc: UnifiedDocument, ctx: &PluginContext) -> PluginResult<UnifiedDocument> {
        ctx.capabilities.log("info", "Processing in custom plugin");
        // Enrich document fields here...
        Ok(doc)
    }
}
```

Export it as a Wasm component at the end of `src/lib.rs`:

```rust
flagme_sdk::export_plugin!(MyCustomPlugin, || MyCustomPlugin);
```

The macro is active only on `wasm32` with the crate's `component` feature. It implements the `media-plugin` world of [`wit/media-plugin.wit`](../wit/media-plugin.wit): it converts the WIT `document` to `UnifiedDocument` and back, passes the `settings` from `config.yaml` as `ctx.settings` and routes `ctx.capabilities` to the host imports. Build and check:

```bash
cargo build --release --target wasm32-wasip2 --lib --features component -p flagme-plugin-mycustom
wasm-tools component wit target/wasm32-wasip2/release/flagme_plugin_mycustom.wasm
```

`name()` must return the plugin's key in `config.yaml`; the host rejects a component whose `name` differs. A new field in `UnifiedDocument` needs its counterpart in `wit/media-plugin.wit` and in both conversions (`crates/sdk/src/component.rs`, `crates/host/src/component.rs`); `crates/host/tests/component_runtime_test.rs` (AC-6) round-trips a fully populated document.

### 3. Request Host Capabilities in config.yaml

Register the plugin in `config.yaml`:

```yaml
plugins:
  mycustom:
    enabled: true
    capabilities:
      - filesystem
      - kv
```

Plugins access system resources **only** through `ctx.capabilities` (constitution *Security* 1–2): `fs_read`, `fs_write`, `fs_modified` (`filesystem`), `http_get` (`http`), `kv_get`/`kv_set` (`kv`), `secret_get`, `log`. Never use `std::fs`, `std::process` or external programs in a plugin; `crates/host/tests/capability_io_test.rs` checks this for every plugin under `plugins/*/src`. If a capability is denied, leave the affected field empty and log a warning ([ADR 0002](adr/0002-plugins-without-engine-no-output.md)).

![WASM Geo Host Plugin Capability Security Matrix](architecture/08-capability-matrix.svg)

*Default least-privilege capability grants in `config.yaml` across all 12 built-in plugins in pipeline order: only `reversegeo` and `weather-enrich` receive outbound `http`, only `reversegeo`, `duplicate`, and `weather-enrich` receive scoped persistent `kv` ([ADR 0017](adr/0017-persistent-kv.md)), `countryflag` runs with zero capabilities, no built-in plugin receives `secrets`, and `privacy-redact` serves as the fail-closed privacy gate before `thumbnail`.*

`kv_get`/`kv_set` use the table `kv_store` in `media.db` ([ADR 0017](adr/0017-persistent-kv.md)):

- Entries survive restarts. The host keeps them **per plugin** (you cannot read another plugin's keys) and per **generation**, a fingerprint of your component version and your settings in `config.yaml`. A new version or changed settings start with an empty store, so never cache results that a setting would change without also accepting that the cache is dropped with it.
- Keys are at most 1 KiB, values at most 8 MiB; larger ones give `Err(PluginError::Io)` and leave the old value.
- Treat every `kv` error like a cache miss: the store can be unavailable (e.g. a database without `init_schema`), and `kv_get` and `kv_set` are two separate calls, not one atomic update.

### 4. Read pixels from the working image

A plugin that processes pixels reads the **working image**, not `doc.file.path` ([ADR 0011](adr/0011-working-image-pure-rust-decoders.md)):

```rust
let source = flagme_sdk::pixel_source(&doc); // working_image.path if set, otherwise file.path
let bytes = ctx.capabilities.fs_read(source)?;
```

`image-convert` runs right after `metadata` and turns JPEG, PNG, TIFF, BMP, WebP, HEIC/HEIF and AVIF into an upright baseline JPEG (orientation applied, ICC profile kept, no EXIF or GPS). A pixel plugin therefore only needs to decode JPEG; boxes and coordinates it writes refer to the working image. Without a working image (plugin disabled or conversion failed) `pixel_source` returns the original file, and the plugin handles only the formats it decodes itself. File-related values stay with the original: `metadata` reads EXIF and `duplicate` hashes the file bytes from `doc.file.path`.

### 5. Images for display come from `display_source` (fail closed)

A plugin that writes images people will see (thumbnails, previews) must not use `pixel_source` directly, because the working image is **not redacted**. It uses `display_source` ([ADR 0012](adr/0012-redacted-avif-thumbnails.md)):

```rust
let Some(source) = flagme_sdk::display_source(&doc) else {
    // privacy.face_redaction == failed: write nothing, warn (fail closed)
    return Ok(doc);
};
```

`display_source` returns `None` when `doc.privacy.face_redaction` or `plate_redaction` is `failed`, the redacted image when either is `applied`, and the working image otherwise (`no_faces`/`no_plates`, `disabled`, no `privacy`; [ADR 0015](adr/0015-redact-plates-from-ocr.md)). Such a plugin runs after `privacy-redact`. The host rejects a pipeline that puts `thumbnail` before `privacy-redact` while `redact_faces` or `redact_plates` is on; a new display plugin must be added to that check (`AppConfig::validate_privacy_order`).
