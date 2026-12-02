//! Escape-chain coverage guard, checked without a window.
//!
//! Every overlay that can be closed from the keyboard exposes
//! `pub fn dismiss(cx: &mut App) -> bool`, and the `ESCAPE_CHAIN` table in
//! `shell::actions`
//! is the one table Escape walks (topmost layer first). A new sheet or menu
//! that forgets its entry would close only when it happened to be the page's
//! last stop, so this test fails until the entry exists.

use std::path::{Path, PathBuf};

/// Every .rs file under `dir`.
fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            source_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// The overlays that close with the window in hand and are handled after the
/// table: their dismiss takes `&mut Window` as well, so they cannot sit in the
/// chain itself. They are named here so the guard still covers them.
const HANDLED_AFTER_THE_TABLE: [&str; 1] = ["media_viewer"];

#[test]
fn every_overlay_that_closes_from_the_keyboard_is_in_the_escape_chain() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    for layer in ["shell", "ui"] {
        source_files(&src.join(layer), &mut files);
    }
    assert!(
        !files.is_empty(),
        "found no sources under {}",
        src.display()
    );
    let actions = std::fs::read_to_string(src.join("shell").join("actions.rs")).unwrap_or_default();
    assert!(
        actions.contains("ESCAPE_CHAIN"),
        "the escape chain moved out of shell/actions.rs"
    );
    let mut missing = Vec::new();
    for path in &files {
        let source = std::fs::read_to_string(path).unwrap_or_default();
        if !source.contains("pub fn dismiss(cx: &mut App) -> bool") {
            continue;
        }
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        if HANDLED_AFTER_THE_TABLE.contains(&name.as_str()) {
            continue;
        }
        if !actions.contains(&format!("{name}::dismiss")) {
            missing.push(name);
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "these overlays close with Escape but have no ESCAPE_CHAIN entry: {missing:?}"
    );
    for name in HANDLED_AFTER_THE_TABLE {
        assert!(
            actions.contains(&format!("{name}::dismiss")),
            "{name} closes after the table but actions.rs never calls it"
        );
    }
}
