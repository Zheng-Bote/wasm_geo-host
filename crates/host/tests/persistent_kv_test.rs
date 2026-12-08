//! The `kv` capability stores its entries in `media.db`, per plugin and generation
//! (`persistent-kv`, issue #99, ADR 0017).

mod common;

use chrono::{TimeZone, Utc};
use flagme_host::kv::{generation, KV_MAX_KEY_BYTES, KV_MAX_VALUE_BYTES};
use flagme_host::{AppConfig, CapabilityManager, KvScope, KvStore, PluginRuntime, Storage};
use flagme_sdk::{HostCapabilities, PluginError};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use wasm_geo_models::{FileInfo, LocationInfo, TimelineInfo, UnifiedDocument};

/// Test directory with an initialised `media.db`.
fn init_db(tag: &str) -> (PathBuf, PathBuf) {
    let dir = common::temp_dir(tag);
    let db = dir.join("media.db");
    Storage::new(db.to_string_lossy().to_string())
        .init_schema()
        .unwrap();
    (dir, db)
}

fn db_str(db: &Path) -> String {
    db.to_string_lossy().to_string()
}

/// Runtime config with the built components, `db` and `pipeline`.
fn runtime_config(db: &Path, pipeline: &[&str]) -> AppConfig {
    let mut config = common::with_components(AppConfig::default());
    config.component_cache = false;
    config.database_path = db_str(db);
    config.pipeline = pipeline.iter().map(|s| s.to_string()).collect();
    config
}

/// Generation the runtime uses for `plugin` under `config`.
fn generation_of(rt: &PluginRuntime, config: &AppConfig, plugin: &str) -> String {
    generation(
        rt.plugin_version(plugin).unwrap(),
        &config.plugins[plugin].settings,
    )
}

/// Rows of `kv_store` as `plugin|key`, sorted.
fn kv_rows(db: &Path) -> String {
    common::sql(db, "SELECT plugin, key FROM kv_store ORDER BY plugin, key;")
}

/// Open-Meteo archive response for one day (24 hourly values; 12:00 = 18.5 °C, code 2).
fn open_meteo_body() -> String {
    let temps: Vec<&str> = (0..24)
        .map(|h| if h == 12 { "18.5" } else { "10.0" })
        .collect();
    let codes: Vec<&str> = (0..24).map(|h| if h == 12 { "2" } else { "0" }).collect();
    format!(
        r#"{{"hourly":{{"time":[],"temperature_2m":[{}],"weather_code":[{}],"relative_humidity_2m":[{}],"precipitation":[{}],"is_day":[{}]}}}}"#,
        temps.join(","),
        codes.join(","),
        vec!["60"; 24].join(","),
        vec!["0.0"; 24].join(","),
        vec!["1"; 24].join(",")
    )
}

/// Local HTTP server answering every request with `body`; returns its base URL and a request counter.
fn counting_server(body: String) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).map(|n| n > 2).unwrap_or(false) {
                line.clear();
            }
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    (base, count)
}

/// Document with a location and a capture time, ready for `weather-enrich`.
fn located_doc(id: &str) -> UnifiedDocument {
    let mut doc = UnifiedDocument::new(
        id,
        FileInfo {
            path: format!("/p/{}.jpg", id),
            filename: format!("{}.jpg", id),
            size_bytes: 1,
            mime_type: "image/jpeg".into(),
            sha256: None,
        },
    );
    doc.location = Some(LocationInfo {
        latitude: Some(48.137),
        longitude: Some(11.575),
        ..Default::default()
    });
    doc.timeline = Some(TimelineInfo {
        taken_at: Some(Utc.with_ymd_and_hms(2025, 6, 1, 12, 0, 0).unwrap()),
        imported_at: Utc::now(),
        modified_at: None,
        resolution_source: "exif_datetime_original".into(),
    });
    doc
}

