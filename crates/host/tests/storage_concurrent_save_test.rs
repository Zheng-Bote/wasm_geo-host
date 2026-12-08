//! Concurrent saves lose no documents (`storage-concurrent-save`, issue #91).

mod common;

use flagme_host::Storage;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use wasm_geo_models::{FileInfo, ThumbnailEntry, UnifiedDocument};

/// Test directory with `photos/` and a config (`metadata`, `timeline`) whose database lives outside it.
fn setup(tag: &str) -> (PathBuf, PathBuf) {
    let dir = common::temp_dir(tag);
    let photos = dir.join("photos");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::write(
        dir.join("config.yaml"),
        format!(
            "database_path: \"{}\"\nplugin_dir: \"{}\"\ncomponent_cache: false\npipeline:\n  - metadata\n  - timeline\n",
            dir.join("media.db").display(),
            common::components_dir().display()
        ),
    )
    .unwrap();
    (dir, photos)
}

fn watch_once(dir: &Path, photos: &Path, workers: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args([
            "watch",
            photos.to_str().unwrap(),
            "--config",
            "config.yaml",
            "--once",
            "--workers",
            workers,
        ])
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .output()
        .expect("flagme-host runs")
}

fn sql(dir: &Path, query: &str) -> String {
    common::sql(&dir.join("media.db"), query)
}

fn doc(id: &str) -> UnifiedDocument {
    let mut d = UnifiedDocument::new(
        id,
        FileInfo {
            path: format!("/x/{}.jpg", id),
            filename: format!("{}.jpg", id),
            size_bytes: 1,
            mime_type: "image/jpeg".into(),
            sha256: Some(format!("sha-{}", id)),
        },
    );
    d.thumbnails = vec![ThumbnailEntry {
        size_label: "small".into(),
        width: 1,
        height: 1,
        path: "t.jpg".into(),
        cache_key: "k".into(),
    }];
    d
}

