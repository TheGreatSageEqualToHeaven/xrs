//! The X tab bar: 53px tall, selected tab bold with a 4px accent underline,
//! equal-width tabs that scroll when there are many.

use super::SelectHandler;
use super::header::header_row;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::Pal;
use crate::ui::tokens::{
    self, WithTextStyle, alpha, icon as icon_size, size, space, type_scale, weight,
};
use gpui::{AnyElement, Pixels, div, prelude::*};
use std::rc::Rc;

/// At or below this many tabs the bar splits the width equally; beyond it the
/// bar scrolls horizontally (profile-style tab sets).
const MAX_EQUAL_TABS: usize = 4;

/// How far x-web's tab underline reaches past the label on each side: its bar
/// is the label plus 2px a side, never narrower than the 56px minimum
/// (profile-narrow.png: "Posts" plus its chevron is a 58px label row and a
/// 62px underline; home.png's "For you" keeps the 56px floor).
pub(crate) fn underline_overhang() -> Pixels {
    space::XXS()
}

/// Where a growing strip stops and how its selected bar is drawn.
#[derive(Clone, Copy)]
pub struct TabInsets {
    /// The strip's own right inset (x-web stops some strips short of the
    /// column's edge).
    pub right: Pixels,
    /// How far the selected bar sits inside its 12px-padded label box.
    pub bar: Pixels,
}

impl TabInsets {
    /// The inbox, lists and history strips: the bar is the label plus 2 a side
    /// (x-web's "Mentions" bar measured 67 in a 90px box).
    pub fn standard(right: Pixels) -> Self {
        Self {
            right,
            bar: size::TAB_BAR_INSET(),
        }
    }

    /// The strips whose bar is the label's own advance width (Home's timeline
    /// tabs and the Follow page's): the bar's inset equals the box's padding.
    pub fn label_advance(right: Pixels) -> Self {
        Self {
            right,
            bar: space::MD(),
        }
    }
}

/// The selected tab's underline width for a label this wide: the label plus
/// 2px a side, never narrower than the bar's 56px minimum.
#[cfg(test)]
fn underline_width(label: Pixels) -> Pixels {
    (label + underline_overhang() * 2.0).max(size::TAB_LABEL())
}

#[cfg(test)]
mod width_tests {
    use super::{underline_overhang, underline_width};
    use crate::ui::tokens::{size, space};
    use gpui::px;

    #[test]
    fn the_selected_tab_scrolls_just_into_view() {
        use super::selected_offset;
        use gpui::px;
        let cells = [px(80.0), px(90.0), px(70.0), px(60.0), px(100.0)];
        // Everything up to the third tab already fits in a 412 strip.
        for selected in 0..3 {
            assert_eq!(selected_offset(&cells, px(412.0), selected), px(0.0));
        }
        // The fourth ends at 300 and still fits; the fifth ends at 400.
        assert_eq!(selected_offset(&cells, px(412.0), 3), px(0.0));
        assert_eq!(selected_offset(&cells, px(412.0), 4), px(0.0));
        // A narrow strip scrolls each by just enough for the right edge.
        assert_eq!(selected_offset(&cells, px(200.0), 3), px(100.0));
        assert_eq!(selected_offset(&cells, px(200.0), 4), px(200.0));
        // It never scrolls past the strip's own end (200 of 400 content).
        assert_eq!(selected_offset(&cells, px(200.0), 4), px(200.0));
        assert_eq!(selected_offset(&[], px(200.0), 0), px(0.0));
        assert_eq!(selected_offset(&cells, px(0.0), 2), px(0.0));
    }

    #[test]
    fn the_arrow_keys_stop_at_the_strips_ends() {
        use super::step_clamped;
        // Two tabs step to each other and stop at either end.
        assert_eq!(step_clamped(0, 1, 2), 1);
        assert_eq!(step_clamped(1, 1, 2), 1);
        assert_eq!(step_clamped(1, -1, 2), 0);
        assert_eq!(step_clamped(0, -1, 2), 0);
        // More tabs (a strip with pinned list columns) walk one at a time and
        // clamp at the last.
        assert_eq!(step_clamped(0, 1, 4), 1);
        assert_eq!(step_clamped(2, 1, 4), 3);
        assert_eq!(step_clamped(3, 1, 4), 3);
        assert_eq!(step_clamped(2, -3, 4), 0);
        // Nothing to step in an empty strip.
        assert_eq!(step_clamped(3, 1, 0), 0);
        // A stale selection past the end starts from the last tab.
        assert_eq!(step_clamped(9, 1, 3), 2);
    }

