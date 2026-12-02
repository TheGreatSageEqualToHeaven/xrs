//! One "Trends for you" row: category, bold topic, post count and the
//! overflow button.

use super::row_state::{self, RowState};
use super::{Claim, ClickHandler, format, trend_more_button};
use crate::data::Trend;
use crate::ui::focus::RowStops;
use crate::ui::nav::Route;
use crate::ui::theme::Pal;
use crate::ui::tokens::{WithTextStyle, size, space, type_scale, weight};
use gpui::Pixels;
use gpui::{AnyElement, App, ElementId, FocusHandle, Window, div, prelude::*};
use std::rc::Rc;

/// The route a trend row opens: the payload's own search query when it carries
/// one, else the printed name. Explore's list and the sidebar's card both go
/// through here, so a trend opens the same search from either place.
pub(crate) fn trend_route(trend: &Trend) -> Route {
    Route::Search(trend.search_query().to_owned())
}

/// The context line above a trend's topic, in x-web's shape: the trend's own
/// context when it already reads as one ("Politics · Trending", "Trending in
/// Germany"), otherwise the category with x-web's "Trending" suffix. A ranked
/// list (the Explore Trending tab) prefixes it with the trend's position,
/// "1 · Trending in Germany".
fn context_label(trend: &Trend) -> String {
    let context = match trend.category.as_deref() {
        Some(category) if category.contains('\u{00b7}') || category.starts_with("Trending") => {
            category.to_owned()
        }
        Some(category) => format!("{category} \u{00b7} Trending"),
        None => String::from("Trending"),
    };
    match trend.rank {
        0 => context,
        rank => format!("{rank} \u{00b7} {context}"),
    }
}

/// The "N posts" line, when the payload reported a count: the ranked rows of
/// the Trending tab carry none and x-web prints nothing there. Where it does
/// appear it reads "1,234 posts" — the full count with thousands separators
/// and the singular "1 post", as x-web's news rows do.
fn count_label(trend: &Trend) -> Option<String> {
    trend
        .post_count
        .map(|count| format::labeled_count(count, "post"))
}

/// A trend label as one line: x-web truncates a long name or context with an
/// ellipsis instead of wrapping, so any line break the payload carries becomes
/// a space before the single-line box ellipsises the rest.
fn one_line(text: &str) -> gpui::SharedString {
    gpui::SharedString::from(text.replace(['\n', '\r'], " "))
}

/// The row height x-web draws for one trend, by surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrendRowSize {
    /// A discovery card row and the Explore "For You" list: 62px.
    Compact,
    /// The Explore Trending tab's ranked rows: 66px (the DOM's cell offsets).
    Ranked,
}

impl TrendRowSize {
    /// Height in pixels.
    fn height(self) -> Pixels {
        match self {
            Self::Compact => size::TREND_ROW(),
            Self::Ranked => size::TREND_ROW_RANKED(),
        }
    }
}

/// Render one trend row. `size` picks x-web's row height for the surface;
/// `on_open` fires for a click anywhere except the overflow button.
///
/// `row` is the row's position in the page, which sets its place in the Tab
/// order: rows walk top to bottom however the page was assembled.
#[expect(
    clippy::too_many_arguments,
    reason = "a trend row carries its data, surface, handler, stop order and states"
)]
pub fn trend_row(
    id: (&'static str, usize),
    trend: &Trend,
    size: TrendRowSize,
    on_open: ClickHandler,
    pal: Pal,
    row: impl Into<RowStops>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let row = row.into();
    let claim = Claim::new();
    let handler = Rc::clone(&on_open);
    let open_claim = claim.clone();
    let category = context_label(trend);
    // The overflow button needs its own stable id so assistive tech and tests
    // can name it; the row's name plus its index is unique in the list.
    let more_id = ElementId::Name(format!("{}-more-{}", id.0, id.1).into());
    // Only a row X attached feedback choices to carries the menu: a list with
    // no choices (the legacy trends endpoint) has nothing the menu could send.
    let menu_trend = (!trend.feedback.is_empty()).then(|| trend.clone());
    let focus = crate::ui::focus::handle(cx, &format!("{}-{}", id.0, id.1), row.index(0));
    // The ⋯ button is the row's second tab stop, so Tab walks row → ⋯ → next.
    let more_focus = crate::ui::focus::handle(cx, &format!("{}-more-{}", id.0, id.1), row.index(1));
    let key_handler = Rc::clone(&on_open);
    let key_claim = claim.clone();
    let forced = row_state::forced();
    super::track_focus_ring(
        div()
            .id(id)
            .w_full()
            .flex()
            .items_center()
            .gap(space::SM())
            .px(space::LG())
            .py(space::SM())
            .min_h(size.height())
            // x-web's rows paint the light wash, not the 10% button hover:
            // a CDP mouse probe of the live trending tab reads
            // rgba(0,0,0,0.03) in light and rgba(255,255,255,0.03) in dark,
            // which is Pal::row_hover (r27). A held row deepens to the 12%
            // wash a held post row paints.
            .hover(move |style| style.bg(row_state::fill(pal, RowState::Hover)))
            .active(move |style| style.bg(row_state::fill(pal, RowState::Pressed)))
            .when_some(forced, |el, state| el.bg(row_state::fill(pal, state)))
            .on_click(move |_, window, app| {
                if !open_claim.take() {
                    handler(window, app);
                }
            })
            // A keyboard-focused row opens on Enter or Space, like x-web's
            // link cells; the ⋯ button claims the key first when it holds
            // focus, so the row does not also open.
            .on_key_down(move |event, window, app| {
                if super::activates(&event.keystroke.key) && !key_claim.take() {
                    key_handler(window, app);
                    // The page's Enter binding must not also open its
                    // j/k-selected row.
                    app.stop_propagation();
                }
            })
            .child(
                div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                // x-web leaves 2px between the context line and the trend name,
                // which makes an Explore trend cell 62px tall.
                .gap(space::XXS())
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(pal.fg_secondary)
                        .truncate()
                        .child(one_line(&category)),
                )
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .truncate()
                        .child(crate::ui::text::display(&trend.name)),
                )
                // The line exists only when X reports a volume: the ranked
                // "Trending" rows carry none (see `count_label`).
                .when_some(count_label(trend), |el, label| {
                    el.child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .truncate()
                            .child(label),
                    )
                }),
            )
            .when_some(menu_trend, |el, trend| {
                el.child(more_child(more_id, pal, claim, size, trend, &more_focus, window))
            }),
        Some(&focus),
        window,
        pal,
    )
    .into_any_element()
}

