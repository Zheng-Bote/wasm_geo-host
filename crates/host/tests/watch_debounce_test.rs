//! `watch` waits until a file is completely written before processing it (issue #84).

mod common;

use flagme_host::AppConfig;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Test directory with `inbox/` and a config (pipeline `metadata`, `timeline`; database outside the
/// inbox). `extra` is appended to the YAML.
fn setup(tag: &str, extra: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = common::temp_dir(tag);
    let inbox = dir.join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let config = dir.join("config.yaml");
    std::fs::write(
        &config,
        format!(
            "database_path: \"{}\"\nplugin_dir: \"{}\"\ncomponent_cache: false\npipeline:\n  - metadata\n  - timeline\n{}",
            dir.join("media.db").display(),
            common::components_dir().display(),
            extra
        ),
    )
    .unwrap();
    (dir, inbox, config)
}

fn start(dir: &Path, inbox: &Path, config: &Path, extra: &[&str]) -> common::WatchDaemon {
    let mut args = vec![
        "watch",
        inbox.to_str().unwrap(),
        "--config",
        config.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let mut daemon = common::WatchDaemon::start(dir, &args);
    daemon.wait_for(|l| l.starts_with("[watcher] Initial scan of"));
    daemon
}

fn photo_count(dir: &Path) -> i64 {
    // The database does not exist until the first file is saved.
    if !dir.join("media.db").exists() {
        return 0;
    }
    common::sql(&dir.join("media.db"), "SELECT count(*) FROM photos;")
        .parse()
        .unwrap_or(0)
}

fn apollo() -> Vec<u8> {
    std::fs::read(common::repo_root().join("crates/host/tests/fixtures/faces/apollo11.jpg"))
        .unwrap()
}

/// Writes `data` in 64 KiB chunks with `pause` between them, like a copy in progress.
fn write_slowly(path: &Path, data: &[u8], pause: Duration) {
    let mut f = std::fs::File::create(path).unwrap();
    for chunk in data.chunks(64 * 1024) {
        f.write_all(chunk).unwrap();
        f.flush().unwrap();
        std::thread::sleep(pause);
    }
}

// watch-debounce AC-1: a file written in chunks with pauses shorter than the settle time gives exactly one Processed line whose id matches the SHA-256 of the complete file; exactly one document is stored
// watch-debounce AC-2: no Skipped line appears for the events of the same copy
#[test]
fn test_ac1_slow_write_processed_once_with_full_sha() {
    let (dir, inbox, config) = setup("wd_ac1", "");
    let mut daemon = start(&dir, &inbox, &config, &["--settle-ms", "500"]);
    let data = apollo();
    let sha12 = format!("{:x}", Sha256::digest(&data))[..12].to_string();
    write_slowly(&inbox.join("slow.jpg"), &data, Duration::from_millis(150));

    let line = daemon.wait_for(|l| l.contains("'slow.jpg'"));
    assert_eq!(
        line,
        format!(
            "[watcher] Processed 'slow.jpg' -> id=doc_{} (no-gps)",
            sha12
        )
    );
    let later = daemon.collect_for(Duration::from_secs(3));
    assert!(!later.iter().any(|l| l.contains("slow.jpg")), "{:?}", later);
    assert_eq!(
        daemon
            .seen
            .iter()
            .filter(|l| l.contains("slow.jpg"))
            .count(),
        1,
        "{:?}",
        daemon.seen
    );
    assert_eq!(photo_count(&dir), 1);
    drop(daemon);
    let _ = std::fs::remove_dir_all(&dir);
}

// watch-debounce AC-3: a file deleted before it settles and a file that stays empty give no line and nothing in the database
#[test]
fn test_ac3_deleted_and_empty_files_produce_nothing() {
    let (dir, inbox, config) = setup("wd_ac3", "");
    let mut daemon = start(&dir, &inbox, &config, &["--settle-ms", "500"]);
    std::fs::write(inbox.join("temp.jpg"), common::plain_jpeg(20, 20)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    std::fs::remove_file(inbox.join("temp.jpg")).unwrap();
    std::fs::File::create(inbox.join("empty.jpg")).unwrap();

    let lines = daemon.collect_for(Duration::from_secs(3));
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("temp.jpg") || l.contains("empty.jpg")),
        "{:?}",
        lines
    );
    assert_eq!(photo_count(&dir), 0);
    drop(daemon);
    let _ = std::fs::remove_dir_all(&dir);
}

// watch-debounce AC-4: --settle-ms is in the usage line; out-of-range or unreadable values exit non-zero with a message; README and deployment guide name the default of 2000 ms, watch.settle_ms and the precedence of the command line
#[test]
fn test_ac4_settle_option_and_docs() {
    let (dir, inbox, config) = setup("wd_ac4", "");
    let host = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_flagme-host"))
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    let usage = host(&["watch"]);
    assert!(String::from_utf8_lossy(&usage.stderr).contains("[--settle-ms <MS>]"));
    for bad in ["50", "abc", "600001"] {
        let out = host(&[
            "watch",
            inbox.to_str().unwrap(),
            "--config",
            config.to_str().unwrap(),
            "--once",
            "--settle-ms",
            bad,
        ]);
        assert_eq!(out.status.code(), Some(2), "{}", bad);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("--settle-ms must be an integer between 100 and 600000")
                && err.contains(bad),
            "{}",
            err
        );
    }
    let root = common::repo_root();
    for file in ["README.md", "docs/deployment-guide.md"] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        for needle in ["--settle-ms", "watch.settle_ms", "2000"] {
            assert!(text.contains(needle), "{} lacks {}", file, needle);
        }
        assert!(
            text.to_lowercase().contains("command line"),
            "{} lacks the precedence",
            file
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// watch-debounce AC-6: watch.settle_ms in the config sets the settle time without --settle-ms, --settle-ms wins, invalid values in the file give 2000, all profiles set it (2cores_4GB 5000, others 2000), AppConfig::default() has 2000
#[test]
fn test_ac6_settle_from_config_and_precedence() {
    // (1) From the config file: 4 s of quiet after the last write.
    let (dir, inbox, config) = setup("wd_ac6", "watch:\n  settle_ms: 4000\n");
    let mut daemon = start(&dir, &inbox, &config, &[]);
    let data = apollo();
    let (head, tail) = data.split_at(data.len() / 2);
    let path = inbox.join("two-parts.jpg");
    std::fs::write(&path, head).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(tail)
        .unwrap();
    let written = Instant::now();
    daemon.wait_for(|l| l.starts_with("[watcher] Processed 'two-parts.jpg'"));
    let waited = written.elapsed();
    assert!(
        waited >= Duration::from_millis(3800),
        "processed after {:?}, expected >= 4 s of quiet",
        waited
    );
    drop(daemon);

    // (2) The command line wins over the file.
    let mut daemon = start(&dir, &inbox, &config, &["--settle-ms", "300"]);
    std::fs::write(inbox.join("quick.jpg"), common::plain_jpeg(30, 20)).unwrap();
    let written = Instant::now();
    daemon.wait_for(|l| l.starts_with("[watcher] Processed 'quick.jpg'"));
    assert!(
        written.elapsed() < Duration::from_millis(3000),
        "{:?}",
        written.elapsed()
    );
    drop(daemon);

    // (3) Invalid values in the file fall back to the default (YAML and JSON).
    for value in ["50", "abc", "600001"] {
        let cfg = AppConfig::load_from_str(&format!("watch:\n  settle_ms: {}\n", value)).unwrap();
        assert_eq!(cfg.watch.settle_ms, 2000, "{}", value);
    }
    let mut json = AppConfig::default();
    json.watch.settle_ms = 10;
    assert_eq!(
        AppConfig::load_from_str(&serde_json::to_string(&json).unwrap())
            .unwrap()
            .watch
            .settle_ms,
        2000
    );
    assert_eq!(
        AppConfig::load_from_str("watch:\n  settle_ms: 7500\n")
            .unwrap()
            .watch
            .settle_ms,
        7500
    );

    // (4) Defaults and profiles.
    assert_eq!(AppConfig::default().watch.settle_ms, 2000);
    for name in common::PROFILES {
        let cfg = AppConfig::load_from_file(common::repo_root().join(name)).unwrap();
        let expected = if name == "config_2cores_4GB.yaml" {
            5000
        } else {
            2000
        };
        assert_eq!(cfg.watch.settle_ms, expected, "{}", name);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// watch-debounce AC-5: the initial scan and --once behave as before: existing files are processed at once (no settle time) and the summary ends in done
#[test]
fn test_ac5_initial_scan_and_once_unchanged() {
    let (dir, inbox, config) = setup("wd_ac5", "watch:\n  settle_ms: 600000\n");
    std::fs::write(inbox.join("existing.jpg"), common::plain_jpeg(40, 30)).unwrap();
    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args([
            "watch",
            inbox.to_str().unwrap(),
            "--config",
            config.to_str().unwrap(),
            "--once",
        ])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("[watcher] Processed 'existing.jpg'"),
        "{}",
        stdout
    );
    assert!(stdout.contains(": 1 files: 1 processed, 0 already ingested (skipped), 0 ignored (hidden/unsupported), 0 failed; done"), "{}", stdout);
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "the settle time must not delay the initial scan"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
