//! Thumbnails: content ETag and revalidation instead of max-age (`thumbnail-cache-revalidation`, ADR 0013).

mod common;

use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use flagme_host::{build_router, ServerState, Storage};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;
use wasm_geo_models::{FileInfo, ThumbnailEntry, UnifiedDocument};

/// A server with one document `photo` whose `medium` thumbnail is the file returned.
fn setup(tag: &str, bytes: &[u8]) -> (axum::Router, PathBuf, PathBuf) {
    let dir = common::temp_dir(tag);
    let storage = Arc::new(Storage::new(
        dir.join("media.db").to_string_lossy().to_string(),
    ));
    storage.init_schema().unwrap();
    let thumb = common::write_file(&dir, "fixed_512.avif", bytes);
    let mut doc = UnifiedDocument::new(
        "photo",
        FileInfo {
            path: "/media/photo.jpg".into(),
            filename: "photo.jpg".into(),
            size_bytes: 0,
            mime_type: "image/jpeg".into(),
            sha256: None,
        },
    );
    // cache_key and path stay fixed across reprocessing, as in the thumbnail plugin.
    doc.thumbnails.push(ThumbnailEntry {
        size_label: "medium".into(),
        width: 512,
        height: 384,
        path: thumb.clone(),
        cache_key: "path-based-key".into(),
    });
    storage.save_document(&doc).unwrap();
    (
        build_router(ServerState { storage }),
        dir,
        PathBuf::from(thumb),
    )
}

async fn get(app: &axum::Router, if_none_match: Option<&str>) -> Response {
    let mut req = Request::builder().uri("/api/photos/photo/thumbnail/medium");
    if let Some(v) = if_none_match {
        req = req.header(header::IF_NONE_MATCH, v);
    }
    app.clone()
        .oneshot(req.body(axum::body::Body::empty()).unwrap())
        .await
        .unwrap()
}

fn etag(res: &Response) -> String {
    res.headers()[header::ETAG].to_str().unwrap().to_string()
}