// storage-concurrent-save AC-1: watch --once with 4 workers over 20 distinct files stores exactly 20 documents in photos and documents_store; five repetitions without a loss
#[test]
fn test_ac1_no_documents_lost_with_four_workers() {
    for round in 0..5 {
        let (dir, photos) = setup(&format!("csave_ac1_{}", round));
        for i in 0..20u32 {
            std::fs::write(
                photos.join(format!("p{:02}.jpg", i)),
                common::plain_jpeg(16 + i, 12 + i),
            )
            .unwrap();
        }
        let out = watch_once(&dir, &photos, "4");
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
        assert_eq!(
            sql(&dir, "SELECT count(*) FROM photos;"),
            "20",
            "round {}",
            round
        );
        assert_eq!(
            sql(&dir, "SELECT count(*) FROM documents_store;"),
            "20",
            "round {}",
            round
        );
        assert_eq!(
            sql(&dir, "SELECT count(*) FROM timelines;"),
            "20",
            "round {}",
            round
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// storage-concurrent-save AC-2: if the SQL of a save fails, nothing of the document is stored, neither in media.db nor in the in-memory cache, and save_document returns Err with the message
#[test]
fn test_ac2_failed_save_stores_nothing() {
    let dir = common::temp_dir("csave_ac2");
    let storage = Storage::new(dir.join("media.db").to_string_lossy().to_string());
    storage.init_schema().unwrap();
    // thumbnails are written after photos and documents_store: those rows must be rolled back.
    common::sql_exec(&dir.join("media.db"), "CREATE TRIGGER fail_thumbs BEFORE INSERT ON thumbnails BEGIN SELECT RAISE(ABORT, 'forced'); END;");

    let err = storage
        .save_document(&doc("doc_fail"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("forced"), "{}", err);
    for table in [
        "photos WHERE id",
        "documents_store WHERE photo_id",
        "photos_fts WHERE photo_id",
    ] {
        assert_eq!(
            sql(
                &dir,
                &format!("SELECT count(*) FROM {} = 'doc_fail';", table)
            ),
            "0",
            "{}",
            table
        );
    }
    assert!(storage.get_document("doc_fail").is_none());
    assert!(storage.document_ids().is_empty());

    common::sql_exec(&dir.join("media.db"), "DROP TRIGGER fail_thumbs;");
    storage.save_document(&doc("doc_ok")).unwrap();
    assert_eq!(
        sql(
            &dir,
            "SELECT count(*) FROM thumbnails WHERE photo_id = 'doc_ok';"
        ),
        "1"
    );
    assert!(storage.get_document("doc_ok").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-concurrent-save AC-3: watch reports a file whose save fails as Failed with the database error; the summary counts it as failed and --once exits with code 1
#[test]
fn test_ac3_watch_reports_failed_save() {
    let (dir, photos) = setup("csave_ac3");
    let storage = Storage::new(dir.join("media.db").to_string_lossy().to_string());
    storage.init_schema().unwrap();
    common::sql_exec(&dir.join("media.db"), "CREATE TRIGGER fail_photos BEFORE INSERT ON photos BEGIN SELECT RAISE(ABORT, 'forced by test'); END;");
    std::fs::write(photos.join("a.jpg"), common::plain_jpeg(20, 16)).unwrap();

    let out = watch_once(&dir, &photos, "2");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{}", stdout);
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("[watcher] Failed 'a.jpg': ") && l.contains("forced by test")),
        "{}",
        stdout
    );
    assert!(stdout.contains("1 files: 0 processed, 0 already ingested (skipped), 0 ignored (hidden/unsupported), 1 failed"), "{}", stdout);
    assert_eq!(sql(&dir, "SELECT count(*) FROM documents_store;"), "0");
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-concurrent-save AC-4: a read while another process locks the database waits and then returns the complete result
#[test]
fn test_ac4_reads_wait_for_lock() {
    let dir = common::temp_dir("csave_ac4");
    let db = dir.join("media.db").to_string_lossy().to_string();
    let storage = Storage::new(&db);
    storage.init_schema().unwrap();
    storage.save_document(&doc("doc_a")).unwrap();

    // Another connection takes an exclusive lock and holds it for 1.5 s.
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let locker_db = db.clone();
    let release = std::thread::spawn(move || {
        let conn = rusqlite::Connection::open(&locker_db).unwrap();
        conn.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        conn.execute_batch("COMMIT;").unwrap();
    });
    locked_rx.recv().unwrap();
    let start = Instant::now();
    let fresh = Storage::new(&db);
    let ids = fresh.document_ids();
    let waited = start.elapsed();
    release.join().unwrap();
    assert_eq!(ids, vec!["doc_a".to_string()]);
    assert!(fresh.get_document("doc_a").unwrap().thumbnails.len() == 1);
    assert!(
        waited >= Duration::from_millis(1000),
        "read did not wait for the lock: {:?}",
        waited
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// storage-concurrent-save AC-5: README section 6, deployment guide and CHANGELOG name the fix (#91), the query for incomplete documents and reprocess --all as repair
#[test]
fn test_ac5_documentation() {
    let root = common::repo_root();
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let section6 =
        &readme[readme.find("### 6. Directory Watcher").unwrap()..readme.find("### 6b.").unwrap()];
    let guide = std::fs::read_to_string(root.join("docs/deployment-guide.md")).unwrap();
    for (name, text) in [
        ("README section 6", section6),
        ("deployment guide", guide.as_str()),
    ] {
        for needle in ["#91", "NOT IN (SELECT id FROM photos)", "reprocess --all"] {
            assert!(text.contains(needle), "{} lacks {}", name, needle);
        }
    }
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    let unreleased = &changelog
        [changelog.find("## [Unreleased]").unwrap()..changelog.find("## [0.6.0]").unwrap()];
    assert!(
        unreleased.contains("#91") && unreleased.contains("reprocess --all"),
        "{}",
        unreleased
    );
}
