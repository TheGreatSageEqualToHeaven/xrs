//! Style gate: every deferred layer names its rank.
//!
//! `shell::layer::Layer` is the only place the floating stack's order is
//! written. This test walks `src/` and fails when a deferred draw sets its
//! priority from a raw number, or when a file defers something without naming
//! a layer at all. Test modules are not scanned, and `layer.rs` itself is the
//! one file allowed to hold the numbers.

use std::fs;
use std::path::{Path, PathBuf};

const PRIORITY_CALLS: [&str; 2] = [".priority(", ".with_priority("];

/// The argument of a raw priority call on this line, if there is one.
fn raw_priority(line: &str) -> Option<String> {
    for marker in PRIORITY_CALLS {
        let mut rest = line;
        while let Some(index) = rest.find(marker) {
            let value = &rest[index + marker.len()..];
            let end = value.find(')').unwrap_or(value.len());
            let inner = value[..end].trim();
            let raw = inner
                .strip_prefix('-')
                .unwrap_or(inner)
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit());
            if raw {
                return Some(rest[index..=index + marker.len() + end].to_owned());
            }
            rest = &rest[index + marker.len()..];
        }
    }
    None
}

fn rust_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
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
fn deferred_layers_name_their_rank() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or(&path);
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.ends_with("shell/layer.rs") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let mut defers = false;
        for (index, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            if line.contains("deferred(") {
                defers = true;
            }
            if let Some(found) = raw_priority(line) {
                offenders.push(format!("{relative}:{}: {found}", index + 1));
            }
        }
        if defers && !text.contains("Layer::") {
            offenders.push(format!(
                "{relative}: defers a draw without naming its shell::layer::Layer"
            ));
        }
    }
    assert!(
        offenders.is_empty(),
        "deferred priorities must come from shell::layer::Layer:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_priority_scanner_knows_a_raw_number() {
    assert_eq!(
        raw_priority("    .priority(3)"),
        Some(".priority(3)".into())
    );
    assert_eq!(
        raw_priority("    .with_priority(8)"),
        Some(".with_priority(8)".into())
    );
    assert_eq!(
        raw_priority("    .priority(-1)"),
        Some(".priority(-1)".into())
    );
    // A layer rank is not a raw number.
    assert_eq!(
        raw_priority("    .priority(crate::shell::layer::Layer::Menu.priority())"),
        None
    );
    assert_eq!(
        raw_priority("    .with_priority(layer::Layer::Toast.priority())"),
        None
    );
    assert_eq!(raw_priority("    .priority(LAYER_RANK)"), None);
}
