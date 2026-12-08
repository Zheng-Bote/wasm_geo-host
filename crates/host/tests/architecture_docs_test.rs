//! Integration guards for the architecture diagrams (PRD `architecture-diagrams-d2`, issue #114,
//! ADR 0020): every D2 diagram has a rendered SVG, arc42 embeds them, relative links resolve,
//! the SVGs stay offline, the capability matrix matches `config.yaml` and the render scripts
//! are executable. The tests read the committed files only; they need neither `d2` nor `structurizr`.

use std::fs;
use std::path::{Path, PathBuf};

/// Workspace root.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// True for file names of the form `NN-…` (exactly two digits, then a dash).
fn is_numbered_diagram(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 3 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit() && bytes[2] == b'-'
}

/// Sorted paths of the numbered diagrams `docs/architecture/NN-*.d2`; files that start with `_`
/// (e.g. `_classes.d2`) are not diagrams.
fn numbered_diagram_sources(arch_dir: &Path) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = fs::read_dir(arch_dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", arch_dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .filter(|path| {
            path.extension().and_then(|ext| ext.to_str()) == Some("d2")
                && path
                    .file_name()
                    .map(|name| is_numbered_diagram(&name.to_string_lossy()))
                    .unwrap_or(false)
        })
        .collect();
    sources.sort();
    sources
}

/// All `.svg` files under `dir`, recursively.
fn collect_svg_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
    {
        if entry.is_dir() {
            collect_svg_files(&entry, out);
        } else if entry.extension().and_then(|ext| ext.to_str()) == Some("svg") {
            out.push(entry);
        }
    }
}

/// Raw markdown link targets of the form `](target)` in `content`, in order of appearance.
fn markdown_link_targets(content: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut rest = content;
    while let Some(open) = rest.find("](") {
        let after = &rest[open + 2..];
        match after.find(')') {
            Some(close) => {
                targets.push(after[..close].to_string());
                rest = &after[close..];
            }
            None => break,
        }
    }
    targets
}

/// The URL token at the start of `content`: everything up to the first delimiter
/// (whitespace, quote, angle bracket or parenthesis).
fn url_token(content: &str) -> String {
    content
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | '(' | ')'))
        .collect()
}

/// The digit run of a capability-matrix row label line `p<digits>: "…"`; cell lines such as
/// `p3f: "…"` are not row labels and yield `None`.
fn matrix_row_digits(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('p')?;
    let colon = rest.find(':')?;
    let digits = &rest[..colon];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest[colon..].starts_with(": \"").then_some(digits)
}

// architecture-diagrams-d2 AC-1: every NN-*.d2 has a rendered SVG with viewBox and every SVG its source
#[test]
fn test_ac1_every_diagram_has_rendered_svg() {
    let arch_dir = repo_root().join("docs/architecture");
    let sources = numbered_diagram_sources(&arch_dir);
    assert!(
        !sources.is_empty(),
        "no diagrams found in {} (expected NN-*.d2 files)",
        arch_dir.display()
    );

    for source in &sources {
        let name = source.file_name().unwrap().to_string_lossy().into_owned();
        let svg = arch_dir.join(format!(
            "{}.svg",
            source.file_stem().unwrap().to_string_lossy()
        ));
        assert!(
            svg.exists(),
            "docs/architecture/{name} has no rendered SVG {}",
            svg.display()
        );
        let size = fs::metadata(&svg)
            .unwrap_or_else(|e| panic!("cannot stat {}: {e}", svg.display()))
            .len();
        assert!(size > 0, "{} is empty", svg.display());
        let content = fs::read_to_string(&svg)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", svg.display()));
        assert!(
            content.contains("viewBox"),
            "{} contains no viewBox",
            svg.display()
        );

        let source_content = fs::read_to_string(source)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", source.display()));
        assert!(
            source_content.lines().any(|line| line.trim() == "...@_classes"),
            "docs/architecture/{name} does not import the shared classes (missing line `...@_classes`)"
        );
    }

    // Every top-level SVG in docs/architecture/ has its .d2 source.
    let mut svgs: Vec<PathBuf> = Vec::new();
    collect_svg_files(&arch_dir, &mut svgs);
    for svg in &svgs {
        if svg.parent() != Some(arch_dir.as_path()) {
            continue; // structurizr/ SVGs come from workspace.dsl, not from a numbered diagram
        }
        let stem = svg.file_stem().unwrap().to_string_lossy();
        let source = arch_dir.join(format!("{stem}.d2"));
        assert!(
            source.exists(),
            "{} has no D2 source {}",
            svg.display(),
            source.display()
        );
    }

    // The C4 System Context (Structurizr) is complete.
    for required in [
        "workspace.dsl",
        "SystemContext.svg",
        "SystemContext-key.svg",
    ] {
        let path = arch_dir.join("structurizr").join(required);
        assert!(
            path.exists(),
            "docs/architecture/structurizr/ is missing {required}"
        );
    }
}

