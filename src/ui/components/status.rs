//! The three states every routed list can be in: a spinner while a page
//! loads, x-web's "Something went wrong" card with its Retry pill, and the
//! quiet sentence an empty list shows.
//!
//! x-web draws the loading state as an accent ring and the failure as a centred
//! sentence above a blue Retry pill; the ring here is static geometry (gpui has
//! no per-side border colours or transforms, so it cannot rotate) with a slow
//! pulse that `with_animation` drops when reduce motion is on.

use std::time::Duration;

use gpui::{Animation, AnimationExt as _, AnyElement, div, prelude::*};

use super::ClickHandler;
use crate::ui::tokens::{WithTextStyle, radius, size, space, type_scale, weight};
use crate::{service, ui::theme::Pal};

/// How long one pulse of the loading ring lasts.
const PULSE: Duration = Duration::from_millis(900);

/// x-web's failure sentence, which its timeline shows above the Retry pill
/// (the served bundle's "Something went wrong. Try reloading.").
pub const ERROR_SENTENCE: &str = "Something went wrong. Try reloading.";

/// The pill's label, as the bundle spells it ("Retry").
pub const RETRY_LABEL: &str = "Retry";

/// x-web's rate-limit sentence, the served bundle's "Rate limit exceeded.
/// Please wait a few moments then try again." (i18n key f808a13a).
///
/// A 429 keeps this sentence instead of the generic reload one, because the
/// reload sentence invites the press the countdown is holding back.
pub const RATE_LIMIT_SENTENCE: &str =
    "Rate limit exceeded. Please wait a few moments then try again.";

/// x-web halves the opacity of a pill that cannot be pressed (the inert Retry
/// of a rate-limited page).
const DISABLED_OPACITY: f32 = 0.5;

/// The loading ring: an accent circle with the page colour punched out.
pub fn spinner(pal: Pal) -> AnyElement {
    let ring = div()
        .size(size::SPINNER())
        .rounded(radius::PILL())
        .bg(pal.accent)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(size::SPINNER() - size::SPINNER_RING() * 2.0)
                .rounded(radius::PILL())
                .bg(pal.bg),
        );
    ring.with_animation("spinner-pulse", pulse(), |el, delta| {
        el.opacity(breathe(delta))
    })
    .into_any_element()
}

/// One pulse of the ring, looping.
fn pulse() -> Animation {
    Animation::new(PULSE).repeat()
}

/// The opacity at `delta` (0..1) of one pulse: a triangle wave, so the loop
/// has no visible jump.
fn breathe(delta: f32) -> f32 {
    let phase = (delta * 2.0).clamp(0.0, 1.0);
    if phase <= 0.5 {
        1.0 - 0.6 * (phase / 0.5)
    } else {
        0.4 + 0.6 * ((phase - 0.5) / 0.5)
    }
}

/// The centred loading row a list shows while its first page is in flight.
///
/// x-web starts its loader row 20px under whatever sits above it: on a live
/// profile the tab divider is at 583 and the 26px ring's top at 604, and a
/// page still behind its 53px header puts the ring at 74.
pub fn loading_state(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .py(space::XL())
        .flex()
        .items_center()
        .justify_center()
        .child(spinner(pal))
        .into_any_element()
}

/// The failure state for a page that has X's own error text: it is logged for
/// diagnosis, and the row shows x-web's sentence and Retry pill.
///
/// A 429 shows x-web's rate-limit sentence over a Retry pill that counts down
/// to the reset instant: the shell repaints once per second while a limit is
/// pending (`service::ratelimit`), so the pill re-enables on its own and no
/// automatic retry ever runs.
pub fn failed_state(detail: &str, on_retry: ClickHandler, pal: Pal) -> AnyElement {
    log::debug!("a page failed: {detail}");
    let Some(reset) = service::ratelimit::reset_in(detail) else {
        return error_state(ERROR_SENTENCE, on_retry, pal);
    };
    let countdown = RetryCountdown::new(reset, service::ratelimit::now_secs());
    log::warn!(
        "rate limited until {reset} (epoch seconds), {} to go",
        countdown.seconds_left()
    );
    error_state_with(RATE_LIMIT_SENTENCE, Some(countdown), on_retry, pal)
}

/// The countdown a rate-limited Retry pill shows.
///
/// The state is a pure function of the reset second X named and the clock, so
/// the whole behaviour - the seconds left, when the pill turns live, and the
/// label at each moment - is tested without drawing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryCountdown {
    seconds_left: u64,
}

