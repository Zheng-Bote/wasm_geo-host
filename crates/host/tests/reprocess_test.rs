//! Reprocess already ingested photos after a settings change (`reprocess`, ADR 0014, issue #89).

mod common;

use axum::http::{header, Request, StatusCode};
use flagme_host::{build_router, ServerState, Storage};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use tower::ServiceExt;
use wasm_geo_models::{FileInfo, ThumbnailEntry, UnifiedDocument};

/// 4 MiB: enough to load the `thumbnail` component (about 1.5 MB), too little to decode the
/// 1600 × 1257 test photo (about 6 MB as RGB), so the stage always fails on that photo.
const TOO_LITTLE_MEMORY: u64 = 4 << 20;

/// Settings that the tests change between import and reprocess.
struct Cfg<'a> {
    style: &'a str,
    decimals: u32,
    variants: &'a str,
    /// `max_memory_bytes` of `thumbnail`; [`TOO_LITTLE_MEMORY`] makes the stage fail.
    thumbnail_max_memory: u64,
}

impl Default for Cfg<'_> {
    fn default() -> Self {
        Cfg {
            style: "blackout",
            decimals: 2,
            variants: "64,128",
            thumbnail_max_memory: 1 << 30,
        }
    }
}

/// Writes `config.yaml` into `dir`: metadata → image-convert → face-detection → privacy-redact →
/// thumbnail (JPEG for speed), with all display files below `dir/cache` (absolute paths).
fn write_config(dir: &Path, c: &Cfg) {
    let yaml = format!(
        r#"database_path: "{db}"
plugin_dir: "{plugins}"
component_cache: false
pipeline:
  - metadata
  - image-convert
  - face-detection
  - privacy-redact
  - thumbnail
plugins:
  metadata:
    enabled: true
    capabilities: ['filesystem']
  image-convert:
    enabled: true
    capabilities: ['filesystem']
    settings:
      output_dir: '{cache}/working'
  face-detection:
    enabled: true
    capabilities: ['filesystem']
  privacy-redact:
    enabled: true
    capabilities: ['filesystem']
    settings:
      style: '{style}'
      # no ocr-text in this pipeline (ADR 0015)
      redact_plates: 'false'
      fuzz_gps: 'true'
      gps_decimal_places: '{decimals}'
      output_dir: '{cache}/thumbnails'
  thumbnail:
    enabled: true
    capabilities: ['filesystem']
    resource_limits:
      max_memory_bytes: {memory}
    settings:
      format: 'jpeg'
      variants: '{variants}'
      output_dir: '{cache}/thumbnails'
"#,
        db = dir.join("media.db").display(),
        cache = dir.join("cache").display(),
        plugins = common::components_dir().display(),
        style = c.style,
        decimals = c.decimals,
        variants = c.variants,
        memory = c.thumbnail_max_memory,
    );
    std::fs::write(dir.join("config.yaml"), yaml).unwrap();
}

fn host(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args(args)
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .output()
        .expect("flagme-host runs")
}

fn lines(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

/// A test directory with `photos/` holding the given files, imported with `watch --once`.
/// Returns the directory and the ids of the imported photos (by file name).
fn import(tag: &str, files: &[(&str, Vec<u8>)], c: &Cfg) -> (PathBuf, Vec<(String, String)>) {
    let dir = common::temp_dir(tag);
    let photos = dir.join("photos");
    std::fs::create_dir_all(&photos).unwrap();
    for (name, bytes) in files {
        std::fs::write(photos.join(name), bytes).unwrap();
    }
    write_config(&dir, c);
    let out = host(
        &dir,
        &[
            "watch",
            photos.to_str().unwrap(),
            "--config",
            "config.yaml",
            "--once",
        ],
    );
    assert!(
        out.status.success(),
        "import failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let ids = sql(&dir, "SELECT filename, id FROM photos ORDER BY filename;")
        .lines()
        .map(|l| {
            let (f, i) = l.split_once('|').unwrap();
            (f.to_string(), i.to_string())
        })
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), files.len());
    (dir, ids)
}

fn reprocess(dir: &Path, args: &[&str]) -> Output {
    let mut all = vec!["reprocess", "--config", "config.yaml"];
    all.extend_from_slice(args);
    host(dir, &all)
}