// architecture-diagrams-d2 AC-2: arc42 has no mermaid block and embeds every architecture SVG
#[test]
fn test_ac2_arc42_embeds_all_diagrams() {
    let arc42 = repo_root().join("docs/arc42.md");
    let content = fs::read_to_string(&arc42)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", arc42.display()));
    assert!(
        !content.contains("```mermaid"),
        "docs/arc42.md still contains a ```mermaid block"
    );

    let sources = numbered_diagram_sources(&arc42.parent().unwrap().join("architecture"));
    assert!(
        !sources.is_empty(),
        "no diagrams found in docs/architecture/ (expected NN-*.d2 files)"
    );

    for source in &sources {
        let stem = source.file_stem().unwrap().to_string_lossy();
        let needle = format!("architecture/{stem}.svg");
        assert!(
            content.contains(&needle),
            "docs/arc42.md does not embed {needle}"
        );
    }

    for required in [
        "architecture/structurizr/SystemContext.svg",
        "architecture/structurizr/SystemContext-key.svg",
    ] {
        assert!(
            content.contains(required),
            "docs/arc42.md does not embed {required}"
        );
    }
}

// architecture-diagrams-d2 AC-3: relative links in the docs resolve and no file points at the removed diagrams
#[test]
fn test_ac3_relative_links_resolve() {
    let root = repo_root();
    let files = [
        "docs/arc42.md",
        "README.md",
        "docs/deployment-guide.md",
        "docs/plugin-development-guide.md",
        "docs/architecture/README.md",
    ];
    let removed = [
        "img/architecture.",
        "img/pipeline-data-flow.",
        "img/sandbox-sequence.",
        "img/deployment.",
        "img/capability-security-matrix.",
        "img/database-schema.",
    ];

    for rel in files {
        let path = root.join(rel);
        let content = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        for marker in &removed {
            assert!(
                !content.contains(marker),
                "{rel} still refers to a removed diagram (`{marker}`)"
            );
        }

        let dir = path.parent().unwrap();
        for target in markdown_link_targets(&content) {
            if target.is_empty()
                || target.starts_with('#')
                || target.starts_with("http://")
                || target.starts_with("https://")
                || target.starts_with("mailto:")
            {
                continue;
            }
            let path_part: &str = target
                .split_once('#')
                .map_or(target.as_str(), |(path_part, _fragment)| path_part);
            if path_part.is_empty() {
                continue;
            }
            let resolved = dir.join(path_part);
            assert!(
                resolved.exists(),
                "{rel}: link `{target}` does not resolve to an existing file"
            );
        }
    }
}

// architecture-diagrams-d2 AC-4: every SVG under docs/architecture/ is offline (w3.org namespaces only)
#[test]
fn test_ac4_svg_files_are_offline() {
    let allowed_urls = ["http://www.w3.org/2000/svg", "http://www.w3.org/1999/xlink"];
    let mut svgs: Vec<PathBuf> = Vec::new();
    collect_svg_files(&repo_root().join("docs/architecture"), &mut svgs);
    assert!(
        !svgs.is_empty(),
        "no SVG files found under docs/architecture/"
    );
    svgs.sort();

    for svg in &svgs {
        let content = fs::read_to_string(svg)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", svg.display()));
        for scheme in ["http://", "https://"] {
            let mut from = 0;
            while let Some(offset) = content[from..].find(scheme) {
                let start = from + offset;
                let url = url_token(&content[start..]);
                assert!(
                    allowed_urls.contains(&url.as_str()),
                    "{} loads nothing but must not reference `{url}`; only the namespaces http://www.w3.org/2000/svg and http://www.w3.org/1999/xlink are allowed",
                    svg.display()
                );
                from = start + 1;
            }
        }
    }
}