impl RetryCountdown {
    /// The countdown to `reset` (an epoch second) at `now`.
    ///
    /// A reset the clock has already passed is a ready Retry, not a negative
    /// count.
    pub fn new(reset: u64, now: u64) -> Self {
        Self {
            seconds_left: reset.saturating_sub(now),
        }
    }

    /// Seconds until a Retry may run; zero once the reset has passed.
    pub fn seconds_left(self) -> u64 {
        self.seconds_left
    }

    /// Whether the Retry may run now.
    pub fn is_ready(self) -> bool {
        self.seconds_left == 0
    }

    /// The pill's label: x-web's "Retry", or the countdown while one holds.
    pub fn label(self) -> String {
        if self.is_ready() {
            RETRY_LABEL.to_owned()
        } else {
            format!(
                "Retry in {}:{:02}",
                self.seconds_left / 60,
                self.seconds_left % 60
            )
        }
    }
}

/// x-web's empty-timeline block: a heavy heading over a secondary sentence,
/// centred in the column (the profile's empty tabs and the connection lists
/// both use it).
pub fn empty_state(pal: Pal, title: &str, body: &str) -> AnyElement {
    div()
        .w_full()
        .px(space::XXXL())
        .py(space::XXXL())
        .flex()
        .flex_col()
        .items_center()
        .gap(space::SM())
        .child(
            div()
                .text_center()
                .with_text(type_scale::EMPTY_TITLE())
                .font_weight(weight::HEAVY)
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_center()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(body.to_owned()),
        )
        .into_any_element()
}

/// The compact loading row for a card inside another page (the discovery
/// column's trends): the same ring, in the card's own padding.
pub fn inline_loading(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .flex()
        .items_center()
        .justify_center()
        .child(spinner(pal))
        .into_any_element()
}

/// The countdown a retry control shows while a rate limit still holds.
///
/// The card-sized rows have no message of their own to read a reset from, so
/// they ask the store every frame: a stored reset that is still ahead becomes
/// the countdown, and a passed one (or no limit at all) leaves a live Retry.
pub fn pending_countdown(reset: Option<u64>, now: u64) -> Option<RetryCountdown> {
    reset
        .map(|reset| RetryCountdown::new(reset, now))
        .filter(|countdown| !countdown.is_ready())
}

/// The card-sized failure row: x-web's sentence with a Retry link, for a card
/// that has no room for the full centred state.
///
/// A rate limit recorded by `service::ratelimit` counts down here too, and the
/// link stays inert until the reset second has passed, so a card cannot spend
/// another request on a limit that is still holding.
pub fn inline_error(on_retry: ClickHandler, pal: Pal) -> AnyElement {
    let countdown = pending_countdown(service::ratelimit::reset(), service::ratelimit::now_secs());
    let label = countdown.map_or_else(|| String::from(RETRY_LABEL), RetryCountdown::label);
    let mut link = div()
        .id("inline-retry")
        .flex_shrink_0()
        .font_weight(weight::BOLD)
        .text_color(pal.accent)
        .child(label);
    link = match countdown {
        Some(_) => link.opacity(DISABLED_OPACITY),
        None => link
            .cursor_pointer()
            .hover(Styled::underline)
            .on_click(move |_, window, cx| on_retry(window, cx)),
    };
    // The countdown makes the link wider than a bare "Retry", so the sentence
    // takes what is left and wraps; the link keeps its intrinsic width so
    // "Retry in 1:22" never breaks across two lines.
    div()
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .flex()
        .items_center()
        .justify_between()
        .gap(space::SM())
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(div().flex_1().min_w_0().child(ERROR_SENTENCE.to_owned()))
        .child(link)
        .into_any_element()
}

/// The failure state: x-web's sentence above a blue Retry pill.
pub fn error_state(message: &str, on_retry: ClickHandler, pal: Pal) -> AnyElement {
    error_state_with(message, None, on_retry, pal)
}

