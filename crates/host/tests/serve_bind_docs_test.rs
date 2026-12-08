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
/// is omitted: the string literal of the `unwrap_or_else(|| "` fallback in the
/// statement that reads the first `"--bind"` argument (the text after it, up to
/// the next `;`).
fn default_bind_address() -> String {
    let source = read_file("crates/host/src/main.rs");
    let flag = "\"--bind\"";
    let flag_at = source
        .find(flag)
        .unwrap_or_else(|| panic!("crates/host/src/main.rs does not contain the literal {flag}"));
    let after_flag = &source[flag_at + flag.len()..];
    let statement_end = after_flag.find(';').unwrap_or_else(|| {
        panic!("crates/host/src/main.rs has no `;` terminating the statement that reads {flag}")
    });
    let statement = &after_flag[..statement_end];
    let fallback = "unwrap_or_else(|| \"";
    let open_at = statement.find(fallback).unwrap_or_else(|| {
        panic!(
            "the statement that reads {flag} in crates/host/src/main.rs contains no `{fallback}` fallback: {statement}"
        )
    });
    let after_open = &statement[open_at + fallback.len()..];
    let close_at = after_open.find('"').unwrap_or_else(|| {
        panic!("the default bind address string literal in crates/host/src/main.rs is not closed")
    });
    let address = &after_open[..close_at];
    assert!(
        address.parse::<std::net::IpAddr>().is_ok(),
        "the default bind address `{address}` in crates/host/src/main.rs must be a valid IP address"
    );
    address.to_string()
}

/// True when `line` names `addr` outside a `--bind` argument: it contains `addr`
/// and no occurrence of it is directly preceded by `--bind `. A line that pairs
/// the address with `--bind ` (a recommendation) therefore never counts as
/// naming the default.
fn names_address_unprefixed(line: &str, addr: &str) -> bool {
    const FLAG_PREFIX: &str = "--bind ";
    let mut contains = false;
    let mut search_from = 0;
    while let Some(offset) = line[search_from..].find(addr) {
        contains = true;
        let at = search_from + offset;
        let prefixed_by_flag =
            at >= FLAG_PREFIX.len() && &line[at - FLAG_PREFIX.len()..at] == FLAG_PREFIX;
        if prefixed_by_flag {
            return false;
        }
        search_from = at + addr.len();
    }
    contains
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
        .position(|line| line.starts_with("## ") || line.starts_with("### "))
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

    let mut failures: Vec<String> = Vec::new();

    for file in ["README.md", "docs/deployment-guide.md"] {
        let hit = read_file(file).lines().any(|line| {
            names_address_unprefixed(line, &default_address)
                && line.to_lowercase().contains("default")
        });
        if !hit {
            failures.push(format!(
                "{file} must have a line containing the default bind address `{default_address}` at a position that is not directly preceded by `--bind `, together with the word `default` (case-insensitive) on the same line"
            ));
        }
    }

    let hit = read_file("docs/security_de.md")
        .lines()
        .any(|line| names_address_unprefixed(line, &default_address) && line.contains("Standard"));
    if !hit {
        failures.push(format!(
            "docs/security_de.md must have a line containing the default bind address `{default_address}` at a position that is not directly preceded by `--bind `, together with `Standard` on the same line"
        ));
    }

    assert!(
        failures.is_empty(),
        "the documentation must name the default bind address from crates/host/src/main.rs:\n{}",
        failures.join("\n")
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
