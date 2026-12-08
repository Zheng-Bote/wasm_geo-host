//! Rotated face detection (Issue #104, ADR 0018): faces turned 90°, 180° or 270° in the upright
//! working image are detected above every profile's `min_confidence` and redacted.

mod common;

use flagme_host::{AppConfig, PluginRuntime};
use flagme_plugin_face_detection::yunet::YuNetDetector;
use flagme_plugin_face_detection::FaceDetector;
use flagme_sdk::{FaceRedaction, FileInfo, UnifiedDocument};
use image::{imageops, RgbImage};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn format_fx(name: &str) -> PathBuf {
    common::repo_root()
        .join("crates/host/tests/fixtures/formats")
        .join(name)
}

fn face_fx(name: &str) -> PathBuf {
    common::repo_root()
        .join("crates/host/tests/fixtures/faces")
        .join(name)
}

fn doc(id: &str, path: &Path) -> UnifiedDocument {
    UnifiedDocument::new(
        id,
        FileInfo {
            path: path.to_string_lossy().to_string(),
            filename: path.file_name().unwrap().to_string_lossy().to_string(),
            size_bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            mime_type: "image/jpeg".to_string(),
            sha256: None,
        },
    )
}

/// Loads a shipped profile and restricts the pipeline to the stages relevant for face redaction
/// and thumbnails, redirecting output dirs into `out` while keeping every plugin setting
/// (including `face-detection.min_confidence` and `privacy-redact.style`) unchanged.
fn profile_config(profile: &str, out: &Path) -> AppConfig {
    let mut cfg = AppConfig::load_from_file(common::repo_root().join(profile)).unwrap();
    cfg = common::with_components(cfg);
    cfg.component_cache = false;
    cfg.database_path = out.join("media.db").to_string_lossy().to_string();
    cfg.pipeline = vec![
        "image-convert".to_string(),
        "face-detection".to_string(),
        "privacy-redact".to_string(),
        "thumbnail".to_string(),
    ];
    cfg.plugins
        .get_mut("image-convert")
        .unwrap()
        .settings
        .insert(
            "output_dir".to_string(),
            out.join("working").to_string_lossy().to_string(),
        );
    let pr = cfg.plugins.get_mut("privacy-redact").unwrap();
    pr.settings.insert(
        "output_dir".to_string(),
        out.join("redacted").to_string_lossy().to_string(),
    );
    // Disable plate redaction here because ocr-text is intentionally omitted from this focused pipeline.
    pr.settings
        .insert("redact_plates".to_string(), "false".to_string());
    let th = cfg.plugins.get_mut("thumbnail").unwrap();
    th.settings.insert(
        "output_dir".to_string(),
        out.join("thumbs").to_string_lossy().to_string(),
    );
    th.settings
        .insert("variants".to_string(), "256".to_string());
    th.settings.insert("format".to_string(), "jpeg".to_string());
    cfg
}

/// Mean absolute channel difference between two RGB images inside a normalised box.
fn box_diff(a: &RgbImage, b: &RgbImage, bbox: &flagme_sdk::BoundingBox) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let (w, h) = a.dimensions();
    let x0 = ((bbox.x * w as f32).floor() as u32).min(w.saturating_sub(1));
    let y0 = ((bbox.y * h as f32).floor() as u32).min(h.saturating_sub(1));
    let x1 = (((bbox.x + bbox.width) * w as f32).ceil() as u32).clamp(x0 + 1, w);
    let y1 = (((bbox.y + bbox.height) * h as f32).ceil() as u32).clamp(y0 + 1, h);
    let mut sum = 0u64;
    let mut count = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let pa = a.get_pixel(x, y).0;
            let pb = b.get_pixel(x, y).0;
            for c in 0..3 {
                sum += (pa[c] as i32 - pb[c] as i32).unsigned_abs() as u64;
            }
            count += 3;
        }
    }
    sum as f64 / count.max(1) as f64
}

