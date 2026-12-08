//! `flagme-host reprocess`: runs already ingested photos through the whole pipeline again with the
//! current configuration and replaces their stored documents (ADR 0014, issue #89).

use crate::pipeline::Pipeline;
use crate::storage::Storage;
use crate::sync::{into_inner_unpoisoned, lock_unpoisoned};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use wasm_geo_models::{FileInfo, UnifiedDocument};

/// Valid range of `--workers`.
pub const WORKERS_RANGE: std::ops::RangeInclusive<usize> = 1..=64;

/// Which photos to reprocess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    All,
    Ids(Vec<String>),
}

/// Options of one `reprocess` run.
#[derive(Debug, Clone)]
pub struct ReprocessConfig {
    pub selection: Selection,
    pub workers: usize,
    pub dry_run: bool,
}

/// Result for one photo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReprocessOutcome {
    Processed,
    /// Left unchanged; the reason says why (missing original, changed file, unknown id …).
    Skipped(String),
    /// A pipeline stage or the database update failed; the stored state is unchanged.
    Failed(String),
    /// `--dry-run`: the photo would be processed.
    WouldProcess,
}

/// Counts of one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReprocessReport {
    pub total: usize,
    pub processed: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// Original bytes of a stored photo if it can be reprocessed, otherwise the reason to skip it.
fn readable_original(file: &FileInfo) -> Result<(Vec<u8>, String), String> {
    let bytes = match std::fs::read(&file.path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("original not found at {}", file.path))
        }
        Err(e) => return Err(format!("original not readable at {}: {}", file.path, e)),
    };
    if bytes.is_empty() {
        return Err(format!("original is empty at {}", file.path));
    }
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    if let Some(stored) = file.sha256.as_deref().filter(|s| !s.is_empty()) {
        if stored != sha256 {
            return Err(format!(
                "original at {} has changed (SHA-256 differs)",
                file.path
            ));
        }
    }
    Ok((bytes, sha256))
}

/// Reprocesses one stored photo: whole pipeline from the original, then replace the stored
/// document in one transaction and delete display files no stored document references any more.
pub fn reprocess_one(
    pipeline: &Pipeline,
    storage: &Storage,
    id: &str,
    dry_run: bool,
) -> ReprocessOutcome {
    let Some(old) = storage.get_document(id) else {
        return ReprocessOutcome::Skipped("unknown id".to_string());
    };
    let (bytes, sha256) = match readable_original(&old.file) {
        Ok(v) => v,
        Err(reason) => return ReprocessOutcome::Skipped(reason),
    };
    if dry_run {
        return ReprocessOutcome::WouldProcess;
    }

    let doc = UnifiedDocument::new(
        old.id.clone(),
        FileInfo {
            path: old.file.path.clone(),
            filename: old.file.filename.clone(),
            size_bytes: bytes.len() as u64,
            mime_type: old.file.mime_type.clone(),
            sha256: Some(sha256),
        },
    );
    let new = match pipeline.run(doc) {
        Ok(d) => d,
        Err(e) => return ReprocessOutcome::Failed(e.to_string()),
    };
    if let Err(e) = storage.replace_document(&new) {
        return ReprocessOutcome::Failed(e.to_string());
    }

    let referenced = storage.referenced_files();
    let old_files = old.thumbnails.iter().map(|t| t.path.clone()).chain(
        old.privacy
            .as_ref()
            .and_then(|p| p.redacted_image_path.clone()),
    );
    for path in old_files {
        if !referenced.contains(&path) {
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    tracing::info!(path = %path, "Removed display file no document references")
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::warn!(path = %path, error = %e, "Could not remove unreferenced display file")
                }
            }
        }
    }
    ReprocessOutcome::Processed
}

/// Output line for one photo.
fn outcome_line(id: &str, name: &str, outcome: &ReprocessOutcome, dry_run: bool) -> String {
    match (outcome, dry_run) {
        (ReprocessOutcome::Processed, _) => format!("[reprocess] Processed '{}' ({})", name, id),
        (ReprocessOutcome::WouldProcess, _) => {
            format!("[reprocess] Would process '{}' ({})", name, id)
        }
        (ReprocessOutcome::Skipped(r), false) => {
            format!("[reprocess] Skipped '{}' ({}): {}", name, id, r)
        }
        (ReprocessOutcome::Skipped(r), true) => {
            format!("[reprocess] Would skip '{}' ({}): {}", name, id, r)
        }
        (ReprocessOutcome::Failed(e), _) => {
            format!("[reprocess] Failed '{}' ({}): {}", name, id, e)
        }
    }
}

/// Runs `reprocess` for the selected photos with `config.workers` threads, prints one line per
/// photo and the summary on stdout, and returns the counts.
pub fn run(
    pipeline: Arc<Pipeline>,
    storage: Arc<Storage>,
    config: &ReprocessConfig,
) -> ReprocessReport {
    let ids = match &config.selection {
        Selection::All => storage.document_ids(),
        Selection::Ids(ids) => ids.clone(),
    };
    let report = Mutex::new(ReprocessReport {
        total: ids.len(),
        ..Default::default()
    });
    let next = AtomicUsize::new(0);
    let workers = config
        .workers
        .clamp(*WORKERS_RANGE.start(), *WORKERS_RANGE.end())
        .min(ids.len().max(1));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(id) = ids.get(i) else { break };
                let name = storage
                    .get_document(id)
                    .map(|d| d.file.filename)
                    .unwrap_or_else(|| "-".to_string());
                let outcome = reprocess_one(&pipeline, &storage, id, config.dry_run);
                println!("{}", outcome_line(id, &name, &outcome, config.dry_run));
                let mut r = lock_unpoisoned(&report);
                match outcome {
                    ReprocessOutcome::Processed | ReprocessOutcome::WouldProcess => {
                        r.processed += 1
                    }
                    ReprocessOutcome::Skipped(_) => r.skipped += 1,
                    ReprocessOutcome::Failed(_) => r.failed += 1,
                }
            });
        }
    });

    let r = into_inner_unpoisoned(report);
    if config.dry_run {
        println!(
            "[reprocess] {} photos: {} would be processed, {} would be skipped (dry run, nothing changed)",
            r.total, r.processed, r.skipped
        );
    } else {
        println!(
            "[reprocess] {} photos: {} processed, {} skipped, {} failed",
            r.total, r.processed, r.skipped, r.failed
        );
    }
    r
}