/// The row's ⋯ child: x-web puts the glyph on the row's first line.
#[expect(
    clippy::too_many_arguments,
    reason = "the caret needs its id, palette, claim, size, trend, focus and window"
)]
fn more_child(
    id: ElementId,
    pal: Pal,
    claim: Claim,
    size: TrendRowSize,
    trend: Trend,
    focus: &FocusHandle,
    window: &Window,
) -> AnyElement {
    // The text block is centred in the content box, so its top is 6 rows down
    // in a 66px ranked row and 4 in a 62px compact one; the ⋯ aligns with it.
    let top = match size {
        TrendRowSize::Ranked => space::XS() + space::XXS(),
        TrendRowSize::Compact => space::XS(),
    };
    div()
        .self_start()
        .mt(top)
        .child(trend_more_button(
            id,
            pal,
            claim,
            focus,
            window,
            move |anchor, position, _, cx| {
                crate::shell::trend_menu::open(&trend, anchor, position, cx);
            },
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{context_label, count_label, trend_route};
    use crate::data::Trend;
    use crate::ui::nav::Route;

    #[test]
    fn a_trend_label_stays_on_one_line() {
        use super::one_line;
        // A line break in a payload label becomes a space; the row's truncating
        // box turns whatever still overflows into an ellipsis.
        assert_eq!(
            one_line("Trending in\nGermany").as_ref(),
            "Trending in Germany"
        );
        assert_eq!(one_line("#SampleTag").as_ref(), "#SampleTag");
        assert_eq!(
            one_line("a long name that keeps going past the column").len(),
            "a long name that keeps going past the column".len()
        );
    }

    #[test]
    fn the_row_prints_the_count_only_when_x_reports_one() {
        // The Trending tab's ranked rows carry no volume, so no count line.
        let ranked = Trend {
            name: String::from("#SampleTag"),
            rank: 1,
            post_count: None,
            ..Trend::default()
        };
        assert_eq!(count_label(&ranked), None);
        // A reported volume prints in full with separators, and one is
        // singular, the style x-web's news rows use.
        let story = Trend {
            name: String::from("Hafenstadt"),
            post_count: Some(2733),
            ..Trend::default()
        };
        assert_eq!(count_label(&story).as_deref(), Some("2,733 posts"));
        let one = Trend {
            post_count: Some(1),
            ..Trend::default()
        };
        assert_eq!(count_label(&one).as_deref(), Some("1 post"));
    }

    #[test]
    fn the_context_line_is_the_payload_line_with_its_rank() {
        // x-web prints the payload's own context verbatim: a place line, a
        // category line and the "Only on X" one all come through unchanged,
        // with x-web's middot.
        for context in [
            "Trending in Germany",
            "Politics · Trending",
            "Only on X · Trending",
        ] {
            let trend = Trend {
                name: String::from("topic"),
                category: Some(String::from(context)),
                ..Trend::default()
            };
            assert_eq!(context_label(&trend), context);
        }
        // A bare category takes x-web's "· Trending" suffix.
        let bare = Trend {
            category: Some(String::from("Politics")),
            ..Trend::default()
        };
        assert_eq!(context_label(&bare), "Politics · Trending");
        // No context at all falls back to "Trending".
        let none = Trend::default();
        assert_eq!(context_label(&none), "Trending");
        // A ranked row prefixes its position; the sidebar's rank-less row
        // does not.
        let ranked = Trend {
            category: Some(String::from("Trending in Germany")),
            rank: 3,
            ..Trend::default()
        };
        assert_eq!(context_label(&ranked), "3 · Trending in Germany");
    }

    #[test]
    fn a_trend_opens_the_same_search_from_the_sidebar_and_explore() {
        // A trend whose payload carries a query different from its label (a
        // quoted phrase) opens that query, and a plain hashtag opens itself.
        let quoted = Trend {
            name: String::from("DeepSeek"),
            query: Some(String::from("\"deepseek\" V4.1")),
            ..Trend::default()
        };
        assert_eq!(
            trend_route(&quoted),
            Route::Search(String::from("\"deepseek\" V4.1"))
        );
        let hashtag = Trend {
            name: String::from("#SampleTag"),
            ..Trend::default()
        };
        assert_eq!(
            trend_route(&hashtag),
            Route::Search(String::from("#SampleTag"))
        );
        // The sidebar draws the row without its rank or post count; that must
        // not change the search the row opens.
        let mut sidebar_row = quoted.clone();
        sidebar_row.rank = 0;
        sidebar_row.post_count = None;
        assert_eq!(trend_route(&sidebar_row), trend_route(&quoted));
    }
}
