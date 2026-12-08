//! Licence plates redacted from the OCR text regions (`redact-plates`, ADR 0015, issue #88).

mod common;

use flagme_host::{AppConfig, PluginRuntime};
use flagme_plugin_privacy_redact::{is_plate_text, PrivacyRedactPlugin, DEFAULT_PLATE_MARGIN};
use flagme_plugin_thumbnail::ThumbnailPlugin;
use flagme_sdk::{
    display_source, pixel_source, BoundingBox, DetectedFace, FaceRedaction, FacesInfo, FileInfo,
    OcrInfo, PlateRedaction, Plugin, PluginContext, PrivacyInfo, TextRegion, UnifiedDocument,
};
use image::{Rgb, RgbImage};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn plate_fx(name: &str) -> PathBuf {
    common::repo_root()
        .join("crates/host/tests/fixtures/plates")
        .join(name)
}

fn face_fx(name: &str) -> PathBuf {
    common::repo_root()
        .join("crates/host/tests/fixtures/faces")
        .join(name)
}

fn doc(path: &str) -> UnifiedDocument {
    UnifiedDocument::new(
        "doc-plates",
        FileInfo {
            path: path.to_string(),
            filename: Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            size_bytes: 0,
            mime_type: "image/jpeg".to_string(),
            sha256: None,
        },
    )
}

fn ocr(regions: &[(&str, BoundingBox)]) -> OcrInfo {
    OcrInfo {
        combined_text: regions
            .iter()
            .map(|(t, _)| *t)
            .collect::<Vec<_>>()
            .join(" "),
        regions: regions
            .iter()
            .map(|(t, b)| TextRegion {
                text: t.to_string(),
                confidence: 0.9,
                bbox: b.clone(),
            })
            .collect(),
        primary_language: None,
    }
}

