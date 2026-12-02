//! The Search settings pane: x-web's two safe-search switches, drawn bare so
//! the shell's dialog (desktop) and the compact full-page overlay host the same
//! state and rows.
//!
//! The switches are the account's real settings (the strato `searchSafetyReadonly`
//! read and the `searchSafety` write x-web uses). A tap flips the box, posts
//! that one field, and on success announces `ServiceEvent::SearchSettingsChanged`
//! so the search page drops its loaded results, x-web's
//! `clearAllSearchResults`; a refusal flips the box back and says so.

use gpui::{AnyElement, App, Context, Render, Subscription, Window, div, prelude::*};
use log::warn;

use crate::data::SearchSettings;
use crate::service::{self, ServiceEvent};
use crate::shell::toast;
use crate::ui::components::settings_row::check_row;
use crate::ui::components::settings_row::{CheckDensity, CheckRow, CheckSide};
use crate::ui::components::status;
use crate::ui::theme::{self, Pal};

/// x-web's two switches, in its order.
const ROWS: [(&str, &str, &str); 2] = [
    (
        "optInFiltering",
        "Hide sensitive content",
        "This prevents posts with potentially sensitive content from displaying in your search results.",
    ),
    (
        "optInBlocking",
        "Remove blocked and muted accounts",
        "Use this to eliminate search results from accounts you've blocked or muted.",
    ),
];

/// The support article x-web's "Learn more" links to (the served bundle's
/// `https://support.x.com/articles/132700`).
const LEARN_MORE: &str = "https://support.x.com/articles/132700";

/// What a successful write says, x-web's own sentence.
const UPDATED: &str = "Safe search settings updated.";
/// What a refused write says.
const FAILED: &str = "Something went wrong updating your safe search settings.";

/// The Search settings pane; the dialog rebuilds it on every open.
pub struct SearchSettingsPane {
    settings: Option<SearchSettings>,
    error: Option<String>,
    /// The switch whose write is in flight, and the value it sent, so the
    /// answer can roll it back.
    pending: Option<(&'static str, bool)>,
    /// A session landing re-reads the switches.
    _subscriptions: Vec<Subscription>,
}

impl SearchSettingsPane {
    /// Builds the pane and starts the read.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(&bus, |pane, _bus, event: &ServiceEvent, cx| {
                if matches!(event, ServiceEvent::Auth(_)) {
                    pane.fetch(cx);
                }
            }));
        }
        let mut pane = Self {
            settings: None,
            error: None,
            pending: None,
            _subscriptions: subscriptions,
        };
        pane.fetch(cx);
        pane
    }

    /// Re-reads the switches; the dialog calls it each time it opens.
    pub fn reload(&mut self, cx: &mut Context<'_, Self>) {
        self.fetch(cx);
    }

    /// Reads the two search safety switches.
    fn fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(service::fetch_search_settings);
            let fetched = task.await;
            if let Err(err) = this.update(cx, |pane, cx| pane.apply(fetched, cx)) {
                warn!("search settings pane closed before its read answered: {err}");
            }
        })
        .detach();
    }

    /// Applies a finished read.
    fn apply(&mut self, fetched: Result<SearchSettings, String>, cx: &mut Context<'_, Self>) {
        match fetched {
            Ok(settings) => self.settings = Some(settings),
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// Flips one switch: locally first, then on the account.
    fn set_setting(&mut self, field: &'static str, value: bool, cx: &mut Context<'_, Self>) {
        if self.pending.is_some() {
            return;
        }
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        if field == "optInFiltering" {
            settings.opt_in_filtering = value;
        } else {
            settings.opt_in_blocking = value;
        }
        self.pending = Some((field, value));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::set_search_setting(field, value, cx));
            let outcome = task.await;
            if let Err(err) = this.update(cx, |pane, cx| pane.settle(outcome, cx)) {
                warn!("search settings pane closed before its write answered: {err}");
            }
        })
        .detach();
    }

    /// Settles a finished write: a failure flips the box back.
    fn settle(&mut self, outcome: Result<(), String>, cx: &mut Context<'_, Self>) {
        let Some((field, sent)) = self.pending.take() else {
            return;
        };
        match outcome {
            Ok(()) => {
                toast::show_message(cx, UPDATED);
                service::emit_search_settings_changed(cx);
            }
            Err(err) => {
                warn!("search setting {field}={sent} failed: {err}");
                if let Some(settings) = self.settings.as_mut() {
                    if field == "optInFiltering" {
                        settings.opt_in_filtering = !sent;
                    } else {
                        settings.opt_in_blocking = !sent;
                    }
                }
                toast::show_message(cx, FAILED);
            }
        }
        cx.notify();
    }

    /// The rows, or the loading and error states.
    fn rows(&self, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut body: Vec<AnyElement> = Vec::new();
        match (&self.settings, self.error.as_deref()) {
            (_, Some(message)) => {
                log::debug!("search settings read failed: {message}");
                let weak = cx.weak_entity();
                let retry: crate::ui::components::ClickHandler = std::rc::Rc::new(move |_, cx| {
                    if let Some(pane) = weak.upgrade() {
                        pane.update(cx, Self::reload);
                    }
                });
                body.push(status::error_state(status::ERROR_SENTENCE, retry, pal));
            }
            (Some(settings), None) => {
                let busy = self.pending.is_some();
                for (field, label, explanation) in ROWS {
                    let on = if field == "optInFiltering" {
                        settings.opt_in_filtering
                    } else {
                        settings.opt_in_blocking
                    };
                    body.push(check_row(
                        CheckRow {
                            id: if field == "optInFiltering" {
                                "search-settings-sensitive"
                            } else {
                                "search-settings-muted"
                            },
                            label,
                            explanation,
                            on,
                            side: CheckSide::Trailing,
                            density: CheckDensity::Airy,
                            // x-web's Search rows draw the label at weight
                            // 400 (fresh 1280 probe), unlike Explore's.
                            label_bold: false,
                            learn_more: Some(LEARN_MORE),
                        },
                        pal,
                        {
                            let weak = cx.weak_entity();
                            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                                toggle(&weak, field, !on, busy, cx);
                            }
                        },
                    ));
                }
            }
            (None, None) => body.push(status::loading_state(pal)),
        }
        div()
            .id("search-settings-rows")
            // x-web's list block paints the page colour over the raised card
            // and keeps its content height (in the lights-out dialog that is
            // the black strip under the header); it only shrinks and scrolls
            // when the rows outgrow the card.
            .flex_shrink_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .bg(pal.bg)
            .children(body)
            .into_any_element()
    }
}

impl Render for SearchSettingsPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        self.rows(pal, cx)
    }
}

/// Runs a row's tap: ignored while another write is in flight, otherwise
/// flips the switch on the pane.
fn toggle(
    weak: &gpui::WeakEntity<SearchSettingsPane>,
    field: &'static str,
    value: bool,
    busy: bool,
    cx: &mut App,
) {
    if busy {
        return;
    }
    if let Some(pane) = weak.upgrade() {
        pane.update(cx, |pane, cx| pane.set_setting(field, value, cx));
    }
}
