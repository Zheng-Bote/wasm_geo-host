pub mod capabilities;
pub mod component;
pub mod config;
pub mod kv;
pub mod pipeline;
pub mod reprocess;
pub mod runtime;
pub mod server;
pub mod storage;
pub mod sync;
pub mod watcher;

pub use capabilities::CapabilityManager;
pub use config::AppConfig;
pub use kv::{KvScope, KvStore};
pub use pipeline::Pipeline;
pub use reprocess::{ReprocessConfig, ReprocessOutcome, ReprocessReport, Selection};
pub use runtime::PluginRuntime;
pub use server::{build_router, run_server, ServerState};
pub use storage::Storage;
pub use watcher::{
    process_single_file, DirectoryWatcher, IngestOutcome, MediaOrganizer, WatchReport,
    WatcherConfig,
};
