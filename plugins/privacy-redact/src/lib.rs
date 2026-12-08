use flagme_sdk::{
    BoundingBox, DetectedFace, FaceRedaction, PlateRedaction, Plugin, PluginContext, PluginResult,
    PluginSettings, PrivacyInfo, SettingsCache, SettingsReader, TextRegion, UnifiedDocument,
};
use image::codecs::jpeg::JpegEncoder;
use image::{imageops, ImageFormat, Rgb, RgbImage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RedactionStyle {
    #[default]
    Pixelate,
    Blur,
    Blackout,
}

/// Configuration settings for the privacy redaction plugin.
#[derive(Debug, Clone)]
pub struct PrivacySettings {
    pub style: RedactionStyle,
    pub block_size: u32,
    pub blur_sigma: f32,
    pub redact_faces: bool,
    /// Redact OCR text regions that look like licence plates (ADR 0015).
    pub redact_plates: bool,
    /// Margin added on every side of a plate region, as a share of its height (0–1).
    pub plate_margin: f32,
    pub fuzz_gps: bool,
    pub gps_decimal_places: u32,
    pub strip_serial_numbers: bool,
    pub output_dir: String,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            style: RedactionStyle::Pixelate,
            block_size: 16,
            blur_sigma: 24.0,
            redact_faces: true,
            redact_plates: true,
            plate_margin: DEFAULT_PLATE_MARGIN,
            fuzz_gps: true,
            gps_decimal_places: 2,
            strip_serial_numbers: true,
            // Next to the thumbnails made from it (ADR 0012).
            output_dir: "cache/thumbnails".to_string(),
        }
    }
}

impl PluginSettings for PrivacySettings {
    const PLUGIN: &'static str = "privacy-redact";

    /// Overlays `config.yaml` `settings` onto `base`. Supports canonical and alias names.
    fn from_reader(base: &Self, r: &mut SettingsReader<'_>) -> Self {
        Self {
            style: r.choice(
                "style",
                &["redaction_style"],
                &[
                    (&["pixelate", "mosaic"], RedactionStyle::Pixelate),
                    (&["blur", "gaussian"], RedactionStyle::Blur),
                    (&["blackout", "solid", "mask"], RedactionStyle::Blackout),
                ],
                &[],
                base.style,
            ),
            block_size: r.u32("block_size", &[], 2..=128, base.block_size),
            blur_sigma: r.f32("blur_sigma", &[], 1.0..=100.0, base.blur_sigma),
            redact_faces: r.bool("redact_faces", &[], base.redact_faces),
            redact_plates: r.bool("redact_plates", &[], base.redact_plates),
            plate_margin: r.f32("plate_margin", &[], 0.0..=1.0, base.plate_margin),
            fuzz_gps: r.bool("fuzz_gps", &["fuzz_gps_coordinates"], base.fuzz_gps),
            gps_decimal_places: r.u32("gps_decimal_places", &[], 0..=6, base.gps_decimal_places),
            strip_serial_numbers: r.bool(
                "strip_serial_numbers",
                &["strip_serials"],
                base.strip_serial_numbers,
            ),
            output_dir: r.path("output_dir", &[], &base.output_dir),
        }
    }
}

/// Privacy Redaction & Sanitizing Plugin.
pub struct PrivacyRedactPlugin {
    settings: SettingsCache<PrivacySettings>,
}

impl Default for PrivacyRedactPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivacyRedactPlugin {
    pub fn new() -> Self {
        Self::with_settings(PrivacySettings::default())
    }

    pub fn with_settings(settings: PrivacySettings) -> Self {
        Self {
            settings: SettingsCache::new(settings),
        }
    }

    /// Reads, decodes and redacts the source image for every valid region (faces and plates),
    /// then re-encodes it as JPEG and writes it through the `filesystem` capability.
    ///
    /// Returns the numbers of processed faces and plates, or a human-readable failure reason.
    fn write_redacted_image(
        &self,
        source_path: &str,
        out_path: &str,
        regions: &[RedactRegion],
        active_settings: &PrivacySettings,
        ctx: &PluginContext,
    ) -> Result<RedactCounts, String> {
        let bytes = ctx
            .capabilities
            .fs_read(source_path)
            .map_err(|e| format!("cannot read '{}': {}", source_path, e))?;
        let (encoded, counts) = redact_jpeg_regions(&bytes, regions, active_settings, |msg| {
            ctx.capabilities.log("warn", msg)
        })?;
        ctx.capabilities
            .fs_write(out_path, &encoded)
            .map_err(|e| format!("cannot write '{}': {}", out_path, e))?;
        Ok(counts)
    }
}

/// JPEG quality used when re-encoding the redacted copy.
pub const REDACTED_JPEG_QUALITY: u8 = 90;