// architecture-diagrams-d2 AC-5: capability matrix and pipeline order match config.yaml
#[test]
fn test_ac5_capability_matrix_matches_config() {
    let root = repo_root();
    let config_path = root.join("config.yaml");
    let cfg = flagme_host::config::AppConfig::load_from_file(&config_path)
        .unwrap_or_else(|e| panic!("cannot load {}: {e}", config_path.display()));
    assert!(
        !cfg.pipeline.is_empty(),
        "{} defines no pipeline entries; the checks below would pass vacuously",
        config_path.display()
    );

    let matrix_path = root.join("docs/architecture/08-capability-matrix.d2");
    let matrix = fs::read_to_string(&matrix_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", matrix_path.display()));
    let lines: Vec<&str> = matrix.lines().map(str::trim).collect();

    let columns: [(&str, &str); 4] = [
        ("f", "filesystem"),
        ("h", "http"),
        ("k", "kv"),
        ("s", "secrets"),
    ];

    for (index, name) in cfg.pipeline.iter().enumerate() {
        let position = index + 1;
        let nn = format!("{position:02}");

        // Row label: p<pos>: "<NN> <name>"
        let row_prefix = format!("p{position}: \"{nn} {name}\"");
        assert!(
            lines.iter().any(|line| line.starts_with(&row_prefix)),
            "docs/architecture/08-capability-matrix.d2 has no row `{row_prefix}` for pipeline position {position} (`{name}`)"
        );

        // Cells p<pos>f/h/k/s: granted exactly when config.yaml grants the capability.
        for (letter, grant) in columns {
            let cell_id = format!("p{position}{letter}");
            let granted = cfg
                .plugins
                .get(name)
                .is_some_and(|plugin| plugin.capabilities.iter().any(|c| c == grant));
            let line = lines
                .iter()
                .find(|line| line.starts_with(&format!("{cell_id}:")))
                .unwrap_or_else(|| {
                    panic!(
                        "docs/architecture/08-capability-matrix.d2 has no cell `{cell_id}` for `{name}`"
                    )
                });
            let label = line[cell_id.len() + 1..].trim_start();
            assert_eq!(
                label.starts_with("\"granted"),
                granted,
                "docs/architecture/08-capability-matrix.d2 cell `{cell_id}` (`{name}`, capability `{grant}`): config.yaml {}",
                if granted { "grants" } else { "does not grant" }
            );
        }
    }

    // No stale rows: every row label `p<digits>: "…"` must be a pipeline position that exists.
    for line in &lines {
        let Some(digits) = matrix_row_digits(line) else {
            continue;
        };
        let position = digits.parse::<usize>().ok();
        assert!(
            position.is_some_and(|n| (1..=cfg.pipeline.len()).contains(&n)),
            "docs/architecture/08-capability-matrix.d2 has a stale row `{line}`: position {digits} is not a pipeline entry (config.yaml defines {})",
            cfg.pipeline.len()
        );
    }

    // 03-pipeline-flow.d2 shows the same order: "<NN> <name> for every position.
    let flow_path = root.join("docs/architecture/03-pipeline-flow.d2");
    let flow = fs::read_to_string(&flow_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", flow_path.display()));
    for (index, name) in cfg.pipeline.iter().enumerate() {
        let nn = format!("{:02}", index + 1);
        let needle = format!("\"{nn} {name}");
        assert!(
            flow.contains(&needle),
            "docs/architecture/03-pipeline-flow.d2 does not contain `{needle}` (pipeline position {})",
            index + 1
        );
    }

    // No stale stage labels: every `"<NN> …"` label must be a pipeline position that exists.
    let flow_bytes = flow.as_bytes();
    for (quote, _) in flow.match_indices('"') {
        let after = &flow_bytes[quote + 1..];
        if after.len() >= 3
            && after[0].is_ascii_digit()
            && after[1].is_ascii_digit()
            && after[2] == b' '
        {
            let position = usize::from(after[0] - b'0') * 10 + usize::from(after[1] - b'0');
            assert!(
                (1..=cfg.pipeline.len()).contains(&position),
                "docs/architecture/03-pipeline-flow.d2 has a stale stage label `{position:02}`: config.yaml defines only {} pipeline entries",
                cfg.pipeline.len()
            );
        }
    }
}

// architecture-diagrams-d2 AC-6: render.sh scripts exist and are executable
#[cfg(unix)]
#[test]
fn test_ac6_render_scripts_are_executable() {
    use std::os::unix::fs::PermissionsExt;

    for rel in [
        "docs/architecture/render.sh",
        "docs/architecture/structurizr/render.sh",
    ] {
        let path = repo_root().join(rel);
        let metadata = fs::metadata(&path).unwrap_or_else(|e| panic!("{rel} is missing: {e}"));
        assert_ne!(
            metadata.permissions().mode() & 0o111,
            0,
            "{rel} exists but is not executable"
        );
    }
}