fn bbox(x: f32, y: f32, w: f32, h: f32) -> BoundingBox {
    BoundingBox {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Runs a plugin natively; returns the document and the warnings.
fn run(
    plugin: &dyn Plugin,
    d: UnifiedDocument,
    settings: &[(&str, &str)],
) -> (UnifiedDocument, Vec<String>) {
    let caps = Arc::new(common::LogCaps::default());
    let map: HashMap<String, String> = settings
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let d = plugin
        .process(d, &PluginContext::with_settings(caps.clone(), map))
        .unwrap();
    (d, caps.warnings())
}

/// A 400 x 200 image with a fine pattern, so that every redaction style changes it.
fn pattern_jpeg(dir: &Path) -> String {
    let img = RgbImage::from_fn(400, 200, |x, y| {
        let v = if (x / 4 + y / 4) % 2 == 0 { 230 } else { 20 };
        Rgb([v, ((x * 3) % 256) as u8, ((y * 5) % 256) as u8])
    });
    let p = dir.join("pattern.jpg");
    img.save(&p).unwrap();
    p.to_string_lossy().to_string()
}

/// Mean absolute per-channel difference between `a` and `b` over the pixels selected by `select`.
fn mean_diff(a: &RgbImage, b: &RgbImage, select: impl Fn(u32, u32) -> bool) -> f64 {
    let (mut sum, mut n) = (0u64, 0u64);
    for (x, y, p) in a.enumerate_pixels() {
        if select(x, y) {
            let q = b.get_pixel(x, y);
            sum += (0..3)
                .map(|c| (p[c] as i32 - q[c] as i32).unsigned_abs() as u64)
                .sum::<u64>();
            n += 3;
        }
    }
    sum as f64 / n.max(1) as f64
}

// redact-plates AC-1: the rule finds FL89, SG-3467530, 001D 46, MSWL545, OD AL 1509 and LER 00 39E, but not COOPER, LUCKY NUMBER, GE, 64, +K, NASAARMSTRONG, A1 (too short) and ABCDEF123456 (too long)
#[test]
fn test_ac1_plate_rule() {
    for text in [
        "FL89",
        "SG-3467530",
        "001D 46",
        "MSWL545",
        "OD AL 1509",
        "LER 00 39E",
        "ODAL 1509",
        "M-ÜB 12",
    ] {
        assert!(is_plate_text(text), "{} should be a plate", text);
    }
    for text in [
        "COOPER",
        "LUCKY NUMBER",
        "GE",
        "64",
        "+K",
        "NASAARMSTRONG",
        "A1",
        "ABCDEF123456",
        "",
        "12345",
        "WESTOLOTTO",
    ] {
        assert!(!is_plate_text(text), "{} should not be a plate", text);
    }
}

// redact-plates AC-2: a plate region is redacted with plate_margin (pixels inside change, outside not); plate_redaction applied, count and applied_rules match; faces and plates end up in one redacted image
#[test]
fn test_ac2_plate_region_redacted_with_margin() {
    let dir = common::temp_dir("rp2_ac2");
    let src = pattern_jpeg(&dir);
    let out = dir.join("out").to_string_lossy().to_string();
    // Plate box: x 100..200, y 100..120 (20 px high) -> margin 3 px -> 97..203, 97..123.
    let plate = bbox(0.25, 0.5, 0.25, 0.1);
    let mut d = doc(&src);
    d.ocr = Some(ocr(&[
        ("OD AL 1509", plate.clone()),
        ("COOPER", bbox(0.7, 0.1, 0.2, 0.1)),
    ]));
    let settings = [
        ("output_dir", out.as_str()),
        ("style", "blackout"),
        ("redact_faces", "false"),
    ];
    let (d, warnings) = run(&PrivacyRedactPlugin::new(), d, &settings);
    let p = d.privacy.clone().unwrap();
    assert_eq!(
        p.plate_redaction,
        Some(PlateRedaction::Applied),
        "{:?}",
        warnings
    );
    assert_eq!(p.license_plates_redacted_count, 1);
    assert!(
        p.applied_rules
            .contains(&"redacted_1_plates_via_blackout".to_string()),
        "{:?}",
        p.applied_rules
    );
    assert!(p.is_redacted);

    let original = image::open(&src).unwrap().to_rgb8();
    let redacted = image::open(p.redacted_image_path.as_ref().unwrap())
        .unwrap()
        .to_rgb8();
    let margin = (20.0 * DEFAULT_PLATE_MARGIN).round() as u32;
    let inside = |x: u32, y: u32| {
        (100 - margin..200 + margin).contains(&x) && (100 - margin..120 + margin).contains(&y)
    };
    let ring =
        |x: u32, y: u32| inside(x, y) && !((100..200).contains(&x) && (100..120).contains(&y));
    let far = |x: u32, y: u32| !((90..210).contains(&x) && (90..130).contains(&y));
    for (x, y) in [
        (100 - margin, 100 - margin),
        (199 + margin, 119 + margin),
        (150, 110),
    ] {
        assert!(
            redacted.get_pixel(x, y).0.iter().all(|c| *c < 30),
            "({}, {}) not black",
            x,
            y
        );
    }
    assert!(
        mean_diff(&original, &redacted, ring) > 50.0,
        "margin not redacted"
    );
    assert!(
        mean_diff(&original, &redacted, far) < 12.0,
        "pixels outside changed"
    );

    // Faces and plates: one redacted image with both.
    let mut both = doc(&src);
    both.faces = Some(FacesInfo {
        faces: vec![DetectedFace {
            id: "face-1".into(),
            bbox: bbox(0.05, 0.05, 0.1, 0.2),
            confidence: 0.99,
            landmarks: None,
            embedding: None,
            person_id: None,
        }],
        detection_model: "test".into(),
    });
    both.ocr = Some(ocr(&[("OD AL 1509", plate)]));
    let caps = Arc::new(common::LogCaps::default());
    let map: HashMap<String, String> = [("output_dir", out.as_str()), ("style", "blackout")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let both = PrivacyRedactPlugin::new()
        .process(both, &PluginContext::with_settings(caps.clone(), map))
        .unwrap();
    let p = both.privacy.unwrap();
    assert_eq!(
        (p.face_redaction, p.plate_redaction),
        (Some(FaceRedaction::Applied), Some(PlateRedaction::Applied))
    );
    assert_eq!(
        (p.faces_redacted_count, p.license_plates_redacted_count),
        (1, 1)
    );
    assert_eq!(caps.writes.lock().unwrap().len(), 1, "one redacted image");
    let img = image::open(p.redacted_image_path.unwrap())
        .unwrap()
        .to_rgb8();
    assert!(
        img.get_pixel(40, 20).0.iter().all(|c| *c < 30),
        "face not redacted"
    );
    assert!(
        img.get_pixel(150, 110).0.iter().all(|c| *c < 30),
        "plate not redacted"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// redact-plates AC-3: redact_plates false gives disabled; an OCR result without plate gives no_plates; a missing OCR result gives failed with a warning; unreadable values warn and use the default, plate_margin outside 0-1 warns and is clamped
#[test]
fn test_ac3_states_and_settings() {
    let dir = common::temp_dir("rp2_ac3");
    let src = pattern_jpeg(&dir);
    let out = dir.join("out").to_string_lossy().to_string();
    let base = [("output_dir", out.as_str()), ("redact_faces", "false")];
    let with_plate = || {
        let mut d = doc(&src);
        d.ocr = Some(ocr(&[("FL89", bbox(0.25, 0.5, 0.25, 0.1))]));
        d
    };

    let mut s = base.to_vec();
    s.push(("redact_plates", "false"));
    let (d, w) = run(&PrivacyRedactPlugin::new(), with_plate(), &s);
    let p = d.privacy.unwrap();
    assert_eq!(p.plate_redaction, Some(PlateRedaction::Disabled));
    assert_eq!(
        (
            p.license_plates_redacted_count,
            p.redacted_image_path.is_none()
        ),
        (0, true)
    );
    assert!(w.is_empty(), "{:?}", w);

    let mut no_plates = doc(&src);
    no_plates.ocr = Some(ocr(&[("COOPER", bbox(0.1, 0.1, 0.2, 0.1))]));
    let (d, w) = run(&PrivacyRedactPlugin::new(), no_plates, &base);
    assert_eq!(
        d.privacy.unwrap().plate_redaction,
        Some(PlateRedaction::NoPlates)
    );
    assert!(w.is_empty(), "{:?}", w);

    let (d, w) = run(&PrivacyRedactPlugin::new(), doc(&src), &base);
    let p = d.privacy.unwrap();
    assert_eq!(p.plate_redaction, Some(PlateRedaction::Failed));
    assert!(p.redacted_image_path.is_none());
    assert!(
        w.iter().any(|m| m
            == &format!(
                "privacy-redact: no OCR result for '{}'; licence plates NOT redacted (ADR 0015)",
                src
            )),
        "{:?}",
        w
    );

    // Unreadable redact_plates: warning, default true.
    let mut s = base.to_vec();
    s.push(("redact_plates", "maybe"));
    let (d, w) = run(&PrivacyRedactPlugin::new(), with_plate(), &s);
    assert_eq!(
        d.privacy.unwrap().plate_redaction,
        Some(PlateRedaction::Applied)
    );
    assert!(w.iter().any(|m| m.contains("redact_plates")), "{:?}", w);

    // plate_margin: unreadable -> default, out of range -> clamped to 1.0 (margin 20 px for a 20 px box).
    for (value, black_at) in [("abc", (100 - 3, 110)), ("2.5", (100 - 20, 110))] {
        let mut s = base.to_vec();
        s.extend([("plate_margin", value), ("style", "blackout")]);
        let (d, w) = run(&PrivacyRedactPlugin::new(), with_plate(), &s);
        assert!(
            w.iter().any(|m| m.contains("plate_margin")),
            "{}: {:?}",
            value,
            w
        );
        let img = image::open(d.privacy.unwrap().redacted_image_path.unwrap())
            .unwrap()
            .to_rgb8();
        assert!(
            img.get_pixel(black_at.0, black_at.1)
                .0
                .iter()
                .all(|c| *c < 30),
            "{}: margin",
            value
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// redact-plates AC-4: display_source gives no source on failed (face or plate), the redacted image on applied (face or plate), else the working image; a photo with a plate and no face gets thumbnails from the redacted image; plate_redaction failed gives no thumbnails
#[test]
fn test_ac4_display_source_and_thumbnails() {
    let with = |face: Option<FaceRedaction>, plate: Option<PlateRedaction>| {
        let mut d = doc("/orig.jpg");
        d.privacy = Some(PrivacyInfo {
            face_redaction: face,
            plate_redaction: plate,
            redacted_image_path: Some("/r.jpg".into()),
            ..Default::default()
        });
        d
    };
    use FaceRedaction as F;
    use PlateRedaction as P;
    for (face, plate, expected) in [
        (Some(F::Failed), Some(P::Applied), None),
        (Some(F::Applied), Some(P::Failed), None),
        (Some(F::NoFaces), Some(P::Failed), None),
        (Some(F::Applied), Some(P::NoPlates), Some("/r.jpg")),
        (Some(F::NoFaces), Some(P::Applied), Some("/r.jpg")),
        (Some(F::Disabled), Some(P::Applied), Some("/r.jpg")),
        (Some(F::NoFaces), Some(P::NoPlates), Some("/orig.jpg")),
        (Some(F::Disabled), Some(P::Disabled), Some("/orig.jpg")),
        (None, None, Some("/orig.jpg")),
    ] {
        let d = with(face, plate);
        assert_eq!(display_source(&d), expected, "{:?} {:?}", face, plate);
    }
    let mut no_path = with(Some(F::NoFaces), Some(P::Applied));
    no_path.privacy.as_mut().unwrap().redacted_image_path = None;
    assert_eq!(
        display_source(&no_path),
        None,
        "applied without image shows nothing"
    );
    assert_eq!(
        display_source(&doc("/orig.jpg")),
        Some(pixel_source(&doc("/orig.jpg")))
    );

    // Plate, no face: the thumbnails come from the redacted image.
    let dir = common::temp_dir("rp2_ac4");
    let src = pattern_jpeg(&dir);
    let out = dir.join("out").to_string_lossy().to_string();
    let mut d = doc(&src);
    d.faces = Some(FacesInfo {
        faces: vec![],
        detection_model: "test".into(),
    });
    d.ocr = Some(ocr(&[("OD AL 1509", bbox(0.25, 0.5, 0.25, 0.1))]));
    let (d, _) = run(&PrivacyRedactPlugin::new(), d, &[("output_dir", &out)]);
    let redacted = d
        .privacy
        .as_ref()
        .unwrap()
        .redacted_image_path
        .clone()
        .unwrap();
    assert_eq!(display_source(&d), Some(redacted.as_str()));
    let caps = Arc::new(common::LogCaps::default());
    let map: HashMap<String, String> = [
        ("output_dir".to_string(), out.clone()),
        ("format".to_string(), "jpeg".to_string()),
    ]
    .into();
    let t = ThumbnailPlugin::new()
        .process(d, &PluginContext::with_settings(caps.clone(), map))
        .unwrap();
    assert!(!t.thumbnails.is_empty());
    assert_eq!(caps.reads.lock().unwrap().clone(), vec![redacted]);

    // plate_redaction failed (no OCR result): no thumbnails, with a warning.
    let mut d = doc(&src);
    d.faces = Some(FacesInfo {
        faces: vec![],
        detection_model: "test".into(),
    });
    let (d, _) = run(&PrivacyRedactPlugin::new(), d, &[("output_dir", &out)]);
    let caps = Arc::new(common::LogCaps::default());
    let map: HashMap<String, String> = [("output_dir".to_string(), out)].into();
    let t = ThumbnailPlugin::new()
        .process(d, &PluginContext::with_settings(caps.clone(), map))
        .unwrap();
    assert!(t.thumbnails.is_empty());
    assert!(caps.reads.lock().unwrap().is_empty());
    assert!(
        caps.warnings()
            .iter()
            .any(|w| w.contains("licence plates could not be redacted")),
        "{:?}",
        caps.warnings()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// redact-plates AC-5: with redact_plates on the host rejects a pipeline where ocr-text is missing, disabled or after privacy-redact, and one with thumbnail before privacy-redact even with redact_faces false; no ocr-text condition with redact_plates false; the default and all seven profiles pass
#[test]
fn test_ac5_pipeline_rules() {
    let yaml = |pipeline: &[&str], plugins: &str| {
        let mut s = String::from("pipeline:\n");
        for p in pipeline {
            s.push_str(&format!("  - {}\n", p));
        }
        s.push_str("plugins:\n");
        s.push_str(plugins);
        s
    };
    let faces_off =
        "  privacy-redact:\n    enabled: true\n    settings:\n      redact_faces: 'false'\n";
    let ok = ["metadata", "ocr-text", "privacy-redact", "thumbnail"];
    let missing = ["metadata", "privacy-redact", "thumbnail"];
    let after = ["metadata", "privacy-redact", "ocr-text", "thumbnail"];
    for pipeline in [&missing[..], &after[..]] {
        let err = AppConfig::load_from_str(&yaml(pipeline, faces_off))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("ocr-text must be enabled and run before privacy-redact")
                && err.contains("ADR 0015"),
            "{:?}: {}",
            pipeline,
            err
        );
    }
    let disabled = format!("{}  ocr-text:\n    enabled: false\n", faces_off);
    let err = AppConfig::load_from_str(&yaml(&ok, &disabled))
        .unwrap_err()
        .to_string();
    assert!(err.contains("ocr-text"), "{}", err);

    let thumb_first = ["metadata", "thumbnail", "ocr-text", "privacy-redact"];
    let err = AppConfig::load_from_str(&yaml(&thumb_first, faces_off))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("thumbnail (position 2)")
            && err.contains("unredacted licence plates")
            && err.contains("ADR 0015"),
        "{}",
        err
    );

    assert!(AppConfig::load_from_str(&yaml(&ok, faces_off)).is_ok());
    let plates_off = "  privacy-redact:\n    enabled: true\n    settings:\n      redact_faces: 'false'\n      redact_plates: 'false'\n";
    assert!(AppConfig::load_from_str(&yaml(&missing, plates_off)).is_ok());
    assert!(AppConfig::load_from_str(&yaml(&thumb_first, plates_off)).is_ok());

    AppConfig::default().validate_privacy_order().unwrap();
    for name in common::PROFILES {
        let cfg = AppConfig::load_from_file(common::repo_root().join(name))
            .unwrap_or_else(|e| panic!("{}: {}", name, e));
        cfg.validate_privacy_order()
            .unwrap_or_else(|e| panic!("{}: {}", name, e));
        let pos = |p: &str| cfg.pipeline.iter().position(|x| x == p).unwrap();
        assert!(pos("ocr-text") < pos("privacy-redact"), "{}", name);
    }
}

// redact-plates AC-6: WIT is wasmgeohost:media@0.4.0 with plate-redaction; plate_redaction survives host -> component -> host unchanged, None as well
#[test]
fn test_ac6_wit_round_trip() {
    let wit = std::fs::read_to_string(common::repo_root().join("wit/media-plugin.wit")).unwrap();
    assert!(wit.starts_with("package wasmgeohost:media@0.4.0;"));
    assert!(
        wit.contains("enum plate-redaction")
            && wit.contains("plate-redaction: option<plate-redaction>")
    );

    let mut config = common::with_components(AppConfig::default());
    config.component_cache = false;
    let rt = PluginRuntime::new(config).unwrap();
    use PlateRedaction as P;
    for value in [
        Some(P::Applied),
        Some(P::NoPlates),
        Some(P::Disabled),
        Some(P::Failed),
        None,
    ] {
        let mut d = doc("/a/b.jpg");
        d.privacy = Some(PrivacyInfo {
            plate_redaction: value,
            license_plates_redacted_count: 3,
            ..Default::default()
        });
        let back = rt
            .execute_plugin("countryflag", d)
            .unwrap()
            .privacy
            .unwrap();
        assert_eq!(
            (back.plate_redaction, back.license_plates_redacted_count),
            (value, 3)
        );
    }
    let json = serde_json::to_string(&PrivacyInfo {
        plate_redaction: Some(P::NoPlates),
        ..Default::default()
    })
    .unwrap();
    assert!(
        json.contains("\"plate_redaction\":\"no_plates\""),
        "{}",
        json
    );
    let old: PrivacyInfo = serde_json::from_str(r#"{"is_redacted":false,"faces_redacted_count":0,"license_plates_redacted_count":0,"original_gps_fuzzed":false}"#).unwrap();
    assert_eq!(old.plate_redaction, None);
}

/// Runs `flagme-host process` with config.yaml (components, relative output dirs below `dir`).
fn process(dir: &Path, image: &Path) -> UnifiedDocument {
    let config: String = std::fs::read_to_string(common::repo_root().join("config.yaml"))
        .unwrap()
        .lines()
        .map(|l| {
            if l.starts_with("database_path:") {
                format!("database_path: \"{}\"", dir.join("media.db").display())
            } else if l.starts_with("plugin_dir:") {
                format!("plugin_dir: \"{}\"", common::components_dir().display())
            } else if l.starts_with("component_cache:") {
                "component_cache: false".to_string()
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join("config.yaml"), config).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args([
            "process",
            image.to_str().unwrap(),
            "--config",
            "config.yaml",
        ])
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

// redact-plates AC-7: end to end with the components and config.yaml, every readable plate in the Wikimedia Commons test photos is changed in the redacted image and in the thumbnail, plate_redaction applied; the face photos give no_plates
#[test]
fn test_ac7_end_to_end() {
    let dir = common::temp_dir("rp2_ac7");
    for name in [
        "liechtenstein_fl9.jpg",
        "st_gallen_sg346753.jpg",
        "georgia_embassy_001d46.jpg",
        "germany_od_al_1509.jpg",
    ] {
        let d = process(&dir, &plate_fx(name));
        let p = d.privacy.clone().unwrap();
        assert_eq!(
            p.plate_redaction,
            Some(PlateRedaction::Applied),
            "{}: {:?}",
            name,
            d.ocr
        );
        let plates: Vec<&TextRegion> = d
            .ocr
            .as_ref()
            .unwrap()
            .regions
            .iter()
            .filter(|r| is_plate_text(&r.text))
            .collect();
        assert_eq!(p.license_plates_redacted_count, plates.len(), "{}", name);
        assert!(!plates.is_empty(), "{}", name);

        let original = image::open(plate_fx(name)).unwrap().to_rgb8();
        let redacted = image::open(dir.join(p.redacted_image_path.as_ref().unwrap()))
            .unwrap()
            .to_rgb8();
        let large = d
            .thumbnails
            .iter()
            .max_by_key(|t| t.width)
            .expect("thumbnails");
        let thumb = {
            let bytes = std::fs::read(dir.join(&large.path)).unwrap();
            let img = oxideav_avif::decode_rgba8(&bytes).unwrap();
            RgbImage::from_raw(
                img.width,
                img.height,
                img.data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2]])
                    .collect(),
            )
            .unwrap()
        };
        let original_small = image::imageops::resize(
            &original,
            thumb.width(),
            thumb.height(),
            image::imageops::FilterType::Triangle,
        );
        for r in plates {
            let inside = |w: u32, h: u32| {
                move |x: u32, y: u32| {
                    let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                    fx >= r.bbox.x
                        && fx < r.bbox.x + r.bbox.width
                        && fy >= r.bbox.y
                        && fy < r.bbox.y + r.bbox.height
                }
            };
            let (w, h) = original.dimensions();
            let d_full = mean_diff(&original, &redacted, inside(w, h));
            let (tw, th) = thumb.dimensions();
            let d_thumb = mean_diff(&original_small, &thumb, inside(tw, th));
            assert!(
                d_full > 15.0,
                "{} '{}': redacted image unchanged ({:.1})",
                name,
                r.text,
                d_full
            );
            assert!(
                d_thumb > 10.0,
                "{} '{}': thumbnail unchanged ({:.1})",
                name,
                r.text,
                d_thumb
            );
        }
    }
    for name in ["apollo11.jpg", "expedition64.jpg"] {
        let d = process(&dir, &face_fx(name));
        assert_eq!(
            d.privacy.unwrap().plate_redaction,
            Some(PlateRedaction::NoPlates),
            "{}",
            name
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// redact-plates AC-8: plugin README, README, CHANGELOG, docs/security_de.md, NOTICE and fixtures/plates/SOURCES.md describe the rule, the settings, the limits, WIT 0.4.0 and where the test images come from
#[test]
fn test_ac8_documentation() {
    let root = common::repo_root();
    let read =
        |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{}: {}", p, e));
    let plugin = read("plugins/privacy-redact/README.md");
    for needle in [
        "redact_plates",
        "plate_margin",
        "plate_redaction",
        "0015-redact-plates-from-ocr.md",
        "ocr-text",
    ] {
        assert!(plugin.contains(needle), "plugin README lacks {}", needle);
    }
    assert!(read("README.md").contains("licence plates"), "README");
    let changelog = read("CHANGELOG.md");
    let unreleased = &changelog
        [changelog.find("## [Unreleased]").unwrap()..changelog.find("## [0.7.0]").unwrap()];
    for needle in ["#88", "0015", "wasmgeohost:media@0.4.0", "redact_plates"] {
        assert!(unreleased.contains(needle), "CHANGELOG lacks {}", needle);
    }
    let security = read("docs/security_de.md");
    assert!(
        security.contains("Kennzeichen")
            && (security.contains("ADR 0015")
                || security.contains("0015-redact-plates-from-ocr.md")),
        "security notes"
    );
    let notice = read("NOTICE");
    for needle in [
        "Walser.FL",
        "Saviour1981",
        "Vladimer Shioshvili",
        "Matti Blume",
        "CC BY-SA",
    ] {
        assert!(notice.contains(needle), "NOTICE lacks {}", needle);
    }
    let sources = read("crates/host/tests/fixtures/plates/SOURCES.md");
    for f in [
        "liechtenstein_fl9.jpg",
        "st_gallen_sg346753.jpg",
        "georgia_embassy_001d46.jpg",
        "germany_od_al_1509.jpg",
    ] {
        assert!(
            sources.contains(f)
                && root
                    .join("crates/host/tests/fixtures/plates")
                    .join(f)
                    .is_file(),
            "{}",
            f
        );
    }
}