/// Default `plate_margin`: 15 % of the plate height on every side (country code, seals; ADR 0015).
pub const DEFAULT_PLATE_MARGIN: f32 = 0.15;

/// ADR 0015: an OCR text looks like a licence plate if, without characters that are neither
/// letters nor digits, it has 3–10 characters and contains at least one letter and one digit.
pub fn is_plate_text(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    (3..=10).contains(&chars.len())
        && chars.iter().any(|c| c.is_alphabetic())
        && chars.iter().any(|c| c.is_numeric())
}

/// OCR regions that look like licence plates ([`is_plate_text`]).
pub fn plate_regions(regions: &[TextRegion]) -> Vec<&TextRegion> {
    regions.iter().filter(|r| is_plate_text(&r.text)).collect()
}

/// What a region to redact is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    Face,
    Plate,
}

/// A region to redact: a face box or a plate region (normalised bounding box).
#[derive(Debug, Clone)]
pub struct RedactRegion {
    pub kind: RegionKind,
    /// Face id or OCR text, for warnings.
    pub label: String,
    pub bbox: BoundingBox,
}

/// Numbers of redacted regions per kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RedactCounts {
    pub faces: usize,
    pub plates: usize,
}

/// `rect` grown by `margin` × its height on every side, clamped to the image.
pub fn expand_rect(rect: PixelRect, margin: f32, img_width: u32, img_height: u32) -> PixelRect {
    let m = (rect.height as f32 * margin.max(0.0)).round() as u32;
    let x0 = rect.x.saturating_sub(m);
    let y0 = rect.y.saturating_sub(m);
    let x1 = (rect.x + rect.width + m).min(img_width);
    let y1 = (rect.y + rect.height + m).min(img_height);
    PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

/// Pixel rectangle inside an image (`x`, `y` = top-left corner).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    /// True if the pixel (`px`, `py`) lies inside the rectangle.
    pub fn contains(&self, px: u32, py: u32) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }
}

