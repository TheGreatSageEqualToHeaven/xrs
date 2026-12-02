//! The trends a feedback choice has hidden for this session.
//!
//! x-web records a trend's feedback on the server and drops the row from the
//! timeline it came from; xrs keeps the same promise locally: once a choice is
//! recorded, every list that draws the trend leaves it out until the app is
//! restarted. Rows are keyed by the trend's name, which is what the row's own
//! label shows and what the menu was opened for.
//!
//! The store is installed by `service::init` and cleared when the session
//! ends, so a different account never inherits another's hidden trends.

use std::collections::HashSet;

use gpui::{App, Global};
use parking_lot::Mutex;

/// Names hidden this session, lowercased so the same trend from two tabs
/// matches once.
pub struct TrendStore {
    hidden: Mutex<HashSet<String>>,
}

impl Global for TrendStore {}

/// Installs an empty store.
pub(crate) fn install(cx: &mut App) {
    cx.set_global(TrendStore {
        hidden: Mutex::new(HashSet::new()),
    });
}

/// The key a trend is recorded under.
fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Whether a trend was hidden by a feedback choice.
pub fn hidden(name: &str, cx: &App) -> bool {
    cx.try_global::<TrendStore>()
        .is_some_and(|store| store.hidden.lock().contains(&key(name)))
}

/// Hides a trend and repaints every window, so the row leaves the list at once.
pub fn hide(name: &str, cx: &mut App) {
    let Some(store) = cx.try_global::<TrendStore>() else {
        return;
    };
    store.hidden.lock().insert(key(name));
    cx.refresh_windows();
}

/// Forgets every hidden trend, for a change of account.
pub fn clear(cx: &mut App) {
    let Some(store) = cx.try_global::<TrendStore>() else {
        return;
    };
    store.hidden.lock().clear();
    cx.refresh_windows();
}