fn sql(dir: &Path, query: &str) -> String {
    common::sql(&dir.join("media.db"), query)
}

/// Everything stored for one photo, for "unchanged" comparisons.
fn snapshot(dir: &Path, id: &str) -> String {
    [
        format!("SELECT * FROM photos WHERE id = '{}';", id),
        format!(
            "SELECT doc_json FROM documents_store WHERE photo_id = '{}';",
            id
        ),
        format!("SELECT * FROM locations WHERE photo_id = '{}';", id),
        format!(
            "SELECT * FROM thumbnails WHERE photo_id = '{}' ORDER BY size_label;",
            id
        ),
        format!(
            "SELECT * FROM privacy_redactions WHERE photo_id = '{}';",
            id
        ),
        format!(
            "SELECT id, photo_id, bbox_x FROM faces WHERE photo_id = '{}' ORDER BY id;",
            id
        ),
    ]
    .iter()
    .map(|q| sql(dir, q))
    .collect::<Vec<_>>()
    .join("\n")
}

fn thumbnail_files(dir: &Path, id: &str) -> Vec<String> {
    sql(
        dir,
        &format!(
            "SELECT file_path FROM thumbnails WHERE photo_id = '{}' ORDER BY width;",
            id
        ),
    )
    .lines()
    .map(str::to_string)
    .collect()
}

/// Absolute path of a stored (relative) display file.
fn abs(dir: &Path, p: &str) -> PathBuf {
    dir.join(p)
}

fn faces_photo() -> Vec<u8> {
    std::fs::read(common::repo_root().join("crates/host/tests/fixtures/faces/apollo11.jpg"))
        .unwrap()
}

fn gps_photo() -> Vec<u8> {
    common::jpeg_with_exif("TestMake", "TestModel", Some((48.472594, 11.932914)))
}