/// The failure state with an optional countdown: a rate-limited page passes
/// one, and its pill renders inert until the countdown is ready (x-web halves
/// the opacity of a pill that cannot be pressed).
fn error_state_with(
    message: &str,
    countdown: Option<RetryCountdown>,
    on_retry: ClickHandler,
    pal: Pal,
) -> AnyElement {
    let ready = countdown.is_none_or(RetryCountdown::is_ready);
    let label = countdown.map_or_else(|| RETRY_LABEL.to_owned(), RetryCountdown::label);
    let pill = div()
        .id("retry-pill")
        .h(size::BUTTON())
        // x-web's pill: 16px padding, its 20px restart glyph, a 4px gap and the
        // label (live DOM: 97x36, children 550.9 + 20 and 574.9 + 39.2).
        .px(space::LG())
        .gap(space::XS())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .bg(pal.accent)
        .text_color(super::on_accent(pal))
        .with_text(type_scale::BODY())
        .font_weight(weight::BOLD)
        .when(ready, |el| {
            el.cursor_pointer()
                .hover(move |style| style.bg(pal.accent_hover))
                .on_click(move |_, window, cx| on_retry(window, cx))
        })
        .child(super::icon_el(
            super::Icon::Restart,
            super::on_accent(pal),
            space::XL(),
        ))
        .child(label);
    // x-web's error module: 20px above and below its sentence, 12px at the
    // sides, the sentence centred and the pill 20px under it (live DOM:
    // container padding 20px 12px, sentence box at +20, pill at +60).
    let state = div()
        .w_full()
        .px(space::MD())
        .py(space::XL())
        .flex()
        .flex_col()
        .items_center()
        .gap(space::XL())
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .text_center()
                .child(message.to_owned()),
        );
    if ready {
        state.child(pill)
    } else {
        state.child(pill.opacity(DISABLED_OPACITY))
    }
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        ERROR_SENTENCE, RATE_LIMIT_SENTENCE, RETRY_LABEL, RetryCountdown, pending_countdown,
    };

    #[test]
    fn the_failure_copy_is_the_bundles() {
        // Every string is an entry in x-web's served i18n bundle; the shared
        // error state draws exactly them on every routed list, Search's five
        // tabs included.
        assert_eq!(ERROR_SENTENCE, "Something went wrong. Try reloading.");
        assert_eq!(RETRY_LABEL, "Retry");
        assert_eq!(
            RATE_LIMIT_SENTENCE,
            "Rate limit exceeded. Please wait a few moments then try again."
        );
    }

    #[test]
    fn the_countdown_holds_the_pill_until_the_reset() {
        // One second before the reset: still inert, one second on the clock.
        let waiting = RetryCountdown::new(1_796_036_036, 1_796_036_035);
        assert_eq!(waiting.seconds_left(), 1);
        assert!(!waiting.is_ready());
        assert_eq!(waiting.label(), "Retry in 0:01");
        // At the reset the pill turns live and loses the count.
        let ready = RetryCountdown::new(1_796_036_036, 1_796_036_036);
        assert_eq!(ready.seconds_left(), 0);
        assert!(ready.is_ready());
        assert_eq!(ready.label(), RETRY_LABEL);
        // A clock past the reset is ready too, never negative.
        let late = RetryCountdown::new(1_796_036_036, 1_796_036_999);
        assert_eq!(late.seconds_left(), 0);
        assert!(late.is_ready());
        assert_eq!(late.label(), "Retry");
    }

    #[test]
    fn a_card_counts_down_only_while_the_stored_limit_holds() {
        // No 429 this run: the card's link is a live Retry.
        assert_eq!(pending_countdown(None, 1_796_036_000), None);
        // A recorded reset still ahead becomes the card's countdown.
        let waiting = pending_countdown(Some(1_796_036_090), 1_796_036_000)
            .expect("a pending limit has a countdown");
        assert_eq!(waiting.label(), "Retry in 1:30");
        assert!(!waiting.is_ready());
        // The same stored reset is a live Retry again once it has passed.
        assert_eq!(pending_countdown(Some(1_796_036_000), 1_796_036_000), None);
        assert_eq!(pending_countdown(Some(1_796_036_000), 1_796_036_500), None);
    }

    #[test]
    fn the_countdown_reads_as_minutes_and_seconds() {
        // X's longest window is 15 minutes; the label stays m:ss at every size.
        assert_eq!(
            RetryCountdown::new(1_796_037_000, 1_796_036_059).label(),
            "Retry in 15:41"
        );
        assert_eq!(
            RetryCountdown::new(1_796_036_096, 1_796_036_000).label(),
            "Retry in 1:36"
        );
        assert_eq!(
            RetryCountdown::new(1_796_036_060, 1_796_036_000).label(),
            "Retry in 1:00"
        );
        assert_eq!(
            RetryCountdown::new(1_796_036_059, 1_796_036_000).label(),
            "Retry in 0:59"
        );
    }
}
