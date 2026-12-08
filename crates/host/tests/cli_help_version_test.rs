mod common;

use std::path::Path;
use std::process::{Command, Output};

fn run_host(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flagme-host"))
        .args(args)
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .output()
        .expect("flagme-host runs")
}

fn dir_entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect()
}

// cli-help-version AC-1: --help, -h and help print usage with all subcommands on stdout, exit 0, and leave an empty working directory untouched
#[test]
fn test_ac1_help_flags_and_subcommand() {
    let required = [
        "Usage:",
        "process",
        "stream",
        "search",
        "similar",
        "watch",
        "serve",
        "reprocess",
        "kv clear",
    ];
    for flag in ["--help", "-h", "help"] {
        let dir = common::temp_dir(&format!("cli_ac1_{}", flag.trim_start_matches('-')));
        let out = run_host(&dir, &[flag]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert_eq!(out.status.code(), Some(0), "{}: stderr={}", flag, stderr);
        assert!(
            stderr.is_empty(),
            "{}: unexpected stderr:\n{}",
            flag,
            stderr
        );
        for token in required {
            assert!(
                stdout.contains(token),
                "{}: usage output missing '{}':\n{}",
                flag,
                token,
                stdout
            );
        }
        let entries = dir_entries(&dir);
        assert!(
            entries.is_empty(),
            "{}: working directory must stay empty, found {:?}",
            flag,
            entries
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// cli-help-version AC-2: --version and -V print the Cargo.toml version on stdout, exit 0, without side effects
#[test]
fn test_ac2_version_flags() {
    let expected = format!("flagme-host {}", env!("CARGO_PKG_VERSION"));
    for flag in ["--version", "-V"] {
        let dir = common::temp_dir(&format!("cli_ac2_{}", flag.trim_start_matches('-')));
        let out = run_host(&dir, &[flag]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert_eq!(out.status.code(), Some(0), "{}: stderr={}", flag, stderr);
        assert!(
            stderr.is_empty(),
            "{}: unexpected stderr:\n{}",
            flag,
            stderr
        );
        assert_eq!(
            stdout.trim(),
            expected,
            "{}: unexpected version output",
            flag
        );
        let entries = dir_entries(&dir);
        assert!(
            entries.is_empty(),
            "{}: working directory must stay empty, found {:?}",
            flag,
            entries
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// cli-help-version AC-3: unknown option starting with '-' exits with 2, prints usage on stderr, and creates no files
#[test]
fn test_ac3_unknown_option_exits_2_without_side_effects() {
    for flag in ["--unknown", "-x", "-v", "-"] {
        let tag = flag.replace('-', "d");
        let dir = common::temp_dir(&format!("cli_ac3_{}", tag));
        let out = run_host(&dir, &[flag]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert_eq!(out.status.code(), Some(2), "{}: stderr={}", flag, stderr);
        assert!(
            stdout.is_empty(),
            "{}: unexpected stdout:\n{}",
            flag,
            stdout
        );
        assert!(
            stderr.contains(flag) && stderr.contains("Usage:"),
            "{}: stderr must mention option and usage:\n{}",
            flag,
            stderr
        );
        let entries = dir_entries(&dir);
        assert!(
            entries.is_empty(),
            "{}: working directory must stay empty, found {:?}",
            flag,
            entries
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// cli-help-version AC-4: flagme-host <FILE> without 'process' keeps processing the file unchanged
#[test]
fn test_ac4_shorthand_file_argument_unchanged() {
    let dir = common::temp_dir("cli_ac4");
    let photo = common::write_file(&dir, "photo.jpg", &common::plain_jpeg(32, 24));
    let db = dir.join("media.db");
    let config_path = dir.join("config.yaml");
    let config = format!(
        "database_path: \"{}\"\nplugin_dir: \"{}\"\ncomponent_cache: false\npipeline:\n  - metadata\nplugins:\n  metadata:\n    enabled: true\n    capabilities:\n      - filesystem\n",
        db.display(),
        common::components_dir().display()
    );
    std::fs::write(&config_path, config).unwrap();

    let out = run_host(&dir, &[&photo, "--config", config_path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr:\n{}", stderr);
    let doc: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("stdout must be valid document JSON");
    assert_eq!(doc["file"]["path"], photo.as_str());
    assert_eq!(doc["file"]["filename"], "photo.jpg");

    let _ = std::fs::remove_dir_all(&dir);
}

// cli-help-version AC-5: README and CHANGELOG document --help/-h/help, --version/-V and unknown option exit code 2
#[test]
fn test_ac5_docs_updated() {
    let root = common::repo_root();
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    for needle in ["--help", "-h", "help", "--version", "-V"] {
        assert!(readme.contains(needle), "README.md missing '{}'", needle);
    }
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    for needle in ["#105", "--help", "--version", "-V"] {
        assert!(
            changelog.contains(needle),
            "CHANGELOG.md missing '{}'",
            needle
        );
    }
}