// reprocess AC-1: after a change of privacy-redact.style, reprocess --id replaces applied_rules with the new style and rewrites the thumbnails; their bytes change
#[test]
fn test_ac1_style_change_rewrites_redaction_and_thumbnails() {
    let (dir, ids) = import(
        "rp_ac1",
        &[("apollo11.jpg", faces_photo())],
        &Cfg::default(),
    );
    let id = &ids[0].1;
    let rules = |d: &Path| {
        sql(
            d,
            &format!(
                "SELECT applied_rules FROM privacy_redactions WHERE photo_id = '{}';",
                id
            ),
        )
    };
    assert!(rules(&dir).contains("via_blackout"), "{}", rules(&dir));
    let before: Vec<Vec<u8>> = thumbnail_files(&dir, id)
        .iter()
        .map(|p| std::fs::read(abs(&dir, p)).unwrap())
        .collect();

    write_config(
        &dir,
        &Cfg {
            style: "blur",
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--id", id]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        lines(&out).contains(&format!("[reprocess] Processed 'apollo11.jpg' ({})", id)),
        "{:?}",
        lines(&out)
    );

    let after_rules = rules(&dir);
    assert!(
        after_rules.contains("via_blur") && !after_rules.contains("via_blackout"),
        "{}",
        after_rules
    );
    let after: Vec<Vec<u8>> = thumbnail_files(&dir, id)
        .iter()
        .map(|p| std::fs::read(abs(&dir, p)).unwrap())
        .collect();
    assert_eq!(before.len(), after.len());
    for (b, a) in before.iter().zip(&after) {
        assert_ne!(b, a, "thumbnail bytes unchanged");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-2: after gps_decimal_places changes from 2 to 4, locations holds coordinates with the new precision, computed from the original, not from the stored values
#[test]
fn test_ac2_gps_precision_from_original() {
    let (dir, ids) = import("rp_ac2", &[("gps.jpg", gps_photo())], &Cfg::default());
    let id = &ids[0].1;
    let coords = |d: &Path| {
        sql(
            d,
            &format!(
                "SELECT latitude, longitude FROM locations WHERE photo_id = '{}';",
                id
            ),
        )
    };
    assert_eq!(coords(&dir), "48.47|11.93");

    write_config(
        &dir,
        &Cfg {
            decimals: 4,
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--id", id]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(coords(&dir), "48.4726|11.9329");
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-3: with fewer thumbnails after reprocessing, media.db, Storage::get_document and the thumbnail endpoint no longer give the old ones; unreferenced thumbnail files are deleted, referenced ones stay
#[test]
fn test_ac3_dropped_thumbnails_are_gone() {
    let (dir, ids) = import("rp_ac3", &[("gps.jpg", gps_photo())], &Cfg::default());
    let id = &ids[0].1;
    let files = thumbnail_files(&dir, id);
    assert_eq!(files.len(), 2, "{:?}", files);
    let (small, large) = (abs(&dir, &files[0]), abs(&dir, &files[1]));

    write_config(
        &dir,
        &Cfg {
            variants: "64",
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--id", id]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    assert_eq!(thumbnail_files(&dir, id), vec![files[0].clone()]);
    assert!(small.exists(), "still referenced thumbnail was deleted");
    assert!(!large.exists(), "unreferenced thumbnail file was kept");

    let storage = Arc::new(Storage::new(
        dir.join("media.db").to_string_lossy().to_string(),
    ));
    let doc = storage.get_document(id).unwrap();
    assert_eq!(doc.thumbnails.len(), 1);
    let small_bytes = std::fs::read(&small).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let app = build_router(ServerState { storage });
            for label in ["small", "large"] {
                let req = Request::builder()
                    .uri(format!("/api/photos/{}/thumbnail/{}", id, label))
                    .body(axum::body::Body::empty())
                    .unwrap();
                let res = app.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status(), StatusCode::OK, "{}", label);
                assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
                let body = axum::body::to_bytes(res.into_body(), usize::MAX)
                    .await
                    .unwrap();
                assert_eq!(
                    &body[..],
                    &small_bytes[..],
                    "{} served an old thumbnail",
                    label
                );
            }
        });
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-4: a photo whose original is missing or whose SHA-256 no longer matches stays unchanged in media.db and gets a Skipped line with the reason
#[test]
fn test_ac4_missing_or_changed_original_is_skipped() {
    let (dir, ids) = import(
        "rp_ac4",
        &[
            ("a.jpg", common::plain_jpeg(40, 30)),
            ("b.jpg", common::plain_jpeg(48, 36)),
        ],
        &Cfg::default(),
    );
    let (a, b) = (&ids[0].1, &ids[1].1);
    let before = (snapshot(&dir, a), snapshot(&dir, b));
    std::fs::remove_file(dir.join("photos/a.jpg")).unwrap();
    std::fs::write(dir.join("photos/b.jpg"), common::plain_jpeg(50, 50)).unwrap();

    let out = reprocess(&dir, &["--all"]);
    let l = lines(&out);
    assert!(out.status.success(), "{:?}", l);
    assert!(
        l.iter().any(|x| x.starts_with(&format!(
            "[reprocess] Skipped 'a.jpg' ({}): original not found",
            a
        ))),
        "{:?}",
        l
    );
    assert!(
        l.iter().any(|x| x
            .starts_with(&format!("[reprocess] Skipped 'b.jpg' ({}): original at", b))
            && x.contains("has changed")),
        "{:?}",
        l
    );
    assert_eq!((snapshot(&dir, a), snapshot(&dir, b)), before);
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-5: if a pipeline stage fails (thumbnail with too little memory for the photo), the stored document stays unchanged in the database and no display file is deleted; there is a Failed line and exit code 1
#[test]
fn test_ac5_failed_stage_keeps_previous_state() {
    let (dir, ids) = import(
        "rp_ac5",
        &[("apollo11.jpg", faces_photo())],
        &Cfg::default(),
    );
    let id = &ids[0].1;
    let before = snapshot(&dir, id);
    let mut files: Vec<PathBuf> = thumbnail_files(&dir, id)
        .iter()
        .map(|p| abs(&dir, p))
        .collect();
    files.push(abs(
        &dir,
        &sql(
            &dir,
            &format!(
                "SELECT redacted_image_path FROM privacy_redactions WHERE photo_id = '{}';",
                id
            ),
        ),
    ));

    write_config(
        &dir,
        &Cfg {
            style: "blur",
            thumbnail_max_memory: TOO_LITTLE_MEMORY,
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--id", id]);
    let l = lines(&out);
    assert_eq!(out.status.code(), Some(1), "{:?}", l);
    assert!(
        l.iter()
            .any(|x| x.starts_with(&format!("[reprocess] Failed 'apollo11.jpg' ({}): ", id))),
        "{:?}",
        l
    );
    assert_eq!(snapshot(&dir, id), before);
    for path in files {
        assert!(path.is_file(), "{:?} was deleted", path);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-6: --dry-run lists the selected photos with the state of their original and changes neither media.db nor files
#[test]
fn test_ac6_dry_run_changes_nothing() {
    let (dir, ids) = import(
        "rp_ac6",
        &[
            ("a.jpg", common::plain_jpeg(40, 30)),
            ("gps.jpg", gps_photo()),
        ],
        &Cfg::default(),
    );
    let (a, g) = (&ids[0].1, &ids[1].1);
    std::fs::remove_file(dir.join("photos/a.jpg")).unwrap();
    let before = (snapshot(&dir, a), snapshot(&dir, g));
    let files: Vec<(PathBuf, Vec<u8>)> = thumbnail_files(&dir, g)
        .iter()
        .map(|p| (abs(&dir, p), std::fs::read(abs(&dir, p)).unwrap()))
        .collect();

    write_config(
        &dir,
        &Cfg {
            decimals: 4,
            variants: "64",
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--all", "--dry-run"]);
    let l = lines(&out);
    assert!(out.status.success(), "{:?}", l);
    assert!(
        l.contains(&format!("[reprocess] Would process 'gps.jpg' ({})", g)),
        "{:?}",
        l
    );
    assert!(
        l.iter().any(|x| x.starts_with(&format!(
            "[reprocess] Would skip 'a.jpg' ({}): original not found",
            a
        ))),
        "{:?}",
        l
    );
    assert!(l.contains(&"[reprocess] 2 photos: 1 would be processed, 1 would be skipped (dry run, nothing changed)".to_string()), "{:?}", l);
    assert_eq!((snapshot(&dir, a), snapshot(&dir, g)), before);
    for (path, bytes) in files {
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-7: --all processes all photos, --id only the named ones; missing/both options or an invalid --workers exit with code 2 and a message; an unknown id gives a Skipped line
#[test]
fn test_ac7_selection_and_arguments() {
    let (dir, ids) = import(
        "rp_ac7",
        &[
            ("a.jpg", gps_photo()),
            ("b.jpg", common::plain_jpeg(48, 36)),
        ],
        &Cfg::default(),
    );
    let (a, b) = (&ids[0].1, &ids[1].1);
    let b_before = snapshot(&dir, b);

    write_config(
        &dir,
        &Cfg {
            decimals: 4,
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--id", a, "--id", "doc_unknown"]);
    let l = lines(&out);
    assert!(out.status.success(), "{:?}", l);
    assert!(
        l.contains(&format!("[reprocess] Processed 'a.jpg' ({})", a)),
        "{:?}",
        l
    );
    assert!(
        l.contains(&"[reprocess] Skipped '-' (doc_unknown): unknown id".to_string()),
        "{:?}",
        l
    );
    assert!(!l.iter().any(|x| x.contains(b.as_str())), "{:?}", l);
    assert_eq!(snapshot(&dir, b), b_before);

    let out = reprocess(&dir, &["--all", "--workers", "2"]);
    let l = lines(&out);
    assert!(out.status.success(), "{:?}", l);
    for (name, id) in &ids {
        assert!(
            l.contains(&format!("[reprocess] Processed '{}' ({})", name, id)),
            "{:?}",
            l
        );
    }

    for args in [
        vec![],
        vec!["--all", "--id", a.as_str()],
        vec!["--all", "--workers", "0"],
        vec!["--all", "--workers", "65"],
        vec!["--all", "--workers", "x"],
        vec!["--id"],
        vec!["--all", "--bogus"],
    ] {
        let out = reprocess(&dir, &args);
        assert_eq!(out.status.code(), Some(2), "{:?}", args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("reprocess: ") && err.contains("Usage: flagme-host reprocess"),
            "{:?}: {}",
            args,
            err
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-8: the summary names the processed, skipped and failed counts; exit code 0 without failures, otherwise 1
#[test]
fn test_ac8_summary_and_exit_code() {
    let (dir, ids) = import(
        "rp_ac8",
        &[
            ("a.jpg", common::plain_jpeg(40, 30)),
            ("b.jpg", faces_photo()),
        ],
        &Cfg::default(),
    );
    std::fs::remove_file(dir.join("photos/a.jpg")).unwrap();
    let out = reprocess(&dir, &["--all"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        lines(&out).last().unwrap(),
        "[reprocess] 2 photos: 1 processed, 1 skipped, 0 failed"
    );

    write_config(
        &dir,
        &Cfg {
            thumbnail_max_memory: TOO_LITTLE_MEMORY,
            ..Cfg::default()
        },
    );
    let out = reprocess(&dir, &["--id", &ids[1].1, "--id", &ids[0].1]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        lines(&out).last().unwrap(),
        "[reprocess] 2 photos: 0 processed, 1 skipped, 1 failed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-9: the replacing save runs in one transaction; if the SQL fails, the previous state in media.db stays complete
#[test]
fn test_ac9_replace_is_transactional() {
    let dir = common::temp_dir("rp_ac9");
    let db = dir.join("media.db").to_string_lossy().to_string();
    let storage = Storage::new(&db);
    storage.init_schema().unwrap();
    let entry = |label: &str| ThumbnailEntry {
        size_label: label.into(),
        width: 1,
        height: 1,
        path: format!("{}.jpg", label),
        cache_key: label.into(),
    };
    let mut doc = UnifiedDocument::new(
        "doc_tx",
        FileInfo {
            path: "/x/a.jpg".into(),
            filename: "a.jpg".into(),
            size_bytes: 1,
            mime_type: "image/jpeg".into(),
            sha256: Some("abc".into()),
        },
    );
    doc.thumbnails = vec![entry("small"), entry("large")];
    storage.save_document(&doc).unwrap();
    let before = snapshot(&dir, "doc_tx");
    assert!(before.contains("large.jpg"));

    // Make every insert into thumbnails fail: the deletes before it must be rolled back.
    sql(&dir, "CREATE TRIGGER fail_thumbs BEFORE INSERT ON thumbnails BEGIN SELECT RAISE(ABORT, 'forced'); END;");
    let mut replacement = doc.clone();
    replacement.thumbnails = vec![entry("small")];
    replacement.file.filename = "renamed.jpg".into();
    let err = storage
        .replace_document(&replacement)
        .unwrap_err()
        .to_string();
    assert!(err.contains("forced"), "{}", err);
    assert_eq!(snapshot(&dir, "doc_tx"), before);
    assert_eq!(
        storage.get_document("doc_tx").unwrap().file.filename,
        "a.jpg"
    );
    assert_eq!(storage.get_document("doc_tx").unwrap().thumbnails.len(), 2);

    // Without the trigger the replacement succeeds and leaves no old rows.
    sql(&dir, "DROP TRIGGER fail_thumbs;");
    storage.replace_document(&replacement).unwrap();
    assert_eq!(
        sql(
            &dir,
            "SELECT size_label FROM thumbnails WHERE photo_id = 'doc_tx';"
        ),
        "small"
    );
    assert_eq!(
        sql(&dir, "SELECT filename FROM photos WHERE id = 'doc_tx';"),
        "renamed.jpg"
    );
    assert_eq!(storage.get_document("doc_tx").unwrap().thumbnails.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

// reprocess AC-10: reprocess is in the usage line; README, deployment guide and CHANGELOG describe command, options and limits and link ADR 0014
#[test]
fn test_ac10_usage_and_docs() {
    let dir = common::temp_dir("rp_ac10");
    let out = host(&dir, &[]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(
            "reprocess (--all | --id <ID> ...) [--config <CONFIG>] [--workers <N>] [--dry-run]"
        ),
        "{}",
        err
    );

    let root = common::repo_root();
    for file in ["README.md", "docs/deployment-guide.md"] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        for needle in [
            "flagme-host reprocess",
            "--all",
            "--id",
            "--workers",
            "--dry-run",
            "0014-reprocess-full-pipeline.md",
        ] {
            assert!(text.contains(needle), "{} lacks {}", file, needle);
        }
    }
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    let unreleased = &changelog
        [changelog.find("## [Unreleased]").unwrap()..changelog.find("## [0.6.0]").unwrap()];
    assert!(
        unreleased.contains("reprocess")
            && unreleased.contains("#89")
            && unreleased.contains("0014"),
        "{}",
        unreleased
    );
    let _ = std::fs::remove_dir_all(&dir);
}