    #[test]
    fn the_underline_is_the_label_plus_two_pixels_a_side() {
        assert_eq!(underline_overhang(), px(2.0));
        // Short labels keep x-web's 56px floor.
        assert_eq!(underline_width(px(16.0)), size::TAB_LABEL());
        assert_eq!(underline_width(px(50.0)), size::TAB_LABEL());
        // A label row wider than the floor grows by the 2px a side, which is
        // the 62px bar x-web draws under "Posts" and its chevron.
        assert_eq!(underline_width(px(58.0)), px(62.0));
        assert_eq!(underline_width(px(64.0)), px(68.0));
        assert_eq!(space::XXS(), px(2.0));
    }
}

/// The x offset that brings the selected tab into view, the minimal scroll
/// x-web's `ScrollSnap` list performs: nothing while the tab already fits, else
/// just far enough that its right edge meets the viewport, clamped to the
/// strip's own end. `cells` are the rendered widths in strip order.
pub(crate) fn selected_offset(cells: &[Pixels], viewport: Pixels, selected: usize) -> Pixels {
    if selected >= cells.len() || viewport <= Pixels::ZERO {
        return Pixels::ZERO;
    }
    let total: Pixels = cells.iter().copied().sum();
    let max = (total - viewport).max(Pixels::ZERO);
    let start: Pixels = cells.iter().take(selected).copied().sum();
    let end = start + cells[selected];
    if end <= viewport {
        Pixels::ZERO
    } else {
        (end - viewport).min(max)
    }
}

/// The tab `delta` steps from `selected`, clamped at the strip's ends: x-web's
/// arrow keys stop at the first and last tab instead of wrapping. An empty
/// strip has no tab, so the walk lands on zero.
pub(crate) fn step_clamped(selected: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let last = len - 1;
    let current = selected.min(last);
    if delta >= 0 {
        current.saturating_add(delta.unsigned_abs()).min(last)
    } else {
        current.saturating_sub(delta.unsigned_abs())
    }
}

/// One tab's label: the text plus an optional leading glyph, as x-web draws
/// the Bookmarks (bookmark) and Likes (heart) tabs.
#[derive(Debug, Clone, Copy)]
pub struct TabLabel<'a> {
    /// The tab's text.
    pub text: &'a str,
    /// The glyph drawn before the text, if the tab has one.
    pub icon: Option<Icon>,
}

impl<'a> TabLabel<'a> {
    /// A text-only tab.
    pub const fn text(text: &'a str) -> Self {
        Self { text, icon: None }
    }

    /// A tab whose label starts with a glyph.
    pub const fn with_icon(icon: Icon, text: &'a str) -> Self {
        Self {
            text,
            icon: Some(icon),
        }
    }
}

/// Render an X-style tab bar with a bottom hairline.
///
/// The selected label is bold in the foreground colour with a 4px rounded
/// accent underline exactly as wide as the label (never narrower than x-web's
/// 56px minimum); unselected labels are secondary. `on_select` receives the
/// clicked index.
pub fn tabs(
    id: &'static str,
    labels: &[&str],
    selected: usize,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    let items: Vec<TabLabel<'_>> = labels.iter().map(|label| TabLabel::text(label)).collect();
    tabs_with_icons(id, &items, selected, on_select, pal)
}

/// Render a tab bar whose tabs grow from their labels, as x-web's notifications
/// bar does.
///
/// x-web gives every tab `flex-grow: 1` over an auto basis, so the cells are
/// not equal: each label box is `max(56px, label + 24px)` and the free space
/// is shared out equally (measured on dom/notifications.html and the 1280
/// screenshot: "All" takes 283 of the 600px column and "Mentions" 317). The
/// underline is as wide as the label box, never narrower than 56px.
pub fn tabs_growing_labels(
    id: &'static str,
    labels: &[&str],
    selected: usize,
    insets: TabInsets,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    let items: Vec<TabLabel<'_>> = labels.iter().map(|label| TabLabel::text(label)).collect();
    tabs_growing(id, &items, selected, insets, on_select, pal)
}

