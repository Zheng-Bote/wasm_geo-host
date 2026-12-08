use crate::storage::Storage;
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use wasm_geo_models::UnifiedDocument;

#[derive(RustEmbed)]
#[folder = "ui/"]
pub struct WebAssets;

#[derive(Clone)]
pub struct ServerState {
    pub storage: Arc<Storage>,
}

#[derive(Debug, Deserialize)]
pub struct PaginationParams {
    pub page: Option<usize>,
    pub limit: Option<usize>,
    pub country: Option<String>,
    pub tag: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SearchParams {
    pub q: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GeoJsonFeatureCollection {
    pub r#type: &'static str,
    pub features: Vec<GeoJsonFeature>,
}

#[derive(Debug, Serialize)]
pub struct GeoJsonFeature {
    pub r#type: &'static str,
    pub geometry: GeoJsonGeometry,
    pub properties: serde_json::Value,
}

#[derive(Debug, Serialize)]
pub struct GeoJsonGeometry {
    pub r#type: &'static str,
    pub coordinates: [f64; 2], // [lng, lat]
}

/// Builds the Axum router for the embedded web server and REST/GeoJSON API.
pub fn build_router(state: ServerState) -> Router {
    Router::new()
        .route("/api/photos", get(get_photos))
        .route("/api/photos/:id", get(get_photo_detail))
        .route("/api/photos/:id/thumbnail/:size", get(get_photo_thumbnail))
        .route("/api/map/markers", get(get_map_markers))
        .route("/api/search", get(search_photos))
        .fallback(static_handler)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

/// GET /api/photos: Paginated list of UnifiedDocuments with optional country & tag filtering.
async fn get_photos(
    State(state): State<ServerState>,
    Query(params): Query<PaginationParams>,
) -> Json<Vec<UnifiedDocument>> {
    let page = params.page.unwrap_or(1);
    let limit = params.limit.unwrap_or(50);

    if params.country.is_none() && params.tag.is_none() {
        let docs = state.storage.list_documents(page, limit);
        return Json(docs);
    }

    let all_docs = state.storage.list_documents(1, 10_000);
    let filtered: Vec<UnifiedDocument> = all_docs
        .into_iter()
        .filter(|doc| {
            if let Some(ref c_filter) = params.country {
                let cf = c_filter.trim().to_lowercase();
                if !cf.is_empty() {
                    let match_loc = doc
                        .location
                        .as_ref()
                        .map(|l| {
                            l.country_code
                                .as_deref()
                                .map(|c| c.to_lowercase() == cf)
                                .unwrap_or(false)
                                || l.country
                                    .as_deref()
                                    .map(|c| c.to_lowercase().contains(&cf))
                                    .unwrap_or(false)
                        })
                        .unwrap_or(false);
                    if !match_loc {
                        return false;
                    }
                }
            }
            if let Some(ref t_filter) = params.tag {
                let tf = t_filter.trim().to_lowercase();
                if !tf.is_empty() {
                    let match_tag = doc
                        .ai
                        .as_ref()
                        .map(|a| a.tags.iter().any(|t| t.label.to_lowercase().contains(&tf)))
                        .unwrap_or(false);
                    if !match_tag {
                        return false;
                    }
                }
            }
            true
        })
        .skip(page.saturating_sub(1) * limit)
        .take(limit)
        .collect();

    Json(filtered)
}

/// GET /api/photos/:id: Single UnifiedDocument by ID.
async fn get_photo_detail(
    State(state): State<ServerState>,
    Path(id): Path<String>,
) -> Result<Json<UnifiedDocument>, StatusCode> {
    state
        .storage
        .get_document(&id)
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

/// MIME type of a thumbnail file from its extension.
fn thumbnail_content_type(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".avif") {
        "image/avif"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "application/octet-stream"
    }
}

/// Cache policy of thumbnails: the browser may store them but must revalidate (ADR 0013).
const THUMBNAIL_CACHE_CONTROL: &str = "private, no-cache";

/// Strong ETag from the content: the first 32 hex digits of the SHA-256 of the bytes (ADR 0013).
fn content_etag(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let digest = Sha256::digest(bytes);
    let mut etag = String::with_capacity(34);
    etag.push('"');
    for b in &digest[..16] {
        let _ = write!(etag, "{:02x}", b);
    }
    etag.push('"');
    etag
}

/// True if an `If-None-Match` value matches `etag`: `*`, or a comma-separated list containing it,
/// compared weakly (a `W/` prefix is ignored), as RFC 9110 requires for `If-None-Match`.
fn if_none_match_matches(value: &str, etag: &str) -> bool {
    value.split(',').map(str::trim).any(|candidate| {
        candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
    })
}

/// GET /api/photos/:id/thumbnail/:size: Serves a thumbnail file; `404` if there is none (ADR 0012).
/// Content ETag, `Cache-Control: private, no-cache` and `304` on a matching `If-None-Match` (ADR 0013).
async fn get_photo_thumbnail(
    State(state): State<ServerState>,
    Path((id, size)): Path<(String, String)>,
    request_headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let doc = state
        .storage
        .get_document(&id)
        .ok_or(StatusCode::NOT_FOUND)?;

    let thumb = doc
        .thumbnails
        .iter()
        .find(|t| t.size_label.eq_ignore_ascii_case(&size))
        .or_else(|| doc.thumbnails.first())
        .ok_or(StatusCode::NOT_FOUND)?;
    // Only derived thumbnail files are served, never the original or a placeholder (ADR 0012).
    let bytes = std::fs::read(&thumb.path).map_err(|_| StatusCode::NOT_FOUND)?;
    let content_type = thumbnail_content_type(&thumb.path);

    let etag = content_etag(&bytes);

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(THUMBNAIL_CACHE_CONTROL),
    );
    if let Ok(val) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, val);
    }