/// Document of a real file for `duplicate`.
fn file_doc(id: &str, path: &str) -> UnifiedDocument {
    UnifiedDocument::new(
        id,
        FileInfo {
            path: path.into(),
            filename: "f.jpg".into(),
            size_bytes: 1,
            mime_type: "image/jpeg".into(),
            sha256: None,
        },
    )
}

fn host(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args(args)
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .output()
        .expect("flagme-host runs")
}

/// `config.yaml` with `database_path` in `dir` and the given pipeline.
fn write_config(dir: &Path, pipeline: &[&str]) -> PathBuf {
    let config = dir.join("config.yaml");
    let mut yaml = format!(
        "database_path: \"{}\"\nplugin_dir: \"{}\"\ncomponent_cache: false\npipeline:\n",
        dir.join("media.db").display(),
        common::components_dir().display()
    );
    for p in pipeline {
        yaml.push_str(&format!("  - {}\n", p));
    }
    std::fs::write(&config, yaml).unwrap();
    config
}

// persistent-kv AC-1: a value written with kv-set in one host runtime is returned by kv-get in a new runtime with the same configuration and database
#[test]
fn test_ac1_value_survives_new_runtime() {
    let (dir, db) = init_db("pkv_ac1");
    let photo = common::write_file(&dir, "a.jpg", &common::plain_jpeg(32, 24));
    let config = runtime_config(&db, &["duplicate"]);

    let first = PluginRuntime::new(config.clone()).unwrap();
    let doc = first
        .execute_plugin("duplicate", file_doc("doc_a", &photo))
        .unwrap();
    let sha = doc.duplicate.unwrap().sha256;
    let gen = generation_of(&first, &config, "duplicate");
    drop(first);

    let second = PluginRuntime::new(config.clone()).unwrap();
    assert_eq!(generation_of(&second, &config, "duplicate"), gen);
    let scope = KvScope::new(KvStore::new(db_str(&db)), "duplicate", gen);
    assert_eq!(
        scope.get(&format!("sha256:{}", sha)).unwrap().as_deref(),
        Some("doc_a")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-2: two plugins writing the same key each see only their own value; without the kv grant the capability is denied
#[test]
fn test_ac2_plugins_are_separated() {
    let (dir, db) = init_db("pkv_ac2");
    let store = KvStore::new(db_str(&db));
    let a = CapabilityManager::new(
        "plugin-a",
        vec!["kv".into()],
        Some(KvScope::new(store.clone(), "plugin-a", "g1")),
    );
    let b = CapabilityManager::new(
        "plugin-b",
        vec!["kv".into()],
        Some(KvScope::new(store.clone(), "plugin-b", "g1")),
    );
    a.kv_set("shared", "from a").unwrap();
    b.kv_set("shared", "from b").unwrap();
    assert_eq!(a.kv_get("shared").unwrap().as_deref(), Some("from a"));
    assert_eq!(b.kv_get("shared").unwrap().as_deref(), Some("from b"));
    assert_eq!(kv_rows(&db), "plugin-a|shared\nplugin-b|shared");

    let denied = CapabilityManager::new(
        "plugin-c",
        vec![],
        Some(KvScope::new(store, "plugin-c", "g1")),
    );
    assert!(matches!(
        denied.kv_get("shared"),
        Err(PluginError::CapabilityDenied(_))
    ));
    assert!(matches!(
        denied.kv_set("shared", "x"),
        Err(PluginError::CapabilityDenied(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-3: the generation depends on the component version and every setting, not on their order
#[test]
fn test_ac3_generation_depends_on_version_and_settings() {
    let s = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<HashMap<_, _>>()
    };
    let base = generation("0.8.0", &s(&[("a", "1"), ("b", "2")]));
    assert_eq!(base.len(), 16);
    assert_eq!(base, generation("0.8.0", &s(&[("b", "2"), ("a", "1")])));
    assert_ne!(base, generation("0.9.0", &s(&[("a", "1"), ("b", "2")])));
    assert_ne!(base, generation("0.8.0", &s(&[("a", "1"), ("b", "3")])));
    assert_ne!(base, generation("0.8.0", &s(&[("a", "1")])));
}

// persistent-kv AC-3: after a setting changes, kv-get returns None for the old keys; the next start deletes the plugin's old entries and keeps those of other plugins
#[test]
fn test_ac3_new_settings_hide_old_entries() {
    let (dir, db) = init_db("pkv_ac3");
    let photo = common::write_file(&dir, "a.jpg", &common::plain_jpeg(32, 24));
    let (base, _) = counting_server(open_meteo_body());
    let mut config = runtime_config(&db, &["duplicate", "weather-enrich"]);
    config
        .plugins
        .get_mut("weather-enrich")
        .unwrap()
        .settings
        .insert("endpoint".into(), format!("{}/archive", base));

    let rt = PluginRuntime::new(config.clone()).unwrap();
    rt.execute_plugin("duplicate", file_doc("doc_a", &photo))
        .unwrap();
    assert!(rt
        .execute_plugin("weather-enrich", located_doc("doc_w"))
        .unwrap()
        .weather
        .is_some());
    let old_gen = generation_of(&rt, &config, "weather-enrich");
    drop(rt);
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM kv_store WHERE plugin = 'weather-enrich';"
        ),
        "1"
    );
    let duplicate_rows = common::sql(
        &db,
        "SELECT key FROM kv_store WHERE plugin = 'duplicate' ORDER BY key;",
    );
    assert!(!duplicate_rows.is_empty());

    config
        .plugins
        .get_mut("weather-enrich")
        .unwrap()
        .settings
        .insert("coordinate_precision".into(), "3".into());
    let rt = PluginRuntime::new(config.clone()).unwrap();
    let new_gen = generation_of(&rt, &config, "weather-enrich");
    assert_ne!(old_gen, new_gen);
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM kv_store WHERE plugin = 'weather-enrich';"
        ),
        "0",
        "old entries are pruned at start"
    );
    assert_eq!(
        common::sql(
            &db,
            "SELECT key FROM kv_store WHERE plugin = 'duplicate' ORDER BY key;"
        ),
        duplicate_rows,
        "other plugins keep theirs"
    );

    // Without pruning, an entry of the old generation is invisible as well.
    let store = KvStore::new(db_str(&db));
    store
        .set("weather-enrich", &old_gen, "weather:old", "{}")
        .unwrap();
    assert_eq!(
        KvScope::new(store, "weather-enrich", new_gen)
            .get("weather:old")
            .unwrap(),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-4: weather-enrich does not query the same place and hour again in a second runtime: one request for two runs
#[test]
fn test_ac4_weather_queried_once() {
    let (dir, db) = init_db("pkv_ac4");
    let (base, count) = counting_server(open_meteo_body());
    let mut config = runtime_config(&db, &["weather-enrich"]);
    config
        .plugins
        .get_mut("weather-enrich")
        .unwrap()
        .settings
        .insert("endpoint".into(), format!("{}/archive", base));

    let first = PluginRuntime::new(config.clone())
        .unwrap()
        .execute_plugin("weather-enrich", located_doc("doc_1"))
        .unwrap();
    let second = PluginRuntime::new(config)
        .unwrap()
        .execute_plugin("weather-enrich", located_doc("doc_1"))
        .unwrap();
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "the second runtime asked the weather service again"
    );
    assert_eq!(first.weather, second.weather);
    assert_eq!(second.weather.unwrap().temperature, Some(18.5));
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-5: duplicate reports a photo of an earlier host process as duplicate; after deleting media.db it no longer reports that id
#[test]
fn test_ac5_duplicate_across_runs() {
    let dir = common::temp_dir("pkv_ac5");
    let config = write_config(&dir, &["metadata", "duplicate"]);
    let cfg = config.to_str().unwrap();
    let bytes = common::plain_jpeg(40, 30);
    let a = common::write_file(&dir, "a.jpg", &bytes);
    let b = common::write_file(&dir, "b.jpg", &bytes);
    let run = |path: &str| -> Value {
        let out = host(&dir, &["process", path, "--config", cfg]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };

    let first = run(&a);
    let id_a = first["id"].as_str().unwrap().to_string();
    let second = run(&b);
    let dups: Vec<String> =
        serde_json::from_value(second["duplicate"]["duplicates"].clone()).unwrap_or_default();
    assert!(dups.contains(&id_a), "{:?} lacks {}", dups, id_a);

    std::fs::remove_file(dir.join("media.db")).unwrap();
    let third = run(&b);
    let dups: Vec<String> =
        serde_json::from_value(third["duplicate"]["duplicates"].clone()).unwrap_or_default();
    assert!(!dups.contains(&id_a), "{:?} still names {}", dups, id_a);
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-6: watch --once with 4 workers over 20 files leaves the sha256 entry of duplicate for every file; five rounds without a loss
#[test]
fn test_ac6_watch_workers_keep_every_entry() {
    for round in 0..5 {
        let dir = common::temp_dir(&format!("pkv_ac6_{}", round));
        let config = write_config(&dir, &["metadata", "duplicate"]);
        let photos = dir.join("photos");
        std::fs::create_dir_all(&photos).unwrap();
        for i in 0..20u32 {
            std::fs::write(
                photos.join(format!("p{:02}.jpg", i)),
                common::plain_jpeg(16 + i, 12 + i),
            )
            .unwrap();
        }
        let out = host(
            &dir,
            &[
                "watch",
                photos.to_str().unwrap(),
                "--config",
                config.to_str().unwrap(),
                "--once",
                "--workers",
                "4",
            ],
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "round {}: {}\n{}",
            round,
            stdout,
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("20 files: 20 processed"),
            "round {}: {}",
            round,
            stdout
        );
        let db = dir.join("media.db");
        assert_eq!(
            common::sql(
                &db,
                "SELECT count(*) FROM kv_store WHERE plugin = 'duplicate' AND key LIKE 'sha256:%';"
            ),
            "20",
            "round {}",
            round
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// persistent-kv AC-7: a key over 1 KiB and a value over 8 MiB are rejected with the limit, an existing value stays; a value of exactly 8 MiB is stored
#[test]
fn test_ac7_limits() {
    let (dir, db) = init_db("pkv_ac7");
    let caps = CapabilityManager::new(
        "p",
        vec!["kv".into()],
        Some(KvScope::new(KvStore::new(db_str(&db)), "p", "g")),
    );
    caps.kv_set("k", "old").unwrap();

    let long_key = "k".repeat(KV_MAX_KEY_BYTES + 1);
    let err = caps.kv_set(&long_key, "v").unwrap_err().to_string();
    assert!(err.contains("1024"), "{}", err);
    assert!(caps
        .kv_get(&long_key)
        .unwrap_err()
        .to_string()
        .contains("1024"));
    caps.kv_set(&"k".repeat(KV_MAX_KEY_BYTES), "v").unwrap();

    let too_big = "x".repeat(KV_MAX_VALUE_BYTES + 1);
    let err = caps.kv_set("k", &too_big).unwrap_err().to_string();
    assert!(err.contains("8388608"), "{}", err);
    assert_eq!(caps.kv_get("k").unwrap().as_deref(), Some("old"));

    let exact = "x".repeat(KV_MAX_VALUE_BYTES);
    caps.kv_set("k", &exact).unwrap();
    assert_eq!(
        caps.kv_get("k").unwrap().map(|v| v.len()),
        Some(KV_MAX_VALUE_BYTES)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-7: without an initialised database the store reports an error and creates no file
#[test]
fn test_ac7_uninitialised_store_is_an_error() {
    let dir = common::temp_dir("pkv_ac7_none");
    let db = dir.join("missing.db");
    let caps = CapabilityManager::new(
        "p",
        vec!["kv".into()],
        Some(KvScope::new(KvStore::new(db_str(&db)), "p", "g")),
    );
    assert!(caps
        .kv_set("k", "v")
        .unwrap_err()
        .to_string()
        .contains("not initialised"));
    assert!(caps.kv_get("k").is_err());
    assert!(!db.exists());
    let none = CapabilityManager::new("p", vec!["kv".into()], None);
    assert!(none
        .kv_get("k")
        .unwrap_err()
        .to_string()
        .contains("no store"));
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-8: kv clear removes all entries, --plugin only those of one plugin; both report the count and exit 0, an unknown argument exits 2
#[test]
fn test_ac8_kv_clear() {
    let (dir, db) = init_db("pkv_ac8");
    let config = write_config(&dir, &["metadata"]);
    let cfg = config.to_str().unwrap();
    let store = KvStore::new(db_str(&db));
    store.set("weather-enrich", "g", "a", "1").unwrap();
    store.set("duplicate", "g", "b", "2").unwrap();

    let out = host(
        &dir,
        &["kv", "clear", "--plugin", "weather-enrich", "--config", cfg],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "Removed 1 KV entries of plugin 'weather-enrich'"
    );
    assert_eq!(kv_rows(&db), "duplicate|b");

    let out = host(&dir, &["kv", "clear", "--config", cfg]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "Removed 1 KV entries"
    );
    assert_eq!(kv_rows(&db), "");

    for args in [
        vec!["kv", "clear", "--bogus"],
        vec!["kv", "list"],
        vec!["kv"],
    ] {
        let out = host(&dir, &args);
        assert_eq!(out.status.code(), Some(2), "{:?}", args);
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("kv clear [--plugin <NAME>]"),
            "{:?}",
            args
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-9: a media.db of v0.8.0 gets the kv_store table at start; its documents stay unchanged
#[test]
fn test_ac9_v080_database_gets_kv_table() {
    let dir = common::temp_dir("pkv_ac9");
    let db = dir.join("media.db");
    let fixture = common::repo_root().join("crates/host/tests/fixtures/storage-0.8.0");
    std::fs::copy(fixture.join("media.db"), &db).unwrap();
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture.join("expected.json")).unwrap())
            .unwrap();
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name = 'kv_store';"
        ),
        "0"
    );

    let storage = Storage::new(db_str(&db));
    storage.init_schema().unwrap();
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name = 'kv_store';"
        ),
        "1"
    );
    for id in storage.document_ids() {
        let want: UnifiedDocument =
            serde_json::from_value(expected["documents"][&id].clone()).unwrap();
        assert_eq!(storage.get_document(&id).unwrap(), want, "{}", id);
    }
    assert!(KvStore::new(db_str(&db)).is_available());
    let _ = std::fs::remove_dir_all(&dir);
}

// persistent-kv AC-10: README, deployment guide, plugin development guide, security notes, arc42 and CHANGELOG describe lifetime, separation, limits and kv clear
#[test]
fn test_ac10_documentation() {
    let root = common::repo_root();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    for (name, needles) in [
        ("README.md", vec!["kv clear", "ADR 0017"]),
        ("docs/deployment-guide.md", vec!["kv clear", "kv_store"]),
        (
            "docs/plugin-development-guide.md",
            vec!["kv_store", "1 KiB", "8 MiB", "generation"],
        ),
        ("docs/security_de.md", vec!["kv_store"]),
        ("docs/arc42.md", vec!["kv_store", "0017-persistent-kv"]),
    ] {
        let text = read(name);
        for needle in needles {
            assert!(text.contains(needle), "{} lacks '{}'", name, needle);
        }
    }
    let arc42 = read("docs/arc42.md");
    assert!(
        !arc42.contains("**KV-Speicher nur im Arbeitsspeicher:** Der Cache"),
        "arc42 risk 3 unchanged"
    );
    let changelog = read("CHANGELOG.md");
    let unreleased = &changelog
        [changelog.find("## [Unreleased]").unwrap()..changelog.find("## [0.8.0]").unwrap()];
    assert!(
        unreleased.contains("#99")
            && unreleased.contains("ADR 0017")
            && unreleased.contains("kv clear"),
        "{}",
        unreleased
    );
}
