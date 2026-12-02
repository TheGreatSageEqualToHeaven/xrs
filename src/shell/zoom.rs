//! Page zoom: the Ctrl+= / Ctrl+- / Ctrl+0 scale, and the Settings > Display
//! font-size slider that shares it.
//!
//! Every token reads `tokens::zoom()`, so changing it rescales the whole UI on
//! the next frame. Icon glyphs are drawn through the same tokens, so nothing
//! keeps a stale size between frames; the window's rem size is kept in step for
//! any element that asks for rems directly.

use gpui::App;

use crate::prefs;
use crate::ui::tokens;

/// Applies `factor` to every window, stores it and logs the change.
pub fn set(cx: &mut App, factor: f32) {
    if (tokens::user_zoom() - factor).abs() < f32::EPSILON {
        return;
    }
    tokens::set_zoom(factor);
    // Ctrl+= and the font-size slider run inside the window's own event
    // dispatch, where `handle.update` on that window fails (it is already
    // leased), so the window kept its old rem size and only redrew on the next
    // mouse move. Deferring runs the update once the dispatch has finished;
    // `refresh_windows` also drops every cached view so the new tokens apply.
    cx.defer(|cx| {
        let rem = tokens::rem_size();
        for handle in cx.windows() {
            handle
                .update(cx, |_, window, _| {
                    window.set_rem_size(rem);
                    window.refresh();
                })
                .ok();
        }
        cx.refresh_windows();
    });
    prefs::set_zoom(cx, tokens::user_zoom());
    log::info!("page zoom {:.2}", tokens::zoom());
}

/// One step up (direction 1) or down (-1) the Ctrl+= ladder.
pub fn step(cx: &mut App, direction: i32) {
    set(cx, tokens::next_zoom(tokens::user_zoom(), direction));
}

/// Ctrl+0: back to 100%.
pub fn reset(cx: &mut App) {
    set(cx, 1.0);
}

/// Puts a stored zoom back on the first window.
pub fn restore(cx: &mut App, handle: gpui::AnyWindowHandle, factor: f32) {
    tokens::set_zoom(factor);
    let rem = tokens::rem_size();
    handle
        .update(cx, |_, window, _| {
            window.set_rem_size(rem);
            window.refresh();
        })
        .ok();
}
