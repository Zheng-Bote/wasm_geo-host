use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wasm_geo_models::*;

/// Search result item returned by full-text search.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResult {
    pub photo_id: String,
    pub filename: String,
    pub rank: f64,
}

/// Similarity search result item returned by vector cosine similarity matching.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SimilarityResult {
    pub photo_id: String,
    pub score: f32,
}

/// SQLite storage implementation for WASM Geo Host.
pub struct Storage {
    db_path: String,
    photos: Arc<Mutex<HashMap<String, FileInfo>>>,
    metadata: Arc<Mutex<HashMap<String, MetadataInfo>>>,
    locations: Arc<Mutex<HashMap<String, LocationInfo>>>,
    countries: Arc<Mutex<HashMap<String, CountryInfo>>>,
    thumbnails: Arc<Mutex<HashMap<String, Vec<ThumbnailEntry>>>>,
    ai_tags: Arc<Mutex<HashMap<String, AiInfo>>>,
    duplicates: Arc<Mutex<HashMap<String, DuplicateInfo>>>,
    timelines: Arc<Mutex<HashMap<String, TimelineInfo>>>,
    weather: Arc<Mutex<HashMap<String, WeatherInfo>>>,
    ocr: Arc<Mutex<HashMap<String, OcrInfo>>>,
    faces: Arc<Mutex<HashMap<String, FacesInfo>>>,
    privacy: Arc<Mutex<HashMap<String, PrivacyInfo>>>,
}

impl Storage {
    pub fn new(db_path: impl Into<String>) -> Self {
        let storage = Self {
            db_path: db_path.into(),
            photos: Arc::new(Mutex::new(HashMap::new())),
            metadata: Arc::new(Mutex::new(HashMap::new())),
            locations: Arc::new(Mutex::new(HashMap::new())),
            countries: Arc::new(Mutex::new(HashMap::new())),
            thumbnails: Arc::new(Mutex::new(HashMap::new())),
            ai_tags: Arc::new(Mutex::new(HashMap::new())),
            duplicates: Arc::new(Mutex::new(HashMap::new())),
            timelines: Arc::new(Mutex::new(HashMap::new())),
            weather: Arc::new(Mutex::new(HashMap::new())),
            ocr: Arc::new(Mutex::new(HashMap::new())),
            faces: Arc::new(Mutex::new(HashMap::new())),
            privacy: Arc::new(Mutex::new(HashMap::new())),
        };
        storage.load_existing_from_disk();
        storage
    }

    /// Applies the schema to the SQLite database file (created if missing), then loads existing
    /// records into memory. `Err` if the database cannot be opened or the schema not applied (ADR 0016).
    pub fn init_schema(&self) -> anyhow::Result<()> {
        self.open(Access::Write)
            .and_then(|conn| {
                MIGRATIONS
                    .iter()
                    .try_for_each(|sql| conn.execute_batch(sql))
            })
            .map_err(|e| anyhow::anyhow!("cannot initialise database {}: {}", self.db_path, e))?;

        self.load_existing_from_disk();

        tracing::info!(db = %self.db_path, "Applied database migrations successfully to SQLite database");
        Ok(())
    }

    /// Opens a connection to the database for one operation (ADR 0016): read-only connections never
    /// create the file; every connection waits up to [`BUSY_TIMEOUT_MS`] for locks and keeps foreign
    /// keys off, as the `sqlite3` CLI did before (the bundled SQLite turns them on by default).
    fn open(&self, access: Access) -> rusqlite::Result<Connection> {
        open_connection(&self.db_path, access)
    }

    /// Loads existing documents from the SQLite database file into the in-memory caches. Errors are
    /// logged as warnings; a missing file is not created.
    pub fn load_existing_from_disk(&self) {
        if !Path::new(&self.db_path).exists() {
            return;
        }
        let conn = match self.open(Access::Read) {
            Ok(conn) => conn,
            Err(e) => {
                tracing::warn!(db = %self.db_path, error = %e, "cannot open database for reading");
                return;
            }
        };
        if let Err(e) = self.load_from(&conn) {
            tracing::warn!(db = %self.db_path, error = %e, "cannot load documents from database");
        }
    }

