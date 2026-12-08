//! `Storage` uses SQLite in the host process through `rusqlite` (`storage-rusqlite`, issue #98, ADR 0016).

mod common;

use flagme_host::Storage;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use wasm_geo_models::{
    AiInfo, AiTag, BoundingBox, DetectedFace, FacesInfo, FileInfo, OcrInfo, TextRegion,
    UnifiedDocument,
};

/// Text that must survive storage unchanged (quotes, separators, whitespace, SQL fragments).
const NASTY: &str = "  it's \"quoted\"; a\ttab\nnew line '); DROP TABLE photos; --  ";

fn fixture_dir() -> PathBuf {
    common::repo_root().join("crates/host/tests/fixtures/storage-0.8.0")
}

/// Copy of the v0.8.0 fixture database in a fresh test directory.
fn fixture_copy(tag: &str) -> (PathBuf, PathBuf) {
    let dir = common::temp_dir(tag);
    let db = dir.join("media.db");
    std::fs::copy(fixture_dir().join("media.db"), &db).unwrap();
    (dir, db)
}

fn expected() -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture_dir().join("expected.json")).unwrap())
        .unwrap()
}

fn new_storage(dir: &Path) -> (Storage, PathBuf) {
    let db = dir.join("media.db");
    let storage = Storage::new(db.to_string_lossy().to_string());
    storage.init_schema().unwrap();
    (storage, db)
}

fn file(id: &str, filename: &str) -> FileInfo {
    FileInfo {
        path: format!("/photos/{}", filename),
        filename: filename.to_string(),
        size_bytes: 42,
        mime_type: "image/jpeg".into(),
        sha256: Some(format!("sha-{}", id)),
    }
}

fn face(id: &str) -> DetectedFace {
    DetectedFace {
        id: id.into(),
        bbox: BoundingBox {
            x: 0.1,
            y: 0.1,
            width: 0.2,
            height: 0.2,
        },
        confidence: 0.9,
        landmarks: None,
        embedding: None,
        person_id: None,
    }
}

fn ocr(text: &str) -> OcrInfo {
    OcrInfo {
        combined_text: text.into(),
        regions: vec![TextRegion {
            text: text.into(),
            confidence: 0.9,
            bbox: BoundingBox {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 0.1,
            },
        }],
        primary_language: None,
    }
}

/// Names of all tables in `db`, sorted.
fn tables(db: &Path) -> String {
    common::sql(
        db,
        "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name;",
    )
}

/// Runs the host binary in `dir`; `path` replaces `PATH`.
fn host(dir: &Path, args: &[&str], path: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        .env_remove("RUST_LOG")
        .output()
        .expect("flagme-host runs")
}

fn write_config(dir: &Path, db: &Path) -> PathBuf {
    let config = dir.join("config.yaml");
    std::fs::write(
        &config,
        format!(
            "database_path: \"{}\"\nplugin_dir: \"{}\"\ncomponent_cache: false\npipeline:\n  - metadata\n  - timeline\n",
            db.display(),
            common::components_dir().display()
        ),
    )
    .unwrap();
    config
}

fn assert_ok(out: &Output, what: &str) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "{} failed: {}\n{}",
        what,
        stdout,
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

/// `.rs` files directly in `dir` and, with `recursive`, below it.
fn rust_files(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        if p.is_dir() && recursive {
            files.extend(rust_files(&p, true));
        } else if p.extension().is_some_and(|e| e == "rs") {
            files.push(p);
        }
    }
    files
}

/// The CLI call this feature removes, built at run time so this file does not contain it.
fn cli_call() -> String {
    format!("Command::new(\"{}\")", ["sql", "ite3"].concat())
}

// storage-rusqlite AC-1: the host source no longer starts the sqlite3 command-line tool
#[test]
fn test_ac1_no_sqlite3_in_host_source() {
    let needle = cli_call();
    for f in rust_files(&common::repo_root().join("crates/host/src"), true) {
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains(&needle), "{} starts sqlite3", f.display());
    }
}