/// The same growing bar for tabs that carry a leading glyph, as the History
/// page's Bookmarks and Likes tabs do.
pub fn tabs_growing_with_icons(
    id: &'static str,
    items: &[TabLabel<'_>],
    selected: usize,
    insets: TabInsets,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    tabs_growing(id, items, selected, insets, on_select, pal)
}

/// The label-grown bar with per-tab keyboard stops, for a strip whose page
/// walks it with Tab and Left/Right (the community strip). The cells and the
/// underline are exactly `tabs_growing_labels`'; each cell takes chrome's inset
/// square ring while the keyboard holds it.
#[expect(
    clippy::too_many_arguments,
    reason = "a strip needs its labels, selection, inset, stops, window, handler and palette"
)]
pub fn tabs_growing_labels_focused(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    insets: TabInsets,
    focuses: &[gpui::FocusHandle],
    window: &gpui::Window,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    let items: Vec<TabLabel<'_>> = labels.iter().map(|label| TabLabel::text(label)).collect();
    tabs_growing_in(
        id,
        &items,
        selected,
        insets,
        focuses,
        Some(window),
        on_select,
        pal,
    )
}

/// The shared growing bar behind the entry points above.
fn tabs_growing(
    id: &'static str,
    items: &[TabLabel<'_>],
    selected: usize,
    insets: TabInsets,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    tabs_growing_in(id, items, selected, insets, &[], None, on_select, pal)
}

/// The growing bar's body, with the optional per-tab stops.
#[expect(
    clippy::too_many_arguments,
    reason = "the bar is its labels, selection, its insets, stops, window, handler and palette"
)]
fn tabs_growing_in(
    id: &'static str,
    items: &[TabLabel<'_>],
    selected: usize,
    insets: TabInsets,
    focuses: &[gpui::FocusHandle],
    window: Option<&gpui::Window>,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    let TabInsets {
        right,
        bar: bar_inset,
    } = insets;
    let bar = div()
        .id(id)
        .flex()
        .h(header_row())
        .w_full()
        // x-web's strip stops short of a full-width column's right edge; the
        // caller measures that from the window (see layout::tab_strip_inset).
        .pr(right)
        .border_b_1()
        // x-web draws every tab strip's hairline in the divider grey (#EFF3F4
        // in light), not the darker field border.
        .border_color(pal.divider);
    bar.children(items.iter().enumerate().map(|(ix, item)| {
        growing_label_item(
            ix,
            *item,
            ix == selected,
            bar_inset,
            focuses.get(ix),
            window,
            &on_select,
            pal,
        )
    }))
    .into_any_element()
}

/// One label-grown tab: the padded label box sits centred in the cell and the
/// underline hugs it, as wide as the box.
#[expect(
    clippy::too_many_arguments,
    reason = "one tab carries its label, state, stop, window, handler and palette"
)]
fn growing_label_item(
    ix: usize,
    item: TabLabel<'_>,
    is_selected: bool,
    bar_inset: Pixels,
    focus: Option<&gpui::FocusHandle>,
    window: Option<&gpui::Window>,
    on_select: &SelectHandler,
    pal: Pal,
) -> AnyElement {
    let handler = Rc::clone(on_select);
    let cell = div()
        .id(("growing-label-tab", ix))
        // Equal shares of the free space, but each tab's basis is its own label.
        .flex_grow(1.0)
        .flex_shrink_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        // An Explore tab is a link on x-web and keeps its 10% hover wash while
        // held (a CDP press probe reads rgba(15, 20, 25, 0.1) both hovering and
        // pressed, in light and dark); only the For you/Following buttons of
        // the home strip deepen to 20%, so this bar has no press state.
        .on_click(move |_, window, app| handler(ix, window, app))
        .child(
            div()
                .relative()
                .h_full()
                // The cell grows from the label alone, with x-web's 12px a
                // side; the 56px floor belongs to the underline, not the cell
                // ("All" takes 278 of x.com's 598 and "Mentions" 320).
                .px(space::MD())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(label_row(item, is_selected, pal))
                // x-web's underline is the label plus 2px a side, never
                // narrower than 56px - not the whole padded label box, which
                // is what the cell's basis uses. Ten pixels off each side
                // turns the box (label + 24) into the bar (label + 4).
                .when(is_selected, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .px(bar_inset)
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .w_full()
                                    .min_w(size::TAB_LABEL())
                                    .h(size::TAB_UNDERLINE())
                                    .rounded(tokens::radius::SM())
                                    .bg(pal.accent),
                            ),
                    )
                }),
        );
    // The focused tab takes chrome's inset square ring, the same ring the
    // Home strip's tabs draw, so the label and underline keep their place.
    match (focus, window) {
        (Some(focus), Some(window)) => {
            super::track_focus_ring_inset(cell, Some(focus), window, pal).into_any_element()
        }
        _ => cell.into_any_element(),
    }
}