/// Converts a normalised bounding box (0.0–1.0) into a pixel rectangle that fully covers it.
///
/// Coordinates are clamped to the image; non-finite values or an empty area yield `None`.
pub fn bbox_to_rect(bbox: &BoundingBox, img_width: u32, img_height: u32) -> Option<PixelRect> {
    let vals = [bbox.x, bbox.y, bbox.width, bbox.height];
    if vals.iter().any(|v| !v.is_finite()) || img_width == 0 || img_height == 0 {
        return None;
    }
    let span = |start: f32, len: f32, size: u32| -> (u32, u32) {
        let a = start.clamp(0.0, 1.0) as f64;
        let b = (start + len).clamp(0.0, 1.0) as f64;
        // EPS absorbs f32 representation error (e.g. 0.25 + 0.3 = 0.55000001).
        const EPS: f64 = 1e-3;
        let lo = (a * size as f64 + EPS).floor() as u32;
        let hi = ((b * size as f64 - EPS).ceil().max(0.0) as u32).min(size);
        (lo.min(size), hi)
    };
    let (x0, x1) = span(bbox.x, bbox.width, img_width);
    let (y0, y1) = span(bbox.y, bbox.height, img_height);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Destructively obfuscates `rect` in `img`. Pixels outside `rect` are left untouched.
///
/// `rect` must lie inside the image (as produced by [`bbox_to_rect`]).
pub fn redact_region(
    img: &mut RgbImage,
    rect: PixelRect,
    style: RedactionStyle,
    block_size: u32,
    blur_sigma: f32,
) {
    match style {
        RedactionStyle::Blackout => {
            for py in rect.y..rect.y + rect.height {
                for px in rect.x..rect.x + rect.width {
                    img.put_pixel(px, py, Rgb([0, 0, 0]));
                }
            }
        }
        RedactionStyle::Pixelate => {
            let block = block_size.max(1);
            let mut by = rect.y;
            while by < rect.y + rect.height {
                let bh = block.min(rect.y + rect.height - by);
                let mut bx = rect.x;
                while bx < rect.x + rect.width {
                    let bw = block.min(rect.x + rect.width - bx);
                    let mut sum = [0u64; 3];
                    for py in by..by + bh {
                        for px in bx..bx + bw {
                            let p = img.get_pixel(px, py).0;
                            for c in 0..3 {
                                sum[c] += p[c] as u64;
                            }
                        }
                    }
                    let n = (bw as u64) * (bh as u64);
                    let avg = Rgb([
                        ((sum[0] + n / 2) / n) as u8,
                        ((sum[1] + n / 2) / n) as u8,
                        ((sum[2] + n / 2) / n) as u8,
                    ]);
                    for py in by..by + bh {
                        for px in bx..bx + bw {
                            img.put_pixel(px, py, avg);
                        }
                    }
                    bx += bw;
                }
                by += bh;
            }
        }
        RedactionStyle::Blur => {
            let sub = imageops::crop_imm(img, rect.x, rect.y, rect.width, rect.height).to_image();
            let blurred = imageops::blur(&sub, blur_sigma);
            imageops::replace(img, &blurred, rect.x as i64, rect.y as i64);
        }
    }
}

/// Decodes a JPEG, redacts every valid face bounding box and re-encodes it as JPEG.
///
/// Invalid boxes are skipped and reported through `warn`. Returns the encoded bytes and the
/// number of processed faces, or an error if decoding/encoding fails or no box has a valid area.
pub fn redact_jpeg(
    source: &[u8],
    faces: &[DetectedFace],
    settings: &PrivacySettings,
    warn: impl FnMut(&str),
) -> Result<(Vec<u8>, usize), String> {
    let regions: Vec<RedactRegion> = faces
        .iter()
        .map(|f| RedactRegion {
            kind: RegionKind::Face,
            label: f.id.clone(),
            bbox: f.bbox.clone(),
        })
        .collect();
    redact_jpeg_regions(source, &regions, settings, warn)
        .map(|(bytes, counts)| (bytes, counts.faces))
}

/// Decodes a JPEG, redacts every valid region (plates grown by `plate_margin`) and re-encodes it.
///
/// Invalid boxes are skipped and reported through `warn`. Returns the encoded bytes and the
/// numbers of processed faces and plates, or an error if decoding/encoding fails or no region has
/// a valid area.
pub fn redact_jpeg_regions(
    source: &[u8],
    regions: &[RedactRegion],
    settings: &PrivacySettings,
    mut warn: impl FnMut(&str),
) -> Result<(Vec<u8>, RedactCounts), String> {
    let decoded = image::load_from_memory_with_format(source, ImageFormat::Jpeg)
        .map_err(|e| format!("cannot decode source image as JPEG: {}", e))?;
    let mut img = decoded.to_rgb8();
    let (w, h) = img.dimensions();

    let mut counts = RedactCounts::default();
    for region in regions {
        match bbox_to_rect(&region.bbox, w, h) {
            Some(rect) => {
                let rect = match region.kind {
                    RegionKind::Face => rect,
                    RegionKind::Plate => expand_rect(rect, settings.plate_margin, w, h),
                };
                redact_region(&mut img, rect, settings.style, settings.block_size, settings.blur_sigma);
                match region.kind {
                    RegionKind::Face => counts.faces += 1,
                    RegionKind::Plate => counts.plates += 1,
                }
            }
            None => warn(&format!(
                "privacy-redact: {} '{}' skipped, bounding box {:?} has no valid area in {}x{} image",
                match region.kind {
                    RegionKind::Face => "face",
                    RegionKind::Plate => "plate",
                },
                region.label,
                region.bbox,
                w,
                h
            )),
        }
    }
    if counts.faces + counts.plates == 0 {
        return Err(match regions.iter().all(|r| r.kind == RegionKind::Face) {
            true => "no face bounding box with a valid area".to_string(),
            false => "no face or plate bounding box with a valid area".to_string(),
        });
    }

    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, REDACTED_JPEG_QUALITY)
        .encode_image(&img)
        .map_err(|e| format!("cannot encode redacted JPEG: {}", e))?;
    Ok((out, counts))
}