async fn body(res: Response) -> Vec<u8> {
    axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

fn expected_etag(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    format!("\"{}\"", &hex[..32])
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

// thumbnail-cache-revalidation AC-1: when the bytes of a thumbnail file change (same document, size and path), the ETag changes
#[test]
fn test_ac1_etag_changes_with_content() {
    block_on(async {
        let (app, dir, thumb) = setup("tcr_ac1", b"blackout-thumbnail");
        let before = etag(&get(&app, None).await);
        std::fs::write(&thumb, b"blurred-thumbnail").unwrap();
        let res = get(&app, None).await;
        let after = etag(&res);
        assert_ne!(before, after);
        assert_eq!(body(res).await, b"blurred-thumbnail");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

// thumbnail-cache-revalidation AC-2: with unchanged bytes the ETag stays the same; it is "<32 hex digits>", the start of the SHA-256 of the served bytes
#[test]
fn test_ac2_etag_stable_and_from_sha256() {
    block_on(async {
        let bytes = b"stable-thumbnail-bytes";
        let (app, dir, _) = setup("tcr_ac2", bytes);
        let first = etag(&get(&app, None).await);
        let second = etag(&get(&app, None).await);
        assert_eq!(first, second);
        assert_eq!(first, expected_etag(bytes));
        assert_eq!(first.len(), 34);
        assert!(first[1..33]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(first, "\"path-based-key\"");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

// thumbnail-cache-revalidation AC-3: If-None-Match with the current ETag (alone, in a list, as W/ or *) gives 304 without body, with ETag and Cache-Control
#[test]
fn test_ac3_not_modified_on_matching_if_none_match() {
    block_on(async {
        let (app, dir, _) = setup("tcr_ac3", b"thumbnail");
        let current = etag(&get(&app, None).await);
        for value in [
            current.clone(),
            format!("\"other\", {}", current),
            format!("W/{}", current),
            "*".to_string(),
        ] {
            let res = get(&app, Some(&value)).await;
            assert_eq!(res.status(), StatusCode::NOT_MODIFIED, "{}", value);
            assert_eq!(res.headers()[header::ETAG], current.as_str(), "{}", value);
            assert_eq!(
                res.headers()[header::CACHE_CONTROL],
                "private, no-cache",
                "{}",
                value
            );
            assert!(body(res).await.is_empty(), "{}", value);
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
}

// thumbnail-cache-revalidation AC-4: a different If-None-Match (e.g. the ETag before a change) or none gives 200 with the current bytes
#[test]
fn test_ac4_ok_on_other_or_missing_if_none_match() {
    block_on(async {
        let (app, dir, thumb) = setup("tcr_ac4", b"old-thumbnail");
        let old = etag(&get(&app, None).await);
        std::fs::write(&thumb, b"new-thumbnail").unwrap();
        for value in [Some(old.as_str()), Some("\"unrelated\""), None] {
            let res = get(&app, value).await;
            assert_eq!(res.status(), StatusCode::OK, "{:?}", value);
            assert_eq!(res.headers()[header::CONTENT_TYPE], "image/avif");
            assert_eq!(body(res).await, b"new-thumbnail", "{:?}", value);
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
}

// thumbnail-cache-revalidation AC-5: every 200 and 304 answer carries Cache-Control private, no-cache; max-age no longer appears
#[test]
fn test_ac5_cache_control_no_cache() {
    block_on(async {
        let (app, dir, _) = setup("tcr_ac5", b"thumbnail");
        let ok = get(&app, None).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let current = etag(&ok);
        let not_modified = get(&app, Some(&current)).await;
        assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
        for res in [&ok, &not_modified] {
            let cc = res.headers()[header::CACHE_CONTROL].to_str().unwrap();
            assert_eq!(cc, "private, no-cache");
            assert!(!cc.contains("max-age"));
        }
        let src =
            std::fs::read_to_string(common::repo_root().join("crates/host/src/server.rs")).unwrap();
        assert!(!src.contains("max-age"));
        let _ = std::fs::remove_dir_all(&dir);
    });
}

// thumbnail-cache-revalidation AC-6: 404 without thumbnail file and Content-Type by file stay as in redacted-avif-thumbnails AC-5
#[test]
fn test_ac6_404_and_content_type_unchanged() {
    block_on(async {
        let (app, dir, thumb) = setup("tcr_ac6", b"thumbnail");
        let res = get(&app, None).await;
        assert_eq!(res.headers()[header::CONTENT_TYPE], "image/avif");
        std::fs::remove_file(&thumb).unwrap();
        for value in [None, Some("*")] {
            let res = get(&app, value).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{:?}", value);
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
}

// thumbnail-cache-revalidation AC-7: README section 7, CHANGELOG and docs/security_de.md describe the new behaviour and link ADR 0013
#[test]
fn test_ac7_documentation() {
    let root = common::repo_root();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let readme = read("README.md");
    let section = &readme[readme.find("### 7. Embedded Web Dashboard").unwrap()..];
    let endpoint = section
        .lines()
        .find(|l| l.contains("/api/photos/:id/thumbnail/:size"))
        .unwrap();
    for needle in [
        "private, no-cache",
        "304",
        "SHA-256",
        "0013-thumbnail-cache-revalidation.md",
    ] {
        assert!(
            endpoint.contains(needle),
            "README endpoint line lacks {}",
            needle
        );
    }
    assert!(!endpoint.contains("max-age"));
    let changelog = read("CHANGELOG.md");
    let unreleased = &changelog
        [changelog.find("## [Unreleased]").unwrap()..changelog.find("## [0.6.0]").unwrap()];
    assert!(
        unreleased.contains("#87") && unreleased.contains("no-cache") && unreleased.contains("304")
    );
    let security = read("docs/security_de.md");
    let row = security
        .lines()
        .find(|l| l.starts_with("| Browser-Cache"))
        .unwrap();
    assert!(row.contains("adr/0013-thumbnail-cache-revalidation.md") && row.contains("no-cache"));
    assert!(!security.contains("24 h gecacht"));
}