    fn load_from(&self, conn: &Connection) -> rusqlite::Result<()> {
        // 1. Complete UnifiedDocuments from documents_store
        let mut stmt = conn.prepare("SELECT doc_json FROM documents_store")?;
        for json in stmt.query_map([], |row| row.get::<_, String>(0))? {
            match serde_json::from_str::<UnifiedDocument>(&json?) {
                Ok(doc) => self.cache_document_in_memory(&doc),
                Err(e) => {
                    tracing::warn!(db = %self.db_path, error = %e, "skipping unreadable document in documents_store")
                }
            }
        }

        // 2. Rows of the relational tables that are not in documents_store
        let mut stmt = conn
            .prepare("SELECT id, file_path, filename, size_bytes, mime_type, sha256 FROM photos")?;
        let rows = stmt.query_map([], |row| {
            let sha256: Option<String> = row.get(5)?;
            Ok((
                row.get::<_, String>(0)?,
                FileInfo {
                    path: row.get(1)?,
                    filename: row.get(2)?,
                    size_bytes: row.get::<_, i64>(3)?.max(0) as u64,
                    mime_type: row.get(4)?,
                    sha256: sha256.filter(|s| !s.is_empty()),
                },
            ))
        })?;
        for row in rows {
            let (id, file_info) = row?;
            self.photos.lock().unwrap().entry(id).or_insert(file_info);
        }

        let mut stmt = conn.prepare(
            "SELECT country_code, country_name, flag_emoji, continent, region FROM countries",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(CountryInfo {
                country_code: row.get(0)?,
                country_name: row.get(1)?,
                flag_emoji: row.get(2)?,
                continent: row.get(3)?,
                region: row.get(4)?,
            })
        })?;
        for row in rows {
            let country = row?;
            self.countries
                .lock()
                .unwrap()
                .entry(country.country_code.clone())
                .or_insert(country);
        }

