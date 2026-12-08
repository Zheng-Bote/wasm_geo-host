//! Documentation guards for the default bind address of `flagme-host serve`
//! (PRD `serve-bind-docs`, #116): `serve` listens on `0.0.0.0:8080` when
//! `--bind`/`--port` are omitted (`crates/host/src/main.rs`). The documentation
//! must name the default address the code uses, so that a change of the default
//! fails these tests until the documentation follows.

use std::path::{Path, PathBuf};

/// Workspace root.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Reads a file from the workspace root.
fn read_file(relative: &str) -> String {
    let path = repo_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {relative}: {e}"))
}

/// The default bind address that `crates/host/src/main.rs` uses when `--bind`
/// is omitted: the string literal that follows the first `unwrap_or_else(|| "`
/// after the first occurrence of `"--bind"`.
fn default_bind_address() -> String {
    let source = read_file("crates/host/src/main.rs");
    let flag = "\"--bind\"";
    let flag_at = source
        .find(flag)
        .unwrap_or_else(|| panic!("crates/host/src/main.rs does not contain the literal {flag}"));
    let fallback = "unwrap_or_else(|| \"";
    let after_flag = &source[flag_at + flag.len()..];
    let open_at = after_flag
        .find(fallback)
        .unwrap_or_else(|| panic!("crates/host/src/main.rs has no `{fallback}` after {flag}"));
    let after_open = &after_flag[open_at + fallback.len()..];
    let close_at = after_open.find('"').unwrap_or_else(|| {
        panic!("the default bind address string literal in crates/host/src/main.rs is not closed")
    });
    let address = &after_open[..close_at];
    assert!(
        !address.is_empty(),
        "the default bind address in crates/host/src/main.rs must not be empty"
    );
    address.to_string()
}

// serve-bind-docs AC-1: no README command line combines `serve` with `--bind 0.0.0.0`; the section 7 example uses `--bind 127.0.0.1`
#[test]
fn test_ac1_readme_does_not_pair_serve_with_bind_0_0_0_0() {
    let readme = read_file("README.md");
    let lines: Vec<&str> = readme.lines().collect();
    let offenders: Vec<String> = lines
        .iter()
        .filter(|line| line.contains("serve") && line.contains("--bind 0.0.0.0"))
        .map(|line| line.to_string())
        .collect();
    assert!(
        offenders.is_empty(),
        "README.md must not contain a line combining `serve` with `--bind 0.0.0.0`:\n{}",
        offenders.join("\n")
    );

    let start = lines
        .iter()
        .position(|line| line.starts_with("### 7."))
        .unwrap_or_else(|| panic!("README.md has no section starting with `### 7.`"));
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.starts_with("### "))
        .map_or(lines.len(), |offset| start + 1 + offset);
    let documents_example = lines[start..end]
        .iter()
        .any(|line| line.contains("serve") && line.contains("--bind 127.0.0.1"));
    assert!(
        documents_example,
        "README.md section 7 (lines {}-{}) must contain a line with `serve` and `--bind 127.0.0.1`",
        start + 1,
        end
    );
}

// serve-bind-docs AC-2: README, deployment guide and security notes name the default bind address from main.rs together with `default`/`Standard` on the same line
#[test]
fn test_ac2_docs_name_the_default_bind_address() {
    let default_address = default_bind_address();
    assert!(
        !default_address.is_empty(),
        "the default bind address in crates/host/src/main.rs must not be empty"
    );
    let needle = default_address.to_lowercase();

    for file in ["README.md", "docs/deployment-guide.md"] {
        let hit = read_file(file).lines().any(|line| {
            let lower = line.to_lowercase();
            lower.contains(needle.as_str()) && lower.contains("default")
        });
        assert!(
            hit,
            "{file} must have a line containing the default bind address `{default_address}` and the word `default`"
        );
    }

    let hit = read_file("docs/security_de.md")
        .lines()
        .any(|line| line.contains(default_address.as_str()) && line.contains("Standard"));
    assert!(
        hit,
        "docs/security_de.md must have a line containing the default bind address `{default_address}` and `Standard`"
    );
}

// serve-bind-docs AC-3: the deployment guide has a `serve` section covering --bind 127.0.0.1, the SSH tunnel and the security notes
#[test]
fn test_ac3_deployment_guide_documents_serve() {
    let file = "docs/deployment-guide.md";
    let guide = read_file(file);
    let lines: Vec<&str> = guide.lines().collect();
    let heading = lines
        .iter()
        .position(|line| line.starts_with('#') && line.contains("serve"))
        .unwrap_or_else(|| panic!("{file} has no heading line containing `serve`"));
    let level = lines[heading].chars().take_while(|c| *c == '#').count();
    let end = lines[heading + 1..]
        .iter()
        .position(|line| {
            line.starts_with('#') && line.chars().take_while(|c| *c == '#').count() <= level
        })
        .map_or(lines.len(), |offset| heading + 1 + offset);
    let section = lines[heading..end].join("\n");
    for needle in ["--bind 127.0.0.1", "ssh -L", "security_de.md"] {
        assert!(
            section.contains(needle),
            "the `serve` section of {file} (starting at line {}) must contain `{needle}`",
            heading + 1
        );
    }
}