    let not_modified = request_headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| if_none_match_matches(v, &etag));
    if not_modified {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }

    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    Ok((headers, bytes).into_response())
}

/// GET /api/map/markers: Standard GeoJSON FeatureCollection of all photos with coordinates.
async fn get_map_markers(State(state): State<ServerState>) -> Json<GeoJsonFeatureCollection> {
    let all_docs = state.storage.list_documents(1, 10_000);
    let mut features = Vec::new();

    for doc in all_docs {
        if let Some(loc) = &doc.location {
            if let (Some(lat), Some(lng)) = (loc.latitude, loc.longitude) {
                let country_name = loc.country.clone().unwrap_or_default();
                let city_name = loc.city.clone().unwrap_or_default();
                let flag = doc
                    .country
                    .as_ref()
                    .map(|c| c.flag_emoji.clone())
                    .unwrap_or_default();
                let weather_str = doc
                    .weather
                    .as_ref()
                    .map(|w| {
                        format!(
                            "{} {} ({:.1}°C)",
                            w.icon_emoji,
                            w.condition,
                            w.temperature.unwrap_or(0.0)
                        )
                    })
                    .unwrap_or_default();

                let feature = GeoJsonFeature {
                    r#type: "Feature",
                    geometry: GeoJsonGeometry {
                        r#type: "Point",
                        coordinates: [lng, lat],
                    },
                    properties: serde_json::json!({
                        "id": doc.id,
                        "filename": doc.file.filename,
                        "city": city_name,
                        "country": country_name,
                        "flag": flag,
                        "weather": weather_str,
                        "thumbnail_url": format!("/api/photos/{}/thumbnail/small", doc.id)
                    }),
                };
                features.push(feature);
            }
        }
    }

    Json(GeoJsonFeatureCollection {
        r#type: "FeatureCollection",
        features,
    })
}

/// GET /api/search?q=:query: Full-text search via FTS5.
async fn search_photos(
    State(state): State<ServerState>,
    Query(params): Query<SearchParams>,
) -> Result<Json<Vec<crate::storage::SearchResult>>, StatusCode> {
    let query = params.q.unwrap_or_default();
    if query.trim().is_empty() {
        return Ok(Json(Vec::new()));
    }

    match state.storage.search(&query) {
        Ok(results) => Ok(Json(results)),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// Fallback handler serving embedded SPA assets.
async fn static_handler(uri: axum::http::Uri) -> impl IntoResponse {
    let mut path = uri.path().trim_start_matches('/').to_string();
    if path.is_empty() {
        path = "index.html".to_string();
    }

    match WebAssets::get(&path) {
        Some(content) => {
            let mime = if path.ends_with(".html") {
                "text/html; charset=utf-8"
            } else if path.ends_with(".js") {
                "application/javascript"
            } else if path.ends_with(".css") {
                "text/css"
            } else if path.ends_with(".png") {
                "image/png"
            } else if path.ends_with(".jpg") || path.ends_with(".jpeg") {
                "image/jpeg"
            } else {
                "application/octet-stream"
            };
            ([(header::CONTENT_TYPE, mime)], content.data).into_response()
        }
        None => {
            if let Some(index) = WebAssets::get("index.html") {
                (
                    [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    index.data,
                )
                    .into_response()
            } else {
                (StatusCode::NOT_FOUND, "404 Not Found").into_response()
            }
        }
    }
}

/// Runs the embedded Axum web server on the given address.
pub async fn run_server(addr: SocketAddr, storage: Arc<Storage>) -> anyhow::Result<()> {
    let state = ServerState { storage };
    let router = build_router(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(address = %addr, "Embedded web server listening");
    axum::serve(listener, router).await?;
    Ok(())
}