/// Render a tab bar whose labels may carry a leading glyph, as the Bookmarks
/// history tabs do.
pub fn tabs_with_icons(
    id: &'static str,
    items: &[TabLabel<'_>],
    selected: usize,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    tab_bar(id, items, selected, on_select, pal)
}

/// The look of one bar: palette and scroll behaviour.
#[derive(Clone, Copy)]
struct BarStyle {
    pal: Pal,
    scrollable: bool,
}

/// The shared bar renderer behind every tab bar.
fn tab_bar(
    id: &'static str,
    items: &[TabLabel<'_>],
    selected: usize,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    let scrollable = items.len() > MAX_EQUAL_TABS;
    let bar = div()
        .id(id)
        .flex()
        .h(header_row())
        // A strip keeps its height when a column above it grows: the page
        // column is a flex column, and without this the bar gives up rows
        // (the people page's search field used to squeeze it by 7px).
        .flex_shrink_0()
        .w_full()
        .border_b_1()
        // x-web draws every tab strip's hairline in the divider grey (#EFF3F4
        // in light), not the darker field border.
        .border_color(pal.divider);
    let bar = if scrollable {
        bar.overflow_x_scroll()
    } else {
        bar
    };
    let style = BarStyle { pal, scrollable };
    bar.children(
        items
            .iter()
            .enumerate()
            .map(|(ix, item)| tab_item(ix, *item, ix == selected, &on_select, &style)),
    )
    .into_any_element()
}

/// One tab: label vertically centred, underline flush to the bottom edge.
fn tab_item(
    ix: usize,
    item: TabLabel<'_>,
    is_selected: bool,
    on_select: &SelectHandler,
    style: &BarStyle,
) -> AnyElement {
    let BarStyle { pal, scrollable } = *style;
    let handler = Rc::clone(on_select);
    let mut tab = div()
        .id(("tab", ix))
        .relative()
        .flex()
        .h_full()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        // x-web deepens a tab's 10% hover wash to 20% while held.
        .active(move |style| style.bg(tokens::with_alpha(pal.fg, alpha::PRESSED_WASH)))
        .on_click(move |_, window, app| handler(ix, window, app));
    tab = if scrollable {
        // x-web's wider strips grow from their labels instead of splitting
        // the row equally: every tab is `flex: 1 0 auto` with a 56px floor, so
        // the labels keep their own widths and the free space is shared out
        // (live 480 search strip: grow 1, shrink 0, basis auto, min-width 56).
        // When the labels already fill the row, grow has nothing to add and
        // the strip scrolls.
        tab.min_w(size::TAB_MIN())
            .flex_grow(1.0)
            .flex_shrink_0()
            .flex_basis(gpui::Length::Auto)
    } else {
        tab.flex_1()
    };
    // Label-sized underline: the label box keeps x-web's 56px minimum, so the
    // accent line hugs the text instead of the whole tab.
    tab.child(
        div()
            .relative()
            .h_full()
            .min_w(size::TAB_LABEL())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(label_row(item, is_selected, pal))
            .when(is_selected, |el| el.child(underline_bar(pal))),
    )
    .into_any_element()
}

/// The 4px accent underline of the selected tab, anchored to the bottom of the
/// nearest positioned ancestor.
fn underline_bar(pal: Pal) -> AnyElement {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(size::TAB_UNDERLINE())
        .bg(pal.accent)
        .rounded(tokens::radius::SM())
        .into_any_element()
}

/// The glyph and text of one label, coloured by the tab's state.
fn label_row(item: TabLabel<'_>, is_selected: bool, pal: Pal) -> AnyElement {
    let color = if is_selected {
        pal.fg
    } else {
        pal.fg_secondary
    };
    div()
        .flex()
        .items_center()
        .gap(space::SM())
        .when_some(item.icon, |el, icon| {
            el.child(icon_el(icon, color, icon_size::BADGE()))
        })
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(if is_selected {
                    weight::BOLD
                } else {
                    weight::REGULAR
                })
                .text_color(color)
                .child(item.text.to_owned()),
        )
        .into_any_element()
}

/// Render a content-sized tab bar with a bottom hairline.
///
/// x-web grows these tabs from their labels plus 16px of padding instead of
/// splitting the row equally, and lets the bar scroll when the labels are wider
/// than the column (the Explore page at 480px clips its "Entertainment" tab).
/// The selected label is bold with a 4px accent underline exactly as wide as
/// the label (never narrower than 56px).
#[expect(
    clippy::too_many_arguments,
    reason = "a tab bar needs its labels, stops, window, handler and palette"
)]
pub fn growing_tabs(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    height: Pixels,
    focuses: &[gpui::FocusHandle],
    scroll: Option<&gpui::ScrollHandle>,
    window: &gpui::Window,
    on_select: SelectHandler,
    pal: Pal,
) -> AnyElement {
    let bar = div()
        .id(id)
        // The caller passes the content height; the hairline sits below it, so
        // a 46px Explore strip really is 47 rows with the divider on the last.
        .h(height + size::HAIRLINE())
        .w_full()
        // A tab bar keeps x-web's 53px even beside a scrolling list.
        .flex_shrink_0()
        .flex()
        .overflow_x_scroll()
        .border_b_1()
        // x-web draws every tab strip's hairline in the divider grey (#EFF3F4
        // in light), not the darker field border.
        .border_color(pal.divider);
    let bar = match scroll {
        Some(handle) => bar.track_scroll(handle),
        None => bar,
    };
    bar.children(labels.iter().enumerate().map(|(ix, label)| {
        growing_tab(
            ix,
            label,
            ix == selected,
            // x-web's tablist has a roving tabindex: only the selected tab is
            // a Tab stop, so Tab leaves the strip for the panel's first row
            // (the arrows still move focus between tabs).
            focuses.get(ix).filter(|_| ix == selected),
            window,
            &on_select,
            pal,
        )
    }))
    .into_any_element()
}