        let mut stmt = conn.prepare(
            "SELECT photo_id, latitude, longitude, altitude, country, country_code, region, county, city, local_country, local_region, local_city, local_language FROM locations",
        )?;
        let rows = stmt.query_map([], |row| {
            let text = |i: usize| -> rusqlite::Result<Option<String>> {
                Ok(row.get::<_, Option<String>>(i)?.filter(|s| !s.is_empty()))
            };
            Ok((
                row.get::<_, String>(0)?,
                LocationInfo {
                    latitude: row.get(1)?,
                    longitude: row.get(2)?,
                    altitude: row.get(3)?,
                    country: text(4)?,
                    country_code: text(5)?,
                    region: text(6)?,
                    county: text(7)?,
                    city: text(8)?,
                    local_country: text(9)?,
                    local_region: text(10)?,
                    local_city: text(11)?,
                    local_language: text(12)?,
                },
            ))
        })?;
        for row in rows {
            let (id, loc) = row?;
            self.locations.lock().unwrap().entry(id).or_insert(loc);
        }
        Ok(())
    }

    fn cache_document_in_memory(&self, doc: &UnifiedDocument) {
        let mut photos = self.photos.lock().unwrap();
        photos.insert(doc.id.clone(), doc.file.clone());

        if let Some(meta) = &doc.metadata {
            let mut metadata = self.metadata.lock().unwrap();
            metadata.insert(doc.id.clone(), meta.clone());
        }

        if let Some(loc) = &doc.location {
            let mut locations = self.locations.lock().unwrap();
            locations.insert(doc.id.clone(), loc.clone());
        }

        if let Some(country) = &doc.country {
            let mut countries = self.countries.lock().unwrap();
            countries.insert(country.country_code.clone(), country.clone());
        }

        if !doc.thumbnails.is_empty() {
            let mut thumbnails = self.thumbnails.lock().unwrap();
            thumbnails.insert(doc.id.clone(), doc.thumbnails.clone());
        }

        if let Some(ai) = &doc.ai {
            let mut ai_tags = self.ai_tags.lock().unwrap();
            ai_tags.insert(doc.id.clone(), ai.clone());
        }

        if let Some(dup) = &doc.duplicate {
            let mut duplicates = self.duplicates.lock().unwrap();
            duplicates.insert(doc.id.clone(), dup.clone());
        }

        if let Some(tl) = &doc.timeline {
            let mut timelines = self.timelines.lock().unwrap();
            timelines.insert(doc.id.clone(), tl.clone());
        }

        if let Some(w) = &doc.weather {
            let mut weather = self.weather.lock().unwrap();
            weather.insert(doc.id.clone(), w.clone());
        }

        if let Some(o) = &doc.ocr {
            let mut ocr = self.ocr.lock().unwrap();
            ocr.insert(doc.id.clone(), o.clone());
        }

        if let Some(f) = &doc.faces {
            let mut faces = self.faces.lock().unwrap();
            faces.insert(doc.id.clone(), f.clone());
        }

        if let Some(p) = &doc.privacy {
            let mut privacy = self.privacy.lock().unwrap();
            privacy.insert(doc.id.clone(), p.clone());
        }
    }

    /// Persists a UnifiedDocument into the SQLite tables on disk, then into memory. The statements
    /// run in **one** transaction and wait for a lock held by another writer; on any SQL error
    /// nothing of the document is stored and `Err` is returned (issue #91).
    pub fn save_document(&self, doc: &UnifiedDocument) -> anyhow::Result<()> {
        self.write(|tx| write_document(tx, doc))?;

        self.cache_document_in_memory(doc);
        tracing::info!(photo_id = %doc.id, db = %self.db_path, "Document persisted to SQLite database file");
        Ok(())
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction and commits; `Err` with the SQLite message
    /// (nothing is kept) if opening, any statement or the commit fails.
    fn write(&self, f: impl FnOnce(&Transaction) -> rusqlite::Result<()>) -> anyhow::Result<()> {
        let run = || -> rusqlite::Result<()> {
            let mut conn = self.open(Access::Write)?;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            f(&tx)?;
            tx.commit()
        };
        run().map_err(|e| anyhow::anyhow!("database update failed: {}", e))
    }

    /// Replaces everything stored for `doc.id` by `doc` (ADR 0014): deletes all rows of the photo in
    /// the per-photo tables and writes the document in **one** transaction, then replaces the
    /// in-memory cache. Unlike [`Storage::save_document`], fields that are now empty (e.g. no
    /// thumbnails) leave no old rows behind. On any SQL error nothing changes and `Err` is returned.
    pub fn replace_document(&self, doc: &UnifiedDocument) -> anyhow::Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM photos WHERE id = ?1", [&doc.id])?;
            for table in PER_PHOTO_TABLES {
                tx.execute(
                    &format!("DELETE FROM {} WHERE photo_id = ?1", table),
                    [&doc.id],
                )?;
            }
            write_document(tx, doc)?;
            tx.execute_batch(PERSONS_FIXUP_SQL)
        })?;

        self.remove_from_memory(&doc.id);
        self.cache_document_in_memory(doc);
        tracing::info!(photo_id = %doc.id, db = %self.db_path, "Document replaced in SQLite database file");
        Ok(())
    }

    /// Drops every in-memory entry of one photo (countries are shared and stay).
    fn remove_from_memory(&self, id: &str) {
        self.photos.lock().unwrap().remove(id);
        self.metadata.lock().unwrap().remove(id);
        self.locations.lock().unwrap().remove(id);
        self.thumbnails.lock().unwrap().remove(id);
        self.ai_tags.lock().unwrap().remove(id);
        self.duplicates.lock().unwrap().remove(id);
        self.timelines.lock().unwrap().remove(id);
        self.weather.lock().unwrap().remove(id);
        self.ocr.lock().unwrap().remove(id);
        self.faces.lock().unwrap().remove(id);
        self.privacy.lock().unwrap().remove(id);
    }

    /// IDs of all stored documents, sorted.
    pub fn document_ids(&self) -> Vec<String> {
        self.load_existing_from_disk();
        let mut ids: Vec<String> = self.photos.lock().unwrap().keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Files that stored documents reference as display images: thumbnail files and redacted images.
    pub fn referenced_files(&self) -> std::collections::HashSet<String> {
        let mut files: std::collections::HashSet<String> = self
            .thumbnails
            .lock()
            .unwrap()
            .values()
            .flatten()
            .map(|t| t.path.clone())
            .collect();
        files.extend(
            self.privacy
                .lock()
                .unwrap()
                .values()
                .filter_map(|p| p.redacted_image_path.clone()),
        );
        files
    }
}

