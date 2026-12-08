pub use serde;
pub use serde_json;
pub use wasm_geo_models::*;

pub mod component;
pub mod settings;
pub use settings::{PluginSettings, SettingsCache, SettingsReader};

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Path of the image a pixel-processing plugin reads (ADR 0011): the working image written by
/// `image-convert` if set, otherwise the original file.
pub fn pixel_source(doc: &UnifiedDocument) -> &str {
    doc.working_image
        .as_ref()
        .map_or(doc.file.path.as_str(), |w| w.path.as_str())
}

/// Image a plugin may use for images that are shown, e.g. thumbnails (ADR 0012, ADR 0015):
/// `None` if face or plate redaction was required but failed (fail closed), the redacted image if
/// faces or plates were redacted, otherwise the working image ([`pixel_source`]).
pub fn display_source(doc: &UnifiedDocument) -> Option<&str> {
    let Some(privacy) = doc.privacy.as_ref() else {
        return Some(pixel_source(doc));
    };
    if privacy.face_redaction == Some(FaceRedaction::Failed)
        || privacy.plate_redaction == Some(PlateRedaction::Failed)
    {
        return None;
    }
    if privacy.face_redaction == Some(FaceRedaction::Applied)
        || privacy.plate_redaction == Some(PlateRedaction::Applied)
    {
        // Redacted but no image recorded: show nothing rather than the unredacted one.
        return privacy.redacted_image_path.as_deref();
    }
    Some(pixel_source(doc))
}

#[derive(Debug)]
pub enum PluginError {
    Serialization(serde_json::Error),
    CapabilityDenied(String),
    Io(String),
    ProcessingFailed(String),
    Config(String),
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Serialization(e) => write!(f, "Serialization error: {}", e),
            Self::CapabilityDenied(s) => write!(f, "Capability not granted: {}", s),
            Self::Io(s) => write!(f, "IO error: {}", s),
            Self::ProcessingFailed(s) => write!(f, "Processing failure: {}", s),
            Self::Config(s) => write!(f, "Configuration error: {}", s),
        }
    }
}

impl std::error::Error for PluginError {}

impl From<serde_json::Error> for PluginError {
    fn from(e: serde_json::Error) -> Self {
        Self::Serialization(e)
    }
}

pub type PluginResult<T> = Result<T, PluginError>;

/// Host capability abstraction granted to plugins.
pub trait HostCapabilities: Send + Sync {
    fn fs_read(&self, path: &str) -> PluginResult<Vec<u8>>;
    fn fs_write(&self, path: &str, data: &[u8]) -> PluginResult<()> {
        let _ = (path, data);
        Err(PluginError::CapabilityDenied("filesystem".to_string()))
    }
    /// Last modification time of `path` as Unix seconds (capability `filesystem`).
    fn fs_modified(&self, path: &str) -> PluginResult<u64> {
        let _ = path;
        Err(PluginError::CapabilityDenied("filesystem".to_string()))
    }
    fn http_get(&self, url: &str) -> PluginResult<String>;
    fn kv_get(&self, key: &str) -> PluginResult<Option<String>>;
    fn kv_set(&self, key: &str, value: &str) -> PluginResult<()>;
    fn secret_get(&self, name: &str) -> PluginResult<Option<String>>;
    fn log(&self, level: &str, message: &str);
}

/// Execution context provided to every plugin execution.
pub struct PluginContext {
    pub capabilities: Arc<dyn HostCapabilities>,
    pub settings: HashMap<String, String>,
}

impl PluginContext {
    pub fn new(capabilities: Arc<dyn HostCapabilities>) -> Self {
        Self {
            capabilities,
            settings: HashMap::new(),
        }
    }

    pub fn with_settings(
        capabilities: Arc<dyn HostCapabilities>,
        settings: HashMap<String, String>,
    ) -> Self {
        Self {
            capabilities,
            settings,
        }
    }
}

/// Trait implemented by every WASM Geo Host plugin.
pub trait Plugin: Send + Sync {
    fn name(&self) -> &'static str;
    fn version(&self) -> &'static str;
    fn process(&self, doc: UnifiedDocument, ctx: &PluginContext) -> PluginResult<UnifiedDocument>;
}

/// Modification time of a file as Unix seconds; used by capability implementations only.
pub fn modified_unix_seconds(path: &Path) -> PluginResult<u64> {
    let modified = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map_err(|e| {
            PluginError::Io(format!("fs_modified failed for {}: {}", path.display(), e))
        })?;
    modified
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|e| PluginError::Io(e.to_string()))
}

/// Standalone / test capabilities that allow reading existing local files when present.
pub struct NoopCapabilities;

impl HostCapabilities for NoopCapabilities {
    fn fs_read(&self, path: &str) -> PluginResult<Vec<u8>> {
        if path.contains("..") {
            return Err(PluginError::Io("Path traversal forbidden".to_string()));
        }
        let p = Path::new(path);
        if p.exists() && p.is_file() {
            std::fs::read(p).map_err(|e| PluginError::Io(e.to_string()))
        } else {
            Err(PluginError::CapabilityDenied("fs".to_string()))
        }
    }
    fn fs_write(&self, path: &str, data: &[u8]) -> PluginResult<()> {
        if path.contains("..") {
            return Err(PluginError::Io("Path traversal forbidden".to_string()));
        }
        let p = Path::new(path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        std::fs::write(p, data).map_err(|e| PluginError::Io(e.to_string()))
    }
    fn fs_modified(&self, path: &str) -> PluginResult<u64> {
        if path.contains("..") {
            return Err(PluginError::Io("Path traversal forbidden".to_string()));
        }
        modified_unix_seconds(Path::new(path))
    }
    fn http_get(&self, _url: &str) -> PluginResult<String> {
        Err(PluginError::CapabilityDenied("http".to_string()))
    }
    fn kv_get(&self, _key: &str) -> PluginResult<Option<String>> {
        Ok(None)
    }
    fn kv_set(&self, _key: &str, _value: &str) -> PluginResult<()> {
        Ok(())
    }
    fn secret_get(&self, _name: &str) -> PluginResult<Option<String>> {
        Ok(None)
    }
    fn log(&self, level: &str, message: &str) {
        match level {
            "error" => tracing::error!("{}", message),
            "warn" => tracing::warn!("{}", message),
            "info" => tracing::info!("{}", message),
            _ => tracing::debug!("{}", message),
        }
    }
}