/// The rendered width of each tab cell: x-web's tab is the label plus 16px a
/// side, with a 56px floor, and the selected label is bold (so it is wider).
pub(crate) fn label_cells(labels: &[&str], selected: usize, window: &gpui::Window) -> Vec<Pixels> {
    labels
        .iter()
        .enumerate()
        .map(|(ix, label)| {
            let mut style = window.text_style();
            style.font_size = type_scale::BODY().size.into();
            style.font_weight = if ix == selected {
                weight::BOLD
            } else {
                weight::REGULAR
            };
            let run = style.to_run(label.len());
            let width = window
                .text_system()
                .shape_text(
                    (*label).into(),
                    style.font_size.to_pixels(window.rem_size()),
                    &[run],
                    None,
                    None,
                )
                .map_or(Pixels::ZERO, |lines| {
                    lines.iter().fold(Pixels::ZERO, |widest, line| {
                        widest.max(line.size(Pixels::ZERO).width)
                    })
                });
            width.max(size::TAB_LABEL()) + space::LG() * 2.0
        })
        .collect()
}

/// One content-sized tab: label centred, underline flush to the bottom edge.
///
/// The label is centred in the whole strip and the underline is an absolute
/// child anchored to the bottom, so the selected tab's label sits exactly
/// where x-web's does (its cap top 21px below the strip's top, measured on
/// explore.png/explore-narrow.png) instead of centring in the strip minus the
/// underline's 4px.
#[expect(
    clippy::too_many_arguments,
    reason = "one tab carries its stop, window, handler and palette"
)]
fn growing_tab(
    ix: usize,
    label: &str,
    selected: bool,
    focus: Option<&gpui::FocusHandle>,
    window: &gpui::Window,
    on_select: &SelectHandler,
    pal: Pal,
) -> AnyElement {
    let handler = Rc::clone(on_select);
    let text_color = if selected { pal.fg } else { pal.fg_secondary };
    div()
        .id(("growing-tab", ix))
        .flex_grow(1.0)
        // The labels keep their width and overflow the bar when the column is
        // narrower than the set; shrinking them would squash the text.
        .flex_shrink_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        // The padding belongs to the tab, not to the label box: the underline
        // inside it is exactly as wide as the label, x-web's width.
        .px(space::LG())
        .hover(move |style| style.bg(pal.hover))
        // x-web deepens a tab's 10% hover wash to 20% while held.
        .active(move |style| style.bg(tokens::with_alpha(pal.fg, alpha::PRESSED_WASH)))
        .on_click(move |_, window, app| handler(ix, window, app))
        .child(super::track_focus_ring(
            div()
                .relative()
                .h_full()
                .min_w(size::TAB_LABEL())
                .flex()
                .flex_col()
                .items_center()
                // x-web anchors the label's 20px line box 16px above the
                // strip's bottom (its tab box is taller than the 46px Explore
                // strip and overflows above it), which is what puts the cap
                // top 32px above the hairline at every strip height. Centring
                // the line in the strip instead is 3px low on Explore's short
                // strip, so the line is bottom-anchored with that 16px gap.
                .justify_end()
                .pb(space::LG())
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(if selected {
                            weight::BOLD
                        } else {
                            weight::REGULAR
                        })
                        .text_color(text_color)
                        .child(label.to_owned()),
                )
                .when(selected, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(size::TAB_UNDERLINE())
                            .rounded(tokens::radius::SM())
                            .bg(pal.accent),
                    )
                }),
            focus,
            window,
            pal,
        ))
        .into_any_element()
}
