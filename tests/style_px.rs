//! Style gate: UI code sizes come from tokens, never pixel literals.
//!
//! STYLE.md 5.1 asks every size to be a token. This test walks `src/` and
//! fails on any size literal outside the token and palette modules, in every
//! spelling a size can take: `px(12.0)`, `Pixels::from(12.0)`, `Pixels(12.0)`
//! and `px(12.0 as f32)`. A zero literal is allowed (a zero offset or a
//! degenerate radius is not a size), and the one plumbing file below is
//! allowlisted with its reason: its number is a scroll sentinel, not geometry.
//!
//! Test modules are not scanned: a `#[cfg(test)]` item ends the file's UI code.

use std::fs;
use std::path::{Path, PathBuf};

/// Files whose pixel numbers come from outside the UI, with the reason.
const ALLOWED_FILES: &[(&str, &str)] = &[(
    "src/ui/pages/feeds.rs",
    "the load-more sentinel offset, not a size",
)];

/// The calls that build a size from a number. `.px(...)` is the padding
/// method and is filtered out by the leading dot.
const LITERAL_CALLS: [&str; 3] = ["px(", "Pixels::from(", "Pixels("];

/// A run of characters is a literal when it parses as a number (a token or an
/// expression such as `-f32::from(...)` is not).
fn numeric(literal: &str) -> Option<f32> {
    let has_digit = literal.chars().any(|c| c.is_ascii_digit());
    if !has_digit {
        return None;
    }
    literal.parse::<f32>().ok()
}

/// The first size literal on a line.
fn pixel_literal(line: &str) -> Option<String> {
    for marker in LITERAL_CALLS {
        // `Pixels(` must not match the variant constructor `Type::Pixels(...)`.
        let blocks_colon = marker == "Pixels(";
        let mut rest = line;
        while let Some(index) = rest.find(marker) {
            let before = rest[..index].chars().next_back();
            let blocked = match before {
                Some('.') => true,
                Some(':') => blocks_colon,
                Some(c) => c.is_alphanumeric() || c == '_',
                None => false,
            };
            if !blocked {
                let value = &rest[index + marker.len()..];
                let end = value.find(')').unwrap_or(value.len());
                let mut inner = value[..end].trim();
                // `px(12.0 as f32)` is the same literal with a cast.
                if let Some((number, suffix)) = inner.split_once(" as ")
                    && suffix.trim() == "f32"
                {
                    inner = number.trim();
                }
                if numeric(inner).is_some_and(|value| value != 0.0) {
                    return Some(rest[index..=index + marker.len() + end].to_owned());
                }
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
fn ui_sizes_come_from_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or(&path);
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.ends_with("ui/tokens.rs") || relative.ends_with("ui/theme.rs") {
            continue;
        }
        if ALLOWED_FILES.iter().any(|(file, _)| *file == relative) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            if let Some(found) = pixel_literal(line) {
                offenders.push(format!("{relative}:{}: {found}", index + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "size literals outside tokens/theme (add a token or an ALLOWED_FILES row):\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_pixel_scanner_knows_every_spelling_of_a_size() {
    // Tokens and expressions are not literals.
    assert_eq!(pixel_literal(".px(space::LG())"), None);
    assert_eq!(pixel_literal(".ml(-size::OPTICAL_PULL())"), None);
    assert_eq!(pixel_literal("px(-f32::from(space::MD()))"), None);
    // The four spellings of a size literal.
    assert_eq!(
        pixel_literal("div().size(px(34.0))"),
        Some("px(34.0)".into())
    );
    assert_eq!(pixel_literal(".mb(px(-2.0))"), Some("px(-2.0)".into()));
    assert_eq!(
        pixel_literal("let gap = Pixels::from(10.0);"),
        Some("Pixels::from(10.0)".into())
    );
    assert_eq!(
        pixel_literal("let gap = Pixels(12.0);"),
        Some("Pixels(12.0)".into())
    );
    assert_eq!(
        pixel_literal("let w = px(12.0 as f32);"),
        Some("px(12.0 as f32)".into())
    );
    // A fully-qualified call still counts.
    assert_eq!(pixel_literal("gpui::px(14.0)"), Some("px(14.0)".into()));
    // Zero is a neutral offset, not a size, in every spelling.
    assert_eq!(pixel_literal(".pt(px(0.0))"), None);
    assert_eq!(pixel_literal("Pixels::from(0.0)"), None);
    assert_eq!(pixel_literal("Pixels(0.0)"), None);
    assert_eq!(pixel_literal("px(0.0 as f32)"), None);
    // A variant constructor is not ours.
    assert_eq!(pixel_literal("AbsoluteLength::Pixels(px(0.0))"), None);
}
