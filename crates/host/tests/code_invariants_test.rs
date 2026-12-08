//! Regression guards for the constitution's strict rules 5–7 (PRD `code-invariants-cleanup`, issue #112):
//! no `.unwrap()`/`.expect()`/`panic!` in production sources, `cargo fmt` and `cargo clippy -D warnings`
//! clean, and poisoned-mutex recovery through `flagme_host::sync`.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

// code-invariants-cleanup AC-1: no unwrap/expect/panic-family calls in production sources
#[test]
fn test_ac1_no_panicking_calls_in_production_code() {
    let root = common::repo_root();
    let mut hits: Vec<String> = Vec::new();
    for top in ["crates", "plugins", "tools"] {
        for member in std::fs::read_dir(root.join(top)).unwrap() {
            let src_dir = member.unwrap().path().join("src");
            let mut sources: Vec<std::path::PathBuf> = Vec::new();
            collect_rust_files(&src_dir, &mut sources);
            for file in sources {
                collect_panicking_lines(&file, &root, &mut hits);
            }
        }
    }
    assert!(
        hits.is_empty(),
        "production sources contain .unwrap(), .expect( or panic!( (constitution, strict rule 5):\n{}",
        hits.join("\n")
    );
}

// code-invariants-cleanup AC-2: cargo fmt --check and cargo clippy -D warnings pass
#[test]
fn test_ac2_fmt_and_clippy_clean() {
    let root = common::repo_root();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let checks: [&[&str]; 2] = [
        &["fmt", "--all", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    ];
    for args in checks {
        let output = std::process::Command::new(&cargo)
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("cannot run `{cargo} {args:?}`: {e}"));
        let status = output.status;
        assert!(
            status.success(),
            "`{cargo} {args:?}` failed with {status}:\n--- stdout ---\n{}\n--- stderr ---\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// code-invariants-cleanup AC-3: poisoned mutex helpers return the last value without panicking
#[test]
fn test_ac3_poisoned_mutex_recovers() {
    let shared = Arc::new(Mutex::new(0));
    let writer = Arc::clone(&shared);
    let handle = std::thread::spawn(move || {
        let mut value = writer.lock().unwrap();
        *value = 42;
        panic!("deliberate panic while holding the mutex");
    });
    assert!(
        handle.join().is_err(),
        "the writer thread panics by design, so joining it must fail"
    );
    assert!(
        shared.is_poisoned(),
        "a panic while holding the mutex poisons it"
    );
    assert_eq!(
        *flagme_host::sync::lock_unpoisoned(&shared),
        42,
        "lock_unpoisoned recovers the last written value despite the poison"
    );
    let mutex = Arc::try_unwrap(shared).unwrap_or_else(|arc| {
        panic!(
            "the test holds the only reference; found {}",
            Arc::strong_count(&arc)
        )
    });
    assert_eq!(
        flagme_host::sync::into_inner_unpoisoned(mutex),
        42,
        "into_inner_unpoisoned returns the inner value of a poisoned mutex"
    );
}

/// Every `*.rs` file at or below `dir`, recursively; a missing directory yields nothing.
fn collect_rust_files(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

/// Panicking constructs that must not appear in production sources (constitution, strict rule 5).
const PANICKING_NEEDLES: [&str; 9] = [
    ".unwrap()",
    ".unwrap_err(",
    ".unwrap_unchecked(",
    ".expect(",
    ".expect_err(",
    "panic!",
    "unreachable!",
    "todo!",
    "unimplemented!",
];

/// Collects every line of `file` before its test module that contains one of the
/// [`PANICKING_NEEDLES`] as `path:line: text`. Comment lines are skipped first, before any
/// `#[cfg(test)]` check; the scan stops only at a test module, i.e. a line whose trimmed text is
/// exactly `#[cfg(test)]` and whose next non-blank line starts with `mod ` or `pub mod `. A
/// `#[cfg(test)]` in a comment or above a single item does not stop the scan.
fn collect_panicking_lines(file: &Path, root: &Path, hits: &mut Vec<String>) {
    let text = std::fs::read_to_string(file)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue; // comments are never production code, not even as a stop marker
        }
        if trimmed == "#[cfg(test)]" {
            // Stop only at a test module, not at a `#[cfg(test)]` above a single item.
            let opens_test_module = lines[index + 1..]
                .iter()
                .find(|next| !next.trim().is_empty())
                .is_some_and(|next| {
                    let next_trimmed = next.trim_start();
                    next_trimmed.starts_with("mod ") || next_trimmed.starts_with("pub mod ")
                });
            if opens_test_module {
                break;
            }
        }
        if PANICKING_NEEDLES.iter().any(|needle| line.contains(needle)) {
            let relative = file.strip_prefix(root).unwrap_or(file);
            hits.push(format!("{}:{}: {}", relative.display(), index + 1, trimmed));
        }
    }
}