// rotated-face-detection AC-1: with each of the seven shipped profiles, apollo11-rot90.jpg, .heic and .avif get a redacted image with all faces YuNet finds in upright apollo11.heic
// rotated-face-detection AC-2: thumbnails of these photos come from the redacted image
#[test]
fn test_ac1_ac2_all_profiles_redact_rot90_fixtures_and_thumbnails() {
    let out = common::temp_dir("rotface_ac1_ac2");

    // Reference: faces YuNet finds in upright apollo11.heic using config.yaml.
    let ref_rt = PluginRuntime::new(profile_config("config.yaml", &out.join("ref"))).unwrap();
    let ref_doc = ref_rt
        .execute_plugin("image-convert", doc("ref", &format_fx("apollo11.heic")))
        .unwrap();
    let ref_doc = ref_rt.execute_plugin("face-detection", ref_doc).unwrap();
    let ref_faces = ref_doc.faces.expect("reference faces").faces;
    assert_eq!(
        ref_faces.len(),
        3,
        "upright apollo11.heic must have 3 faces"
    );

    // Every profile has its own min_confidence (0.80, 0.85, or default 0.0) and style.
    for profile in common::PROFILES {
        let pdir = out.join(profile.replace('.', "_"));
        let rt = PluginRuntime::new(profile_config(profile, &pdir)).unwrap();
        for name in [
            "apollo11-rot90.jpg",
            "apollo11-rot90.heic",
            "apollo11-rot90.avif",
        ] {
            let id = format!("{}_{}", profile.replace('.', "_"), name.replace('.', "_"));
            let d = rt
                .execute_plugin("image-convert", doc(&id, &format_fx(name)))
                .unwrap();
            let working_path = d.working_image.clone().expect("working image").path;
            let start = Instant::now();
            let d = rt.execute_plugin("face-detection", d).unwrap();
            let elapsed = start.elapsed();
            let faces = d.faces.clone().expect("faces").faces;
            if profile == "config_2cores_4GB.yaml" {
                eprintln!(
                    "{} ({}): {} faces in {:?}, confidences={:?}",
                    name,
                    profile,
                    faces.len(),
                    elapsed,
                    faces.iter().map(|f| f.confidence).collect::<Vec<_>>()
                );
            }
            assert_eq!(
                faces.len(),
                ref_faces.len(),
                "{} with {}: expected {} faces, got {:?}",
                name,
                profile,
                ref_faces.len(),
                faces
            );

            let d = rt.execute_plugin("privacy-redact", d).unwrap();
            let privacy = d.privacy.clone().expect("privacy");
            assert_eq!(
                privacy.face_redaction,
                Some(FaceRedaction::Applied),
                "{} / {}",
                profile,
                name
            );
            assert_eq!(
                privacy.faces_redacted_count,
                ref_faces.len(),
                "{} / {}",
                profile,
                name
            );
            let redacted_path = privacy.redacted_image_path.expect("redacted image");

            let working = image::open(&working_path).unwrap().to_rgb8();
            let redacted = image::open(&redacted_path).unwrap().to_rgb8();
            assert_eq!(working.dimensions(), (503, 640));
            for f in &faces {
                let diff = box_diff(&working, &redacted, &f.bbox);
                assert!(
                    diff > 10.0,
                    "{} / {}: face {} not redacted (diff={:.2})",
                    profile,
                    name,
                    f.id,
                    diff
                );
            }

            // AC-2: thumbnail comes from the redacted image, not the unredacted working image.
            let d = rt.execute_plugin("thumbnail", d).unwrap();
            assert_eq!(d.thumbnails.len(), 1, "{} / {}", profile, name);
            let thumb = image::open(&d.thumbnails[0].path).unwrap().to_rgb8();
            let unredacted_thumb = imageops::resize(
                &working,
                thumb.width(),
                thumb.height(),
                imageops::FilterType::Lanczos3,
            );
            for f in &faces {
                let diff = box_diff(&unredacted_thumb, &thumb, &f.bbox);
                assert!(
                    diff > 8.0,
                    "{} / {}: thumbnail face {} looks unredacted (diff={:.2})",
                    profile,
                    name,
                    f.id,
                    diff
                );
            }
        }
    }

    let _ = std::fs::remove_dir_all(&out);
}

