//! Focus hand-back guard, checked without a window.
//!
//! Every overlay takes the keyboard when it opens, so closing it has to hand
//! the keyboard back to the control that opened it; otherwise nothing is
//! focused and the page's Tab run restarts at the rail. The compose sheet and
//! the list sheet share `shell::focus_return`; the advanced search page and the
//! photo viewer keep the opener on themselves, so the guard names each
//! mechanism.

use std::path::Path;

fn source(relative: &str) -> String {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    std::fs::read_to_string(src.join(relative)).unwrap_or_default()
}

#[test]
fn every_overlay_hands_the_keyboard_back_to_its_opener() {
    // (module, the call that hands focus back)
    for (path, marker) in [
        ("shell/mod.rs", "focus_return::restore("),
        ("ui/pages/list_sheet.rs", "focus_return::restore("),
        ("ui/pages/search/mod.rs", "focus_more_after_close = true"),
        ("shell/media_viewer.rs", "return_focus"),
    ] {
        assert!(
            source(path).contains(marker),
            "{path} no longer hands the keyboard back ({marker})"
        );
    }
    // The two sheets that share the slot also have to remember the opener.
    for path in ["shell/mod.rs", "ui/pages/list_sheet.rs"] {
        assert!(
            source(path).contains("focus_return::remember("),
            "{path} does not remember the stop it was opened from"
        );
    }
}