impl Plugin for PrivacyRedactPlugin {
    fn name(&self) -> &'static str {
        "privacy-redact"
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn process(
        &self,
        mut doc: UnifiedDocument,
        ctx: &PluginContext,
    ) -> PluginResult<UnifiedDocument> {
        let active_settings = self.settings.get_or_parse(ctx);

        ctx.capabilities.log(
            "info",
            &format!(
                "Running privacy redaction and sanitization on '{}'",
                doc.file.path
            ),
        );

        let mut applied_rules = Vec::new();
        let mut faces_count = 0;
        let mut plates_count = 0;
        let mut redacted_path = None;
        // ADR 0012/0015: every run states both results; thumbnails depend on them.
        let mut face_redaction = if active_settings.redact_faces {
            FaceRedaction::Failed
        } else {
            FaceRedaction::Disabled
        };
        let mut plate_redaction = if active_settings.redact_plates {
            PlateRedaction::Failed
        } else {
            PlateRedaction::Disabled
        };

        // 1. Visual Obfuscation (faces and licence plates, one redacted image)
        let mut regions = Vec::new();
        if active_settings.redact_faces {
            match doc.faces.as_ref() {
                None => ctx.capabilities.log(
                    "warn",
                    &format!(
                        "privacy-redact: no face detection result for '{}'; faces NOT redacted",
                        doc.file.path
                    ),
                ),
                Some(f) if f.faces.is_empty() => face_redaction = FaceRedaction::NoFaces,
                Some(f) => regions.extend(f.faces.iter().map(|face| RedactRegion {
                    kind: RegionKind::Face,
                    label: face.id.clone(),
                    bbox: face.bbox.clone(),
                })),
            }
        }
        if active_settings.redact_plates {
            match doc.ocr.as_ref() {
                None => ctx.capabilities.log(
                    "warn",
                    &format!(
                        "privacy-redact: no OCR result for '{}'; licence plates NOT redacted (ADR 0015)",
                        doc.file.path
                    ),
                ),
                Some(ocr) => {
                    let plates = plate_regions(&ocr.regions);
                    if plates.is_empty() {
                        plate_redaction = PlateRedaction::NoPlates;
                    }
                    regions.extend(plates.into_iter().map(|r| RedactRegion {
                        kind: RegionKind::Plate,
                        label: r.text.clone(),
                        bbox: r.bbox.clone(),
                    }));
                }
            }
        }
        if !regions.is_empty() {
            let safe_id = doc.id.replace('/', "_");
            let out_path = format!("{}/{}.redacted.jpg", active_settings.output_dir, safe_id);
            // Working image if set (ADR 0011): face boxes and OCR regions refer to it.
            let source = flagme_sdk::pixel_source(&doc).to_string();
            let style_str = match active_settings.style {
                RedactionStyle::Pixelate => "pixelate",
                RedactionStyle::Blur => "blur",
                RedactionStyle::Blackout => "blackout",
            };
            match self.write_redacted_image(&source, &out_path, &regions, &active_settings, ctx) {
                Ok(counts) => {
                    if counts.faces > 0 {
                        applied_rules
                            .push(format!("redacted_{}_faces_via_{}", counts.faces, style_str));
                        faces_count = counts.faces;
                        face_redaction = FaceRedaction::Applied;
                    }
                    if counts.plates > 0 {
                        applied_rules.push(format!(
                            "redacted_{}_plates_via_{}",
                            counts.plates, style_str
                        ));
                        plates_count = counts.plates;
                        plate_redaction = PlateRedaction::Applied;
                    }
                    redacted_path = Some(out_path);
                    // A requested kind whose boxes were all invalid stays `failed` (fail closed).
                    if face_redaction == FaceRedaction::Failed && doc.faces.is_some() {
                        ctx.capabilities.log(
                            "warn",
                            &format!("privacy-redact: faces in '{}' NOT redacted: no face bounding box with a valid area", doc.file.path),
                        );
                    }
                    if plate_redaction == PlateRedaction::Failed && doc.ocr.is_some() {
                        ctx.capabilities.log(
                            "warn",
                            &format!("privacy-redact: licence plates in '{}' NOT redacted: no plate bounding box with a valid area", doc.file.path),
                        );
                    }
                }
                Err(reason) => ctx.capabilities.log(
                    "warn",
                    &format!(
                        "privacy-redact: faces and licence plates in '{}' NOT redacted: {}",
                        doc.file.path, reason
                    ),
                ),
            }
        }

        // 2. GPS Fuzzing
        let mut gps_fuzzed = false;
        if active_settings.fuzz_gps {
            if let Some(loc) = &mut doc.location {
                if let (Some(lat), Some(lon)) = (loc.latitude, loc.longitude) {
                    let factor = 10f64.powi(active_settings.gps_decimal_places as i32);
                    loc.latitude = Some((lat * factor).round() / factor);
                    loc.longitude = Some((lon * factor).round() / factor);
                    gps_fuzzed = true;
                    applied_rules.push(format!(
                        "fuzzed_gps_precision_{}_decimals",
                        active_settings.gps_decimal_places
                    ));
                }
            }
        }

        // 3. Hardware Serial Number Stripping
        if active_settings.strip_serial_numbers {
            if let Some(meta) = &mut doc.metadata {
                let initial_len = meta.raw_tags.len();
                meta.raw_tags.retain(|k, _| {
                    let key_lower = k.to_lowercase();
                    !key_lower.contains("serialnumber") && !key_lower.contains("serial_number")
                });
                if meta.raw_tags.len() < initial_len {
                    applied_rules.push("stripped_hardware_serial_numbers".to_string());
                }
            }
        }

        doc.privacy = Some(PrivacyInfo {
            is_redacted: !applied_rules.is_empty(),
            faces_redacted_count: faces_count,
            license_plates_redacted_count: plates_count,
            original_gps_fuzzed: gps_fuzzed,
            redacted_image_path: redacted_path,
            applied_rules,
            face_redaction: Some(face_redaction),
            plate_redaction: Some(plate_redaction),
        });

        Ok(doc)
    }
}

flagme_sdk::export_plugin!(PrivacyRedactPlugin, PrivacyRedactPlugin::new);