// storage-rusqlite AC-1: process, watch --once, reprocess --all, search and similar succeed with an empty PATH, against a new and an existing media.db
#[test]
fn test_ac1_commands_with_empty_path() {
    // New database: process, watch --once, reprocess --all, search.
    let dir = common::temp_dir("rusqlite_ac1_new");
    let db = dir.join("media.db");
    let config = write_config(&dir, &db);
    let cfg = config.to_str().unwrap();
    let photo = common::write_file(
        &dir,
        "single.jpg",
        &common::jpeg_with_exif("Canon", "R5", None),
    );
    assert_ok(
        &host(&dir, &["process", &photo, "--config", cfg], ""),
        "process",
    );
    let inbox = dir.join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    std::fs::write(inbox.join("a.jpg"), common::plain_jpeg(20, 16)).unwrap();
    let watch = assert_ok(
        &host(
            &dir,
            &["watch", inbox.to_str().unwrap(), "--config", cfg, "--once"],
            "",
        ),
        "watch",
    );
    assert!(watch.contains("1 files: 1 processed"), "{}", watch);
    assert_eq!(common::sql(&db, "SELECT count(*) FROM photos;"), "2");
    let reprocess = assert_ok(
        &host(&dir, &["reprocess", "--all", "--config", cfg], ""),
        "reprocess",
    );
    assert!(reprocess.contains("2"), "{}", reprocess);
    let search = assert_ok(
        &host(&dir, &["search", "single", "--config", cfg], ""),
        "search",
    );
    assert!(search.contains("single.jpg"), "{}", search);
    let _ = std::fs::remove_dir_all(&dir);

    // Existing database of v0.8.0: search and similar.
    let (dir, db) = fixture_copy("rusqlite_ac1_old");
    let config = write_config(&dir, &db);
    let cfg = config.to_str().unwrap();
    let search = assert_ok(
        &host(&dir, &["search", "Schloss*", "--config", cfg], ""),
        "search",
    );
    assert!(
        search.contains("doc_fixture02") && search.contains("doc_fixture04"),
        "{}",
        search
    );
    let similar = assert_ok(
        &host(&dir, &["similar", "doc_fixture01", "--config", cfg], ""),
        "similar",
    );
    assert!(similar.contains("doc_fixture04"), "{}", similar);
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-2: a media.db written by v0.8.0 is read without migration: same documents, search and similarity results
#[test]
fn test_ac2_reads_v080_database() {
    let (dir, db) = fixture_copy("rusqlite_ac2");
    let exp = expected();
    let storage = Storage::new(db.to_string_lossy().to_string());

    let ids = storage.document_ids();
    assert_eq!(serde_json::to_value(&ids).unwrap(), exp["document_ids"]);
    // Compared as typed documents: f32 values parsed from JSON may differ in the last f64 digit.
    for id in &ids {
        let want: UnifiedDocument = serde_json::from_value(exp["documents"][id].clone()).unwrap();
        assert_eq!(storage.get_document(id).unwrap(), want, "document {}", id);
    }

    for (query, want) in exp["search"].as_object().unwrap() {
        let got = storage.search(query).unwrap();
        let want = want.as_array().unwrap();
        assert_eq!(got.len(), want.len(), "search {}", query);
        // Same ranks in the same order; ids compared per group of equal rank.
        let mut got_pairs: Vec<(f64, String)> =
            got.iter().map(|r| (r.rank, r.photo_id.clone())).collect();
        let mut want_pairs: Vec<(f64, String)> = want
            .iter()
            .map(|r| {
                (
                    r["rank"].as_f64().unwrap(),
                    r["photo_id"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        for (g, w) in got_pairs.iter().zip(&want_pairs) {
            assert!(
                (g.0 - w.0).abs() < 1e-9,
                "search {}: rank {} vs {}",
                query,
                g.0,
                w.0
            );
        }
        let key = |a: &(f64, String), b: &(f64, String)| {
            a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1))
        };
        got_pairs.sort_by(key);
        want_pairs.sort_by(key);
        let ids = |v: &[(f64, String)]| v.iter().map(|p| p.1.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&got_pairs), ids(&want_pairs), "search {}", query);
    }

    for (id, want) in exp["similar"].as_object().unwrap() {
        let got: Vec<(String, f32)> = storage
            .find_similar(id, 10)
            .unwrap()
            .into_iter()
            .map(|r| (r.photo_id, r.score))
            .collect();
        let want: Vec<(String, f32)> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["photo_id"].as_str().unwrap().to_string(),
                    r["score"].as_f64().unwrap() as f32,
                )
            })
            .collect();
        assert_eq!(got, want, "similar {}", id);
    }

    for (sha, want) in exp["sha256_lookup"].as_object().unwrap() {
        assert_eq!(
            serde_json::to_value(storage.document_id_for_sha256(sha)).unwrap(),
            *want
        );
    }
    let emb = storage.get_embedding("doc_fixture01").unwrap();
    let want: Vec<f32> = serde_json::from_value(exp["embedding_doc_fixture01"].clone()).unwrap();
    assert_eq!(emb, want);
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-3: file name, OCR text and tags with quotes, separators, whitespace and SQL fragments are stored and read back unchanged; all tables remain
#[test]
fn test_ac3_special_values_round_trip() {
    let dir = common::temp_dir("rusqlite_ac3");
    let (storage, db) = new_storage(&dir);
    let before = tables(&db);

    let mut doc = UnifiedDocument::new("doc_nasty", file("doc_nasty", NASTY));
    doc.ocr = Some(ocr(NASTY));
    doc.ai = Some(AiInfo {
        tags: vec![AiTag {
            label: NASTY.into(),
            confidence: 0.5,
            model: "m'odel".into(),
        }],
        description: String::new(),
        embedding: None,
    });
    storage.save_document(&doc).unwrap();
    assert_eq!(tables(&db), before, "a table was dropped or added");

    let fresh = Storage::new(db.to_string_lossy().to_string());
    let back = fresh.get_document("doc_nasty").unwrap();
    assert_eq!(back.file, doc.file);
    assert_eq!(back.ocr, doc.ocr);
    assert_eq!(back.ai, doc.ai);
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM photos WHERE filename = (SELECT filename FROM photos LIMIT 1);"
        ),
        "1"
    );

    // Without the JSON copy the relational row is read: unchanged too (no trim, no split at tabs).
    common::sql_exec(
        &db,
        "DELETE FROM documents_store WHERE photo_id = 'doc_nasty';",
    );
    let relational = Storage::new(db.to_string_lossy().to_string())
        .get_document("doc_nasty")
        .unwrap();
    assert_eq!(relational.file, doc.file);
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-3: a search term with a quote or an SQL fragment gives an error or a result, never a changed database
#[test]
fn test_ac3_search_quote_is_error_or_result() {
    let dir = common::temp_dir("rusqlite_ac3_search");
    let (storage, db) = new_storage(&dir);
    storage
        .save_document(&UnifiedDocument::new("doc_a", file("doc_a", "a.jpg")))
        .unwrap();
    let before = (tables(&db), common::sql(&db, "SELECT id FROM photos;"));
    for q in ["it's", "'); DROP TABLE photos; --", "\" OR 1=1 --", "a.jpg"] {
        let _ = storage.search(q);
    }
    assert_eq!(
        (tables(&db), common::sql(&db, "SELECT id FROM photos;")),
        before
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-4: a save waits while another connection holds the write lock for less than 10 s, then succeeds
#[test]
fn test_ac4_write_waits_for_lock() {
    let dir = common::temp_dir("rusqlite_ac4_lock");
    let (storage, db) = new_storage(&dir);
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let locker_db = db.clone();
    let locker = std::thread::spawn(move || {
        let conn = rusqlite::Connection::open(&locker_db).unwrap();
        conn.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        conn.execute_batch("COMMIT;").unwrap();
    });
    locked_rx.recv().unwrap();
    let start = Instant::now();
    storage
        .save_document(&UnifiedDocument::new("doc_wait", file("doc_wait", "w.jpg")))
        .unwrap();
    let waited = start.elapsed();
    locker.join().unwrap();
    assert!(
        waited >= Duration::from_millis(1000),
        "save did not wait for the lock: {:?}",
        waited
    );
    assert_eq!(common::sql(&db, "SELECT id FROM photos;"), "doc_wait");
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-4: a failing statement stores nothing of the document and save_document returns Err with the message of SQLite
#[test]
fn test_ac4_trigger_failure_returns_sqlite_message() {
    let dir = common::temp_dir("rusqlite_ac4_fail");
    let (storage, db) = new_storage(&dir);
    common::sql_exec(&db, "CREATE TRIGGER fail_ocr BEFORE INSERT ON ocr_regions BEGIN SELECT RAISE(ABORT, 'forced by test'); END;");
    let mut doc = UnifiedDocument::new("doc_fail", file("doc_fail", "f.jpg"));
    doc.ocr = Some(ocr("text"));
    let err = storage.save_document(&doc).unwrap_err().to_string();
    assert!(
        err.contains("database update failed") && err.contains("forced by test"),
        "{}",
        err
    );
    for (table, column) in [
        ("photos", "id"),
        ("documents_store", "photo_id"),
        ("ocr_texts", "photo_id"),
        ("photos_fts", "photo_id"),
    ] {
        assert_eq!(
            common::sql(
                &db,
                &format!(
                    "SELECT count(*) FROM {} WHERE {} = 'doc_fail';",
                    table, column
                )
            ),
            "0",
            "{}",
            table
        );
    }
    assert!(storage.get_document("doc_fail").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-5: foreign keys stay off: saving again without faces and ocr keeps their rows, replace_document removes them
#[test]
fn test_ac5_save_keeps_rows_without_cascade() {
    let dir = common::temp_dir("rusqlite_ac5");
    let (storage, db) = new_storage(&dir);
    let mut doc = UnifiedDocument::new("doc_fk", file("doc_fk", "fk.jpg"));
    doc.faces = Some(FacesInfo {
        faces: vec![face("face_0")],
        detection_model: "test".into(),
    });
    doc.ocr = Some(ocr("ABC 123"));
    storage.save_document(&doc).unwrap();

    let mut again = doc.clone();
    again.faces = None;
    again.ocr = None;
    storage.save_document(&again).unwrap();
    assert_eq!(
        common::sql(&db, "SELECT count(*) FROM faces WHERE photo_id = 'doc_fk';"),
        "1"
    );
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM ocr_regions WHERE photo_id = 'doc_fk';"
        ),
        "1"
    );
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM ocr_texts WHERE photo_id = 'doc_fk';"
        ),
        "1"
    );

    storage.replace_document(&again).unwrap();
    assert_eq!(
        common::sql(&db, "SELECT count(*) FROM faces WHERE photo_id = 'doc_fk';"),
        "0"
    );
    assert_eq!(
        common::sql(
            &db,
            "SELECT count(*) FROM ocr_regions WHERE photo_id = 'doc_fk';"
        ),
        "0"
    );
    assert_eq!(
        common::sql(&db, "SELECT count(*) FROM photos WHERE id = 'doc_fk';"),
        "1"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-6: init_schema returns Err for a path that cannot be opened, and flagme-host exits with an error message
#[test]
fn test_ac6_init_schema_error() {
    let dir = common::temp_dir("rusqlite_ac6_init");
    let blocker = dir.join("not_a_dir");
    std::fs::write(&blocker, b"x").unwrap();
    let bad = blocker.join("media.db");
    let storage = Storage::new(bad.to_string_lossy().to_string());
    let err = storage.init_schema().unwrap_err().to_string();
    assert!(err.contains("media.db"), "{}", err);

    let config = write_config(&dir, &bad);
    let out = host(
        &dir,
        &["search", "x", "--config", config.to_str().unwrap()],
        "",
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("media.db"), "{}", stderr);
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-6: a read on a database that does not exist creates no file
#[test]
fn test_ac6_read_does_not_create_file() {
    let dir = common::temp_dir("rusqlite_ac6_read");
    let db = dir.join("missing.db");
    let storage = Storage::new(db.to_string_lossy().to_string());
    assert!(storage.document_id_for_sha256("abc").is_none());
    assert!(storage.get_embedding("x").is_none());
    let _ = storage.search("x");
    let _ = storage.find_similar("x", 3);
    assert!(storage.get_document("x").is_none());
    assert!(storage.document_ids().is_empty());
    assert!(!db.exists(), "a read created {}", db.display());
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-7: embeddings are stored as a BLOB of 4 × dimension bytes and read back bit-exact
#[test]
fn test_ac7_embedding_bit_exact() {
    let dir = common::temp_dir("rusqlite_ac7");
    let (storage, db) = new_storage(&dir);
    let mut emb: Vec<f32> = vec![
        -0.0,
        0.0,
        f32::MIN_POSITIVE,
        f32::MAX,
        f32::MIN,
        1e-45,
        -1e-45,
        f32::EPSILON,
    ];
    emb.extend((0..504).map(|i| ((i as f32) * 0.731).sin() / 3.0));
    let mut doc = UnifiedDocument::new("doc_emb", file("doc_emb", "e.jpg"));
    doc.ai = Some(AiInfo {
        tags: vec![AiTag {
            label: "x".into(),
            confidence: 0.5,
            model: "clip".into(),
        }],
        description: String::new(),
        embedding: Some(emb.clone()),
    });
    storage.save_document(&doc).unwrap();
    assert_eq!(
        common::sql(
            &db,
            "SELECT typeof(embedding), length(embedding) FROM photo_embeddings;"
        ),
        "blob|2048"
    );
    let back = Storage::new(db.to_string_lossy().to_string())
        .get_embedding("doc_emb")
        .unwrap();
    let bits = |v: &[f32]| v.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&back), bits(&emb));
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-rusqlite AC-8: the tests under crates/host/tests no longer start sqlite3
#[test]
fn test_ac8_tests_do_not_start_sqlite3() {
    let needle = cli_call();
    let tests = common::repo_root().join("crates/host/tests");
    for f in rust_files(&tests, false)
        .into_iter()
        .chain(rust_files(&tests.join("common"), false))
    {
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains(&needle), "{} starts sqlite3", f.display());
        assert!(
            !text.contains("which\").arg(\"sqlite3"),
            "{} looks up sqlite3",
            f.display()
        );
    }
}

// storage-rusqlite AC-9: README, deployment guide, build instructions, arc42 and CHANGELOG no longer name sqlite3 as a runtime requirement
#[test]
fn test_ac9_documentation() {
    let root = common::repo_root();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();

    let readme = read("README.md");
    for line in readme
        .lines()
        .filter(|l| l.contains("apt install") || l.contains("brew install"))
    {
        assert!(
            !line.contains("sqlite3"),
            "README installs sqlite3: {}",
            line
        );
    }
    let guide = read("docs/deployment-guide.md");
    let requirements = guide
        .lines()
        .find(|l| l.starts_with("Runtime requirements"))
        .unwrap();
    assert!(
        !requirements.contains("`sqlite3` command-line tool (storage)"),
        "{}",
        requirements
    );
    assert!(
        requirements.contains("ADR 0016") || requirements.contains("0016-storage-rusqlite"),
        "{}",
        requirements
    );

    let build = read("docs/build-instructions.md");
    assert!(
        build.contains("rusqlite") && build.contains("C compiler"),
        "build instructions lack the bundled SQLite note"
    );

    let arc42 = read("docs/arc42.md");
    assert!(
        !arc42.contains("`sqlite3`-CLI über stdin"),
        "arc42 technical context still names the sqlite3 CLI"
    );
    assert!(
        !arc42.contains("Der Speicher hängt vom Kommandozeilenprogramm `sqlite3` ab"),
        "arc42 risk 2 unchanged"
    );
    assert!(
        arc42.contains("ADR 0016") || arc42.contains("0016-storage-rusqlite"),
        "arc42 lacks ADR 0016"
    );

    let changelog = read("CHANGELOG.md");
    let unreleased = &changelog
        [changelog.find("## [Unreleased]").unwrap()..changelog.find("## [0.8.0]").unwrap()];
    assert!(
        unreleased.contains("#98") && unreleased.contains("ADR 0016"),
        "{}",
        unreleased
    );
}
