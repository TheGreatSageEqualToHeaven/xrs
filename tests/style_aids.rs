//! Style gate: every `XRS_*` screenshot and test aid goes through the gate.
//!
//! `src/dev_aid.rs` is the one place that reads an aid variable, and it
//! answers `None` in a build that is not a debug build (or that did not opt
//! into the `dev-aids` feature). This test walks `src/` and fails on any
//! other `env::var` / `env::var_os` of an `XRS_` name, so an aid that writes
//! a file, changes the account or opens a port cannot appear in a shipped
//! build by accident.

use std::fs;
use std::path::{Path, PathBuf};

/// The one module allowed to read an aid's variable.
const GATE: &str = "src/dev_aid.rs";

/// Whether a line reads an `XRS_*` variable from the environment directly.
fn reads_an_aid(line: &str) -> bool {
    ["env::var_os(", "env::var("].iter().any(|call| {
        line.match_indices(call).any(|(index, _)| {
            line.get(index + call.len()..)
                .unwrap_or_default()
                .trim_start()
                .starts_with("\"XRS_")
        })
    })
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn aids_are_read_only_through_the_gate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or(&path);
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative == GATE {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            if reads_an_aid(line) {
                offenders.push(format!("{relative}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "XRS_* aids must be read through src/dev_aid.rs (crate::dev_aid::aid \
         or ::value), not the environment:\
{}",
        offenders.join("\n")
    );
}

#[test]
fn the_scanner_knows_every_spelling_of_a_direct_read() {
    assert!(reads_an_aid("let route = std::env::var(\"XRS_ROUTE\");"));
    assert!(reads_an_aid("let dir = env::var_os(\"XRS_DATA_DIR\");"));
    assert!(reads_an_aid(
        "if std::env::var(\"XRS_FIXTURES\").is_ok() {}"
    ));
    assert!(!reads_an_aid(
        "let route = crate::dev_aid::value(\"XRS_ROUTE\");"
    ));
    assert!(!reads_an_aid(
        "let dir = crate::dev_aid::aid(\"XRS_DATA_DIR\");"
    ));
    assert!(!reads_an_aid(
        "let local = std::env::var_os(\"LOCALAPPDATA\");"
    ));
}