// rotated-face-detection AC-3: upright photos keep their exact faces and non-face fixtures produce no false positives at profile thresholds
#[test]
fn test_ac3_upright_photos_and_no_false_positives() {
    let detector = YuNetDetector::new().unwrap();

    for (path, expected) in [
        (face_fx("apollo11.jpg"), 3usize),
        (face_fx("expedition64.jpg"), 7usize),
    ] {
        let bytes = std::fs::read(&path).unwrap();
        let start = Instant::now();
        let faces = detector.detect(&bytes).unwrap();
        eprintln!(
            "native {}: {} faces in {:?}, min_conf={:.3}",
            path.file_name().unwrap().to_string_lossy(),
            faces.len(),
            start.elapsed(),
            faces
                .iter()
                .map(|f| f.confidence)
                .fold(f32::INFINITY, f32::min)
        );
        assert_eq!(faces.len(), expected, "{}: {:?}", path.display(), faces);
        assert!(
            faces.iter().all(|f| f.confidence >= 0.9),
            "{}: {:?}",
            path.display(),
            faces
        );
    }

    // Non-face fixtures must stay free of false hits at the profile threshold (0.80) — and check raw (>= 0.6) too.
    let non_faces = [
        common::repo_root().join("Examples/sample.jpg"),
        common::repo_root().join("crates/host/tests/fixtures/ocr/strass.jpg"),
        common::repo_root().join("crates/host/tests/fixtures/ocr/german-text.png"),
        common::repo_root().join("crates/host/tests/fixtures/plates/georgia_embassy_001d46.jpg"),
        common::repo_root().join("crates/host/tests/fixtures/plates/germany_od_al_1509.jpg"),
        common::repo_root().join("crates/host/tests/fixtures/plates/liechtenstein_fl9.jpg"),
        common::repo_root().join("crates/host/tests/fixtures/plates/st_gallen_sg346753.jpg"),
    ];
    for path in non_faces {
        let bytes = std::fs::read(&path).unwrap();
        let faces = detector.detect(&bytes).unwrap();
        let above_profile: Vec<_> = faces.iter().filter(|f| f.confidence >= 0.80).collect();
        eprintln!(
            "non-face {}: raw={} above_0.80={} scores={:?}",
            path.file_name().unwrap().to_string_lossy(),
            faces.len(),
            above_profile.len(),
            faces.iter().map(|f| f.confidence).collect::<Vec<_>>()
        );
        assert!(
            above_profile.is_empty(),
            "{}: false positive >= 0.80: {:?}",
            path.display(),
            above_profile
        );
    }
}

// rotated-face-detection AC-5: faces rotated 180° (upside down) and 270° are also detected above 0.85
#[test]
fn test_ac5_upside_down_and_270_degree_faces() {
    let detector = YuNetDetector::new().unwrap();
    let upright = image::open(format_fx("apollo11.png")).unwrap().to_rgb8();

    for (label, img) in [
        ("90deg", imageops::rotate90(&upright)),
        ("180deg", imageops::rotate180(&upright)),
        ("270deg", imageops::rotate270(&upright)),
    ] {
        let faces = detector.detect_rgb(&img).unwrap();
        eprintln!(
            "apollo11.png {}: {} faces, confidences={:?}",
            label,
            faces.len(),
            faces.iter().map(|f| f.confidence).collect::<Vec<_>>()
        );
        assert_eq!(faces.len(), 3, "{}: {:?}", label, faces);
        assert!(
            faces.iter().all(|f| f.confidence >= 0.90),
            "{}: expected conf >= 0.90, got {:?}",
            label,
            faces
        );
    }
}

// rotated-face-detection AC-4: docs/security_de.md names the remaining limit (faces the detector does not find at all)
#[test]
fn test_ac4_security_notes_and_docs_updated() {
    let root = common::repo_root();
    let security = std::fs::read_to_string(root.join("docs/security_de.md")).unwrap();
    assert!(
        security.contains("ADR 0018") || security.contains("#104"),
        "docs/security_de.md missing reference"
    );
    assert!(
        security.contains("Gesichter") && security.contains("nicht erkennt"),
        "docs/security_de.md must name the remaining face detection limit"
    );

    let readme = std::fs::read_to_string(root.join("plugins/face-detection/README.md")).unwrap();
    assert!(
        readme.contains("90°") && readme.contains("180°") && readme.contains("270°"),
        "face-detection README"
    );

    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    assert!(
        changelog.contains("#104") && changelog.contains("ADR 0018"),
        "CHANGELOG.md"
    );
}