/// How long a connection waits for a lock held by another connection or process, in milliseconds (issue #91).
const BUSY_TIMEOUT_MS: u64 = 10_000;

/// Schema migrations in order; `init_schema` applies all of them (each is idempotent).
const MIGRATIONS: [&str; 2] = [
    include_str!("../migrations/20261125000000_init.sql"),
    // `kv_store` of the `kv` capability (ADR 0017).
    include_str!("../migrations/20261130000000_kv_store.sql"),
];

/// What a connection is opened for (ADR 0016).
#[derive(Clone, Copy)]
pub(crate) enum Access {
    /// `READ_ONLY`: never creates or changes the file.
    Read,
    /// `READ_WRITE` without `CREATE`: changes an existing database, never creates one (ADR 0017).
    ReadWrite,
    /// `READ_WRITE | CREATE`.
    Write,
}

/// Opens a connection to `path` for one operation (ADR 0016): every connection waits up to
/// [`BUSY_TIMEOUT_MS`] for locks and keeps foreign keys off, as the `sqlite3` CLI did before
/// (the bundled SQLite turns them on by default).
pub(crate) fn open_connection(path: &str, access: Access) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_NO_MUTEX
        | match access {
            Access::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
            Access::ReadWrite => OpenFlags::SQLITE_OPEN_READ_WRITE,
            Access::Write => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        };
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    Ok(conn)
}

/// Tables with one or more rows per photo, keyed by `photo_id` (`photos` itself is keyed by `id`).
const PER_PHOTO_TABLES: [&str; 14] = [
    "documents_store",
    "metadata",
    "locations",
    "thumbnails",
    "ai_tags",
    "duplicates",
    "timelines",
    "privacy_redactions",
    "photos_fts",
    "photo_embeddings",
    "weather",
    "ocr_texts",
    "ocr_regions",
    "faces",
];

/// Keeps every person pointing at an existing face (e.g. after its photo was reprocessed).
const PERSONS_FIXUP_SQL: &str = "UPDATE persons SET representative_face_id = (SELECT id FROM faces WHERE person_id = persons.id ORDER BY rowid LIMIT 1) \
     WHERE representative_face_id IS NULL \
     OR representative_face_id NOT IN (SELECT id FROM faces WHERE person_id = persons.id);\n";

/// An `f32` as the `f64` of its shortest decimal form, which is what the earlier SQL text stored
/// (`0.9f32` becomes `0.9`, not `0.899999976…`), so rows stay as they were.
fn real(v: f32) -> f64 {
    v.to_string().parse().unwrap_or(f64::NAN)
}

/// Little-endian bytes of an embedding, stored as a BLOB.
fn embedding_blob(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Embedding from a BLOB of little-endian `f32`; `None` if its length is not a multiple of 4.
fn embedding_from_blob(bytes: &[u8]) -> Option<Vec<f32>> {
    let (chunks, rest) = bytes.as_chunks::<4>();
    rest.is_empty()
        .then(|| chunks.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

/// Writes `doc` into the tables (insert or replace, per field with content) with bound parameters.
/// Same statements in the same order as the earlier SQL script; missing values are stored as empty
/// text or `0` as before, except `faces.embedding` and `faces.person_id` (`NULL`).
fn write_document(tx: &Transaction, doc: &UnifiedDocument) -> rusqlite::Result<()> {
    let id = doc.id.as_str();
    let privacy = doc.privacy.as_ref();
    tx.prepare_cached(
        "INSERT OR REPLACE INTO photos (id, file_path, filename, size_bytes, mime_type, sha256, is_redacted, redacted_file_path) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        id,
        doc.file.path,
        doc.file.filename,
        doc.file.size_bytes as i64,
        doc.file.mime_type,
        doc.file.sha256.as_deref().unwrap_or(""),
        privacy.map(|p| p.is_redacted).unwrap_or(false) as i64,
        privacy.and_then(|p| p.redacted_image_path.as_deref()).unwrap_or(""),
    ])?;

    if let Ok(full_doc_json) = serde_json::to_string(doc) {
        tx.prepare_cached(
            "INSERT OR REPLACE INTO documents_store (photo_id, doc_json) VALUES (?1, ?2)",
        )?
        .execute(params![id, full_doc_json])?;
    }

    if let Some(meta) = &doc.metadata {
        let raw_tags_json =
            serde_json::to_string(&meta.raw_tags).unwrap_or_else(|_| "{}".to_string());
        tx.prepare_cached(
            "INSERT OR REPLACE INTO metadata (photo_id, camera_make, camera_model, lens_model, iso, focal_length, f_number, exposure_time, raw_tags) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?
        .execute(params![
            id,
            meta.camera_make.as_deref().unwrap_or(""),
            meta.camera_model.as_deref().unwrap_or(""),
            meta.lens_model.as_deref().unwrap_or(""),
            meta.iso.unwrap_or(0) as i64,
            real(meta.focal_length.unwrap_or(0.0)),
            real(meta.f_number.unwrap_or(0.0)),
            meta.exposure_time.as_deref().unwrap_or(""),
            raw_tags_json,
        ])?;
    }

    if let Some(loc) = &doc.location {
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        tx.prepare_cached(
            "INSERT OR REPLACE INTO locations (photo_id, latitude, longitude, altitude, country, country_code, region, county, city, local_country, local_region, local_city, local_language, is_gps_fuzzed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?
        .execute(params![
            id,
            loc.latitude.unwrap_or(0.0),
            loc.longitude.unwrap_or(0.0),
            loc.altitude.unwrap_or(0.0),
            text(&loc.country),
            text(&loc.country_code),
            text(&loc.region),
            text(&loc.county),
            text(&loc.city),
            text(&loc.local_country),
            text(&loc.local_region),
            text(&loc.local_city),
            text(&loc.local_language),
            privacy.map(|p| p.original_gps_fuzzed).unwrap_or(false) as i64,
        ])?;
    }

    if let Some(country) = &doc.country {
        tx.prepare_cached(
            "INSERT OR REPLACE INTO countries (country_code, country_name, flag_emoji, continent, region) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![country.country_code, country.country_name, country.flag_emoji, country.continent, country.region])?;
    }

    if let Some(dup) = &doc.duplicate {
        let dup_json = serde_json::to_string(&dup.duplicates).unwrap_or_else(|_| "[]".to_string());
        tx.prepare_cached("INSERT OR REPLACE INTO duplicates (photo_id, sha256, phash, duplicate_ids) VALUES (?1, ?2, ?3, ?4)")?
            .execute(params![id, dup.sha256, dup.phash.as_deref().unwrap_or_default(), dup_json])?;
    }

    if let Some(tl) = &doc.timeline {
        tx.prepare_cached(
            "INSERT OR REPLACE INTO timelines (photo_id, taken_at, imported_at, modified_at, resolution_source) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            id,
            tl.taken_at.map(|d| d.to_rfc3339()).unwrap_or_default(),
            tl.imported_at.to_rfc3339(),
            tl.modified_at.map(|d| d.to_rfc3339()).unwrap_or_default(),
            tl.resolution_source,
        ])?;
    }

    if let Some(p) = privacy {
        let rules_json =
            serde_json::to_string(&p.applied_rules).unwrap_or_else(|_| "[]".to_string());
        tx.prepare_cached(
            "INSERT OR REPLACE INTO privacy_redactions (photo_id, is_redacted, faces_redacted_count, license_plates_redacted_count, original_gps_fuzzed, redacted_image_path, applied_rules) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?
        .execute(params![
            id,
            p.is_redacted as i64,
            p.faces_redacted_count as i64,
            p.license_plates_redacted_count as i64,
            p.original_gps_fuzzed as i64,
            p.redacted_image_path.as_deref().unwrap_or(""),
            rules_json,
        ])?;
    }

    if !doc.thumbnails.is_empty() {
        tx.execute("DELETE FROM thumbnails WHERE photo_id = ?1", [id])?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO thumbnails (photo_id, size_label, width, height, file_path, cache_key) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for thumb in &doc.thumbnails {
            insert.execute(params![
                id,
                thumb.size_label,
                thumb.width,
                thumb.height,
                thumb.path,
                thumb.cache_key
            ])?;
        }
    }

    if let Some(ai) = &doc.ai {
        tx.execute("DELETE FROM ai_tags WHERE photo_id = ?1", [id])?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO ai_tags (photo_id, label, confidence, model) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for tag in &ai.tags {
            insert.execute(params![id, tag.label, real(tag.confidence), tag.model])?;
        }
    }

    // Full-Text Search (FTS5) Synchronization
    let camera_make = doc
        .metadata
        .as_ref()
        .and_then(|m| m.camera_make.as_deref())
        .unwrap_or("");
    let camera_model = doc
        .metadata
        .as_ref()
        .and_then(|m| m.camera_model.as_deref())
        .unwrap_or("");
    let country = doc
        .location
        .as_ref()
        .and_then(|l| l.country.as_deref())
        .unwrap_or("");
    let local_country = doc
        .location
        .as_ref()
        .and_then(|l| l.local_country.as_deref())
        .unwrap_or("");
    let city = doc
        .location
        .as_ref()
        .and_then(|l| l.city.as_deref())
        .unwrap_or("");
    let local_city = doc
        .location
        .as_ref()
        .and_then(|l| l.local_city.as_deref())
        .unwrap_or("");
    let ai_tags_str = doc
        .ai
        .as_ref()
        .map(|a| {
            a.tags
                .iter()
                .map(|t| t.label.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let raw_tags_str = doc
        .metadata
        .as_ref()
        .map(|m| {
            m.raw_tags
                .values()
                .map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let description = doc
        .ai
        .as_ref()
        .map(|a| a.description.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| doc.custom.get("description").and_then(|v| v.as_str()))
        .unwrap_or("");
    let ocr_text_str = doc
        .ocr
        .as_ref()
        .map(|o| o.combined_text.as_str())
        .unwrap_or("");

    tx.execute("DELETE FROM photos_fts WHERE photo_id = ?1", [id])?;
    tx.prepare_cached(
        "INSERT INTO photos_fts (photo_id, filename, camera_make, camera_model, country, local_country, city, local_city, ai_tags, description, raw_tags, ocr_text) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
        id,
        doc.file.filename,
        camera_make,
        camera_model,
        country,
        local_country,
        city,
        local_city,
        ai_tags_str,
        description,
        raw_tags_str,
        ocr_text_str,
    ])?;

    // Dense vector embedding as SQLite BLOB if present
    if let Some(ai) = &doc.ai {
        if let Some(emb) = &ai.embedding {
            let model = ai
                .tags
                .first()
                .map(|t| t.model.as_str())
                .unwrap_or("unknown");
            tx.prepare_cached("INSERT OR REPLACE INTO photo_embeddings (photo_id, embedding, model) VALUES (?1, ?2, ?3)")?
                .execute(params![id, embedding_blob(emb), model])?;
        }
    }

    if let Some(w) = &doc.weather {
        tx.prepare_cached(
            "INSERT OR REPLACE INTO weather (photo_id, temperature, condition, wmo_code, icon_emoji, humidity_percent, precipitation_mm, is_day) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            id,
            real(w.temperature.unwrap_or(0.0)),
            w.condition,
            w.wmo_code,
            w.icon_emoji,
            w.humidity_percent.unwrap_or(0),
            real(w.precipitation_mm.unwrap_or(0.0)),
            w.is_day.unwrap_or(false) as i64,
        ])?;
    }

    if let Some(ocr) = &doc.ocr {
        tx.prepare_cached("INSERT OR REPLACE INTO ocr_texts (photo_id, combined_text, primary_language) VALUES (?1, ?2, ?3)")?
            .execute(params![id, ocr.combined_text, ocr.primary_language.as_deref().unwrap_or("")])?;
        tx.execute("DELETE FROM ocr_regions WHERE photo_id = ?1", [id])?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO ocr_regions (photo_id, text, confidence, bbox_x, bbox_y, bbox_w, bbox_h) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for reg in &ocr.regions {
            insert.execute(params![
                id,
                reg.text,
                real(reg.confidence),
                real(reg.bbox.x),
                real(reg.bbox.y),
                real(reg.bbox.width),
                real(reg.bbox.height),
            ])?;
        }
    }

    if let Some(faces_info) = &doc.faces {
        // Detector face IDs are only unique per photo; the row key adds the photo id (#24).
        tx.execute("DELETE FROM faces WHERE photo_id = ?1", [id])?;
        for face in &faces_info.faces {
            let row_id = face_row_id(id, &face.id);
            if let Some(person) = face.person_id.as_deref() {
                tx.prepare_cached("INSERT OR IGNORE INTO persons (id, name, representative_face_id) VALUES (?1, ?2, ?3)")?
                    .execute(params![person, person, row_id])?;
            }
            tx.prepare_cached(
                "INSERT OR REPLACE INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h, confidence, embedding, person_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?
            .execute(params![
                row_id,
                id,
                real(face.bbox.x),
                real(face.bbox.y),
                real(face.bbox.width),
                real(face.bbox.height),
                real(face.confidence),
                face.embedding.as_deref().map(embedding_blob),
                face.person_id.as_deref(),
            ])?;
        }
        tx.execute_batch(PERSONS_FIXUP_SQL)?;
    }

    Ok(())
}

impl Storage {
    pub fn get_document(&self, id: &str) -> Option<UnifiedDocument> {
        // Reload from disk if not yet in memory
        let has_in_memory = { self.photos.lock().unwrap().contains_key(id) };
        if !has_in_memory {
            self.load_existing_from_disk();
        }

        let photos = self.photos.lock().unwrap();
        let file = photos.get(id)?.clone();
        drop(photos);

        let metadata = self.metadata.lock().unwrap().get(id).cloned();
        let location = self.locations.lock().unwrap().get(id).cloned();
        let thumbnails = self
            .thumbnails
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .unwrap_or_default();
        let ai = self.ai_tags.lock().unwrap().get(id).cloned();
        let duplicate = self.duplicates.lock().unwrap().get(id).cloned();
        let timeline = self.timelines.lock().unwrap().get(id).cloned();
        let weather = self.weather.lock().unwrap().get(id).cloned();
        let ocr = self.ocr.lock().unwrap().get(id).cloned();
        let faces = self.faces.lock().unwrap().get(id).cloned();
        let privacy = self.privacy.lock().unwrap().get(id).cloned();

        let country = if let Some(loc) = &location {
            if let Some(code) = &loc.country_code {
                self.countries.lock().unwrap().get(code).cloned()
            } else {
                None
            }
        } else {
            None
        };

        Some(UnifiedDocument {
            id: id.to_string(),
            file,
            // Not stored in `media.db` (PRD image-convert, non-goals).
            working_image: None,
            metadata,
            location,
            country,
            thumbnails,
            ai,
            duplicate,
            timeline,
            weather,
            ocr,
            faces,
            privacy,
            custom: HashMap::new(),
        })
    }

    /// Returns a list of all documents currently stored in memory or on disk.
    pub fn list_documents(&self, page: usize, limit: usize) -> Vec<UnifiedDocument> {
        self.load_existing_from_disk();

        let ids: Vec<String> = {
            let photos = self.photos.lock().unwrap();
            let mut list: Vec<String> = photos.keys().cloned().collect();
            list.sort();
            list
        };

        let start = page.saturating_sub(1) * limit;
        if start >= ids.len() {
            return Vec::new();
        }

        ids.into_iter()
            .skip(start)
            .take(limit)
            .filter_map(|id| self.get_document(&id))
            .collect()
    }

    /// Checks if a file with the given SHA-256 hash has already been stored.
    pub fn has_sha256(&self, sha256_hash: &str) -> bool {
        self.document_id_for_sha256(sha256_hash).is_some()
    }

    /// ID of the stored document whose file has the given SHA-256 hash, if any. A database error is
    /// logged and gives `None`.
    pub fn document_id_for_sha256(&self, sha256_hash: &str) -> Option<String> {
        if sha256_hash.is_empty() {
            return None;
        }

        // Check in-memory photos cache first
        {
            let photos = self.photos.lock().unwrap();
            if let Some((id, _)) = photos
                .iter()
                .find(|(_, file)| file.sha256.as_deref() == Some(sha256_hash))
            {
                return Some(id.clone());
            }
        }

        if !Path::new(&self.db_path).exists() {
            return None;
        }
        let lookup = || -> rusqlite::Result<Option<String>> {
            self.open(Access::Read)?
                .query_row(
                    "SELECT id FROM photos WHERE sha256 = ?1 LIMIT 1",
                    [sha256_hash],
                    |row| row.get(0),
                )
                .optional()
        };
        lookup().unwrap_or_else(|e| {
            tracing::warn!(db = %self.db_path, error = %e, "SHA-256 lookup failed");
            None
        })
    }

    /// Queries the FTS5 full-text search index and returns ranked results. The query is an FTS5
    /// expression; an invalid one is an error.
    pub fn search(&self, query: &str) -> anyhow::Result<Vec<SearchResult>> {
        let run = || -> rusqlite::Result<Vec<SearchResult>> {
            let conn = self.open(Access::Read)?;
            let mut stmt = conn.prepare(
                "SELECT photo_id, filename, bm25(photos_fts) AS rank FROM photos_fts WHERE photos_fts MATCH ?1 ORDER BY rank LIMIT 50",
            )?;
            let rows = stmt.query_map([query], |row| {
                Ok(SearchResult {
                    photo_id: row.get(0)?,
                    filename: row.get(1)?,
                    rank: row.get(2)?,
                })
            })?;
            rows.collect()
        };
        run().map_err(|e| anyhow::anyhow!("FTS5 search failed: {}", e))
    }

    /// Retrieves the raw float embedding vector for a given photo. A database error is logged and
    /// gives `None`.
    pub fn get_embedding(&self, photo_id: &str) -> Option<Vec<f32>> {
        if !Path::new(&self.db_path).exists() {
            return None;
        }
        let lookup = || -> rusqlite::Result<Option<Vec<u8>>> {
            self.open(Access::Read)?
                .query_row(
                    "SELECT embedding FROM photo_embeddings WHERE photo_id = ?1",
                    [photo_id],
                    |row| row.get(0),
                )
                .optional()
        };
        match lookup() {
            Ok(blob) => blob.as_deref().and_then(embedding_from_blob),
            Err(e) => {
                tracing::warn!(db = %self.db_path, photo_id, error = %e, "embedding lookup failed");
                None
            }
        }
    }

    /// Finds top-K similar photos using Cosine Similarity over stored embeddings.
    pub fn find_similar(
        &self,
        target_id: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<SimilarityResult>> {
        let target_emb = self
            .get_embedding(target_id)
            .ok_or_else(|| anyhow::anyhow!("Embedding not found for photo_id: {}", target_id))?;

        let load = || -> rusqlite::Result<Vec<(String, Vec<u8>)>> {
            let conn = self.open(Access::Read)?;
            let mut stmt = conn
                .prepare("SELECT photo_id, embedding FROM photo_embeddings WHERE photo_id != ?1")?;
            let rows = stmt.query_map([target_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        };
        let rows = load().map_err(|e| anyhow::anyhow!("Failed to query embeddings: {}", e))?;

        let mut candidates: Vec<SimilarityResult> = rows
            .into_iter()
            .filter_map(|(photo_id, blob)| {
                embedding_from_blob(&blob).map(|emb| SimilarityResult {
                    photo_id,
                    score: cosine_similarity(&target_emb, &emb),
                })
            })
            .collect();

        candidates.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates.truncate(limit);

        Ok(candidates)
    }
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a > 0.0 && norm_b > 0.0 {
        dot / (norm_a * norm_b)
    } else {
        0.0
    }
}

/// Row key of a face in the `faces` table. Detector face IDs are only unique per photo (#24).
pub fn face_row_id(photo_id: &str, face_id: &str) -> String {
    format!("{}/{}", photo_id, face_id)
}
