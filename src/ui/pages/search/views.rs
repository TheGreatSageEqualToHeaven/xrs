//! The rows a search tab draws: posts, people, media and lists.

use std::rc::Rc;

use gpui::{
    AnyElement, Entity, HighlightStyle, InteractiveText, ObjectFit, Rgba, StyledText, div, img,
    prelude::*,
};

use crate::data::{List, User};
use crate::service::{self, Feed};
use crate::ui::components::avatar::{avatar, verified_badge};
use crate::ui::components::button::follow_handler;
use crate::ui::components::format::{self, noun};
use crate::ui::components::media_grid::{self, GridCell, MEDIA_COLUMNS};
use crate::ui::components::post::post_row_at;
use crate::ui::components::rich_text;
use crate::ui::components::user_cell::user_cell_dense;
use crate::ui::components::{Claim, ClickHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, RowFn};
use crate::ui::theme::Pal;

use crate::ui::components::status;
use crate::ui::tokens::{
    WithTextStyle, avatar as avatar_size, icon as icon_size, radius, size, space, type_scale,
    weight,
};

/// How many facepile avatars a list row shows, like x-web.
const LIST_FACE_COUNT: usize = 3;

/// The Lists row's own Tab stop, first in its row band.
pub(super) const LIST_ROW_SLOT: isize = 0;
/// The + pill's stop, right after the row, so Tab walks row -> pill -> next
/// row.
pub(super) const LIST_PILL_SLOT: isize = 1;

/// What a list row's subscribe button explains instead of subscribing.
const SUBSCRIBE_UNAVAILABLE: &str = "Subscribing to lists is not supported yet";

/// Rows for the accounts of a People search page.
pub(super) fn user_rows(feed: &Entity<Feed>, p: Pal, empty: EmptyFn) -> RowFn {
    let feed = feed.clone();
    let retry = retry_handler(feed.clone());
    Rc::new(move |ix, window, cx| {
        // The row is cloned first: the cell needs the app mutably for its
        // focus handle, which a live feed borrow would not allow.
        let user = feed.read(cx).users().get(ix).cloned();
        let Some(user) = user else {
            let state = feed.read(cx);
            return search_footer(state, p, &retry, &empty);
        };
        // The store carries a follow made from any other view, so the pill
        // here agrees with the profile header.
        let shown = service::follow_store::render(&user, cx);
        let open = profile_open(&shown.screen_name);
        let follow = follow_handler(&shown);
        // Search People uses the dense cell: x-web draws those rows on
        // 15/18 lines (see user_cell_dense).
        user_cell_dense(
            ("search-person", ix),
            &shown,
            true,
            true,
            open,
            follow,
            p,
            ix,
            window,
            cx,
        )
    })
}

/// Rows for the lists of a Lists search page.
pub(super) fn list_rows(feed: &Entity<Feed>, p: Pal, empty: EmptyFn) -> RowFn {
    let feed = feed.clone();
    let retry = retry_handler(feed.clone());
    Rc::new(move |ix, window, cx| {
        // The list is cloned first: the row needs the app mutably for its
        // focus handles, which a live feed borrow would not allow.
        let list = feed.read(cx).lists().get(ix).cloned();
        if let Some(list) = list {
            list_row(ix, &list, p, window, cx)
        } else {
            let state = feed.read(cx);
            search_footer(state, p, &retry, &empty)
        }
    })
}

/// Rows of the Media tab: the shared three-column grid, each cell opening the
/// post's media in the viewer.
pub(super) fn media_rows(feed: &Entity<Feed>, p: Pal, empty: EmptyFn) -> RowFn {
    let feed = feed.clone();
    let retry = retry_handler(feed.clone());
    let handler = feeds::feed_action_handler(&feed);
    Rc::new(move |ix, window, cx| {
        let cells = media_cells_from(feed.read(cx));
        let start = ix.saturating_mul(MEDIA_COLUMNS);
        if start >= cells.len() {
            let state = feed.read(cx);
            return search_footer(state, p, &retry, &empty);
        }
        // Every cell is a stop of its row, so Tab walks the grid and Enter
        // opens the viewer (the cell's own click).
        let stops: Vec<gpui::FocusHandle> = (0..MEDIA_COLUMNS)
            .map(|offset| {
                crate::ui::focus::handle(
                    cx,
                    &format!("search-media-{ix}-{offset}"),
                    media_cell_stop(ix, offset),
                )
            })
            .collect();
        media_grid::grid_row(
            "search-media",
            &cells[start..],
            start,
            &handler,
            p,
            crate::prefs::hide_sensitive(cx),
            &stops,
            window,
        )
    })
}

/// The Media grid's cells take the end of their row band: the first three
/// slots belong to the post rows (a row and its six actions), so a grid cell
/// can never share an index with a Top/Latest row.
pub(super) const MEDIA_CELL_SLOT: isize = 7;

/// The stop of the Media grid's `offset`th cell of `row`. A row owns three
/// consecutive stops, so Tab walks a row's cells and then the next row.
pub(super) fn media_cell_stop(row: usize, offset: usize) -> isize {
    crate::ui::focus::row_index(row, MEDIA_CELL_SLOT + offset.cast_signed())
}

/// Every media item of the loaded results, in feed order.
pub(super) fn media_cells_from(feed: &Feed) -> Vec<GridCell> {
    media_grid::cells_from_posts(feed.posts())
}

/// The number of grid rows the Media tab renders right now.
pub(super) fn media_row_count(feed: &Feed) -> usize {
    media_grid::row_count(media_cells_from(feed).len(), feeds::is_pending(feed))
}

/// Rows for a post tab. The query is bold inside each post's text, which is
/// how x-web marks the words a search matched.
pub(super) fn post_rows_highlighted(
    feed: &Entity<Feed>,
    query: String,
    p: Pal,
    empty: EmptyFn,
    relevance: Option<super::relevance::AnswerHandler>,
) -> RowFn {
    let feed_for_rows = feed.clone();
    let retry = retry_handler(feed.clone());
    let handler = feeds::feed_action_handler(feed);
    Rc::new(move |ix, window, cx| {
        // The post is cloned first: the row needs the app mutably for the
        // focus handles on its action buttons.
        let post = feed_for_rows.read(cx).posts().get(ix).cloned();
        let Some(post) = post else {
            let state = feed_for_rows.read(cx);
            return search_footer(state, p, &retry, &empty);
        };
        let shown = service::store::render(&post, cx);
        let handler = Rc::clone(&handler);
        let row = rich_text::with_search_term(Some(&query), || {
            post_row_at(&shown, p, handler, ix, false, window, cx)
        });
        // The page's own relevance entry sits after the posts that came
        // before it in X's instruction list, so the row is drawn where X put
        // it rather than pinned under the first result.
        let question = feed_for_rows.read(cx).relevance().cloned();
        let after = feed_for_rows.read(cx).relevance_after();
        let total = feed_for_rows.read(cx).posts().len();
        let Some((question, answer)) = question.zip(relevance.clone()) else {
            return row;
        };
        let before = after == ix;
        let behind = after >= total && ix + 1 == total;
        if !before && !behind {
            return row;
        }
        let bar = relevance_bar(
            p,
            &question,
            question_chip(&question, Rc::clone(&answer), false),
            question_chip(&question, answer, true),
        );
        let column = div().w_full().flex().flex_col();
        if before {
            column.child(bar).child(row).into_any_element()
        } else {
            column.child(row).child(bar).into_any_element()
        }
    })
}

/// One of the question's two chips: `No` (the red cross) or `Yes` (the green
/// check), each posting its own endpoint.
fn question_chip(
    question: &crate::data::RelevancePrompt,
    answer: super::relevance::AnswerHandler,
    yes: bool,
) -> ClickHandler {
    let question = question.clone();
    Rc::new(move |window: &mut gpui::Window, cx: &mut gpui::App| {
        let choice = if yes {
            super::relevance::Relevance::Yes
        } else {
            super::relevance::Relevance::No
        };
        answer(&question, choice, window, cx);
    })
}

/// x-web's relevance row where the Top page carried it: the 15px secondary
/// question, then the No/Yes chips (red cross, green check). Each chip posts
/// the answer to the endpoint the question named.
fn relevance_bar(
    p: Pal,
    question: &crate::data::RelevancePrompt,
    no: ClickHandler,
    yes: ClickHandler,
) -> AnyElement {
    div()
        .id("search-relevance")
        .w_full()
        .px(space::LG())
        .py(space::MD())
        .border_b_1()
        .border_color(p.divider)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(space::SM())
        .child(
            common::text(div(), type_scale::BODY())
                .flex_1()
                .min_w_0()
                .text_color(p.fg_secondary)
                .child(question.title.clone()),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(space::SM())
                .child(relevance_chip(
                    "search-relevance-no",
                    &question.no_text,
                    Icon::Close,
                    p.destructive,
                    p,
                    no,
                ))
                .child(relevance_chip(
                    "search-relevance-yes",
                    &question.yes_text,
                    Icon::Check,
                    p.repost,
                    p,
                    yes,
                )),
        )
        .into_any_element()
}

/// One outlined relevance chip: a 32px pill, 1px border, 15px label in the
/// answer's colour and its glyph after the text, as x-web draws them.
fn relevance_chip(
    id: &'static str,
    label: &str,
    icon: Icon,
    color: Rgba,
    p: Pal,
    on_click: ClickHandler,
) -> AnyElement {
    // x-web's chip is 32 tall, 15px in on the label side and 12px on the icon
    // side (DOM: padding 0 12 0 15), so "No" is 69 wide and "Yes" 73; our
    // bigger label and icon metrics make each 2-3px wider at the same insets.
    div()
        .id(id)
        .h(size::BUTTON_SMALL())
        .pl(size::RELEVANCE_CHIP_PAD())
        .pr(space::MD())
        .rounded(radius::PILL())
        .border_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .gap(space::XS())
        .hover(move |style| style.bg(p.hover))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(
            // x-web draws the label at 15px; our font fallback needs 14.5 to
            // land both pills on x-web's 69/73 widths (see CHIP_LABEL).
            common::text(div(), type_scale::CHIP_LABEL())
                .text_color(color)
                .child(label.to_owned()),
        )
        .child(icon_el(icon, color, icon_size::FEEDBACK_CHIP()))
        .into_any_element()
}

/// One list result, laid out like X's: the thumbnail, the name with its member
/// count, the owner under it and the Subscribe affordance.
///
/// The row is a Tab stop of its own and its + pill the next one, so a
/// keyboard can walk the results and open one; the row rings square like the
/// People rows ([`LIST_ROW_SLOT`], [`LIST_PILL_SLOT`]).
fn list_row(
    ix: usize,
    list: &List,
    p: Pal,
    window: &gpui::Window,
    cx: &mut gpui::App,
) -> AnyElement {
    let members = format!(
        " · {} {}",
        format::full_count(list.member_count),
        noun(list.member_count, "member"),
    );
    let claim = Claim::new();
    let open_claim = claim.clone();
    // The same list can sit in two results at once, so the focus keys carry
    // the row's own id: the copies are different stops and only the one Tab
    // reached rings.
    let id: gpui::ElementId = ("search-list", ix).into();
    let key = format!("{id:?}");
    let focus = crate::ui::focus::handle(
        cx,
        &format!("search-list-{key}"),
        crate::ui::focus::row_index(ix, LIST_ROW_SLOT),
    );
    let pill_focus = crate::ui::focus::handle(
        cx,
        &format!("search-list-plus-{key}"),
        crate::ui::focus::row_index(ix, LIST_PILL_SLOT),
    );
    let list_id = list.id.clone();
    let open: ClickHandler = Rc::new(move |_, cx| nav::navigate(cx, Route::List(list_id.clone())));
    // A row in a list rings from the inside: an outline drawn outside the
    // cell never paints (the list clips it at the cell's own edge), which is
    // why x-web's row ring is an inset shadow. The tab strip rings the same
    // way.
    crate::ui::components::track_focus_ring_inset(
        div()
            .id(id)
            .w_full()
            .flex()
            .items_center()
            .gap(space::LG())
            .px(space::LG())
            .py(space::MD())
            .min_h(space::XXL() + avatar_size::LG())
            // A live Lists row reads rgba(0,0,0,0.03) under the pointer and keeps
            // that wash while held: it is the row tint, not a button's 10%.
            .hover(move |style| style.bg(p.row_hover))
            .on_click(move |_, window, app| {
                // Enter/Space on the focused row opens the list. A press on
                // the + pill (mouse or keyboard) claims the click first, so
                // it opens nothing behind the toast it shows.
                if !open_claim.take() {
                    open(window, app);
                }
            })
            .child(list_thumbnail(list, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    // x-web starts the text at the thumbnail's top (12 from
                    // the row's top) instead of centring the two lines in the row:
                    // the name's line box begins at 119, not 123.
                    .min_h(avatar_size::LG())
                    .gap(space::XS())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::XXS())
                            .child(
                                common::text(div(), type_scale::BODY())
                                    .flex_shrink(1.0)
                                    .min_w_0()
                                    .font_weight(weight::BOLD)
                                    .truncate()
                                    .child(crate::ui::text::display(&list.name)),
                            )
                            .when(list.is_private, |el| {
                                el.child(icon_el(Icon::Lock, p.fg_secondary, icon_size::BADGE()))
                            })
                            // The count gives way before the name when the
                            // row is narrow (480 at 150% leaves ~20px for a
                            // name if the count keeps its full width).
                            .child(
                                common::text(div(), type_scale::CAPTION())
                                    .flex_shrink(1.0)
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.fg_secondary)
                                    .child(members),
                            ),
                    )
                    .child(list_second_line(list, p)),
            )
            .child(subscribe_button(p, &pill_focus, claim, window)),
        Some(&focus),
        window,
        p,
    )
    .into_any_element()
}
/// The second line: x-web prints the followers sentence over a facepile when
/// the payload carries one, and otherwise the owner's account row.
fn list_second_line(list: &List, p: Pal) -> AnyElement {
    if !list.followers_context.is_empty() && !list.faces.is_empty() {
        let mut line = div().flex().items_center().gap(space::XS());
        let faces = list
            .faces
            .iter()
            .filter(|url| crate::data::models::image_url_allowed(url).is_some());
        for (ix, url) in faces.take(LIST_FACE_COUNT).enumerate() {
            let mut face = img(url.to_owned())
                .size(avatar_size::XXS())
                .flex_shrink_0()
                .rounded(radius::PILL())
                .object_fit(ObjectFit::Cover);
            if ix > 0 {
                // x-web overlaps the 16px faces by 4px.
                face = face.ml(-space::FACE_OVERLAP());
            }
            line = line.child(face);
        }
        return line
            .child(
                common::text(div(), type_scale::CAPTION())
                    .flex_1()
                    .min_w_0()
                    .text_color(p.fg_secondary)
                    .truncate()
                    .child(list.followers_context.clone()),
            )
            .into_any_element();
    }
    list_owner(&list.owner, p)
}

/// The list's owner in a search row: their 16px avatar, bold name, verified
/// badge and handle, all at x-web's caption size.
fn list_owner(owner: &User, p: Pal) -> AnyElement {
    if owner.screen_name.is_empty() {
        return div().into_any_element();
    }
    div()
        .flex()
        .items_center()
        .gap(space::XS())
        .child(avatar(owner, avatar_size::TINY(), p))
        .child(
            common::text(div(), type_scale::CAPTION())
                .flex_shrink_0()
                .font_weight(weight::BOLD)
                .child(crate::ui::text::display(&owner.name)),
        )
        .when_some(verified_badge(owner, p), ParentElement::child)
        .child(
            common::text(div(), type_scale::CAPTION())
                .flex_1()
                .min_w_0()
                .text_color(p.fg_secondary)
                .truncate()
                .child(format!(
                    "@{}",
                    crate::ui::text::sanitize(&owner.screen_name)
                )),
        )
        .into_any_element()
}

/// The black circle X puts at the end of a list row to subscribe to it. The
/// client has no list write path yet, so it explains that instead.
///
/// The + is the row's second Tab stop: Tab lands on it after the row and
/// Enter/Space presses it. Its press claims the click, so the row behind it
/// does not open as well.
fn subscribe_button(
    p: Pal,
    focus: &gpui::FocusHandle,
    claim: Claim,
    window: &gpui::Window,
) -> AnyElement {
    let mouse_claim = claim.clone();
    // The Lists "+" is the inverted pill in its round form, so it takes the
    // Follow pill's resting, hover and held fills (Pal::inverted*), and the
    // glyph is the page colour cut out of it.
    let pill = div()
        .id("list-subscribe")
        .size(size::BUTTON_SMALL())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .bg(p.inverted)
        .hover(move |style| style.bg(p.inverted_hover))
        .active(move |style| style.bg(p.inverted_pressed))
        .on_click(move |_, _, cx| {
            mouse_claim.set();
            crate::shell::toast::show_message(cx, SUBSCRIBE_UNAVAILABLE);
        })
        .child(icon_el(Icon::Plus, p.bg, icon_size::BADGE()));
    crate::ui::components::track_focus_ring(
        div()
            .flex()
            .child(pill)
            .on_key_down(move |event: &gpui::KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    claim.set();
                    crate::shell::toast::show_message(cx, SUBSCRIBE_UNAVAILABLE);
                }
            }),
        Some(focus),
        window,
        p,
    )
    .into_any_element()
}
/// The 48px square list thumbnail: its banner, or the lists glyph without one.
/// x-web rounds it to 12px (measured on the live Lists tab), one step above
/// the 8px card-thumb corner.
fn list_thumbnail(list: &List, p: Pal) -> AnyElement {
    let side = avatar_size::LG();
    let corner = radius::THUMB();
    let banner = list
        .thumbnail_url
        .as_deref()
        .and_then(crate::data::models::image_url_allowed);
    let Some(url) = banner else {
        return div()
            .size(side)
            .flex_shrink_0()
            .rounded(corner)
            .bg(p.bg_tertiary)
            .flex()
            .items_center()
            .justify_center()
            .child(icon_el(Icon::Lists, p.fg_secondary, icon_size::SM()))
            .into_any_element();
    };
    div()
        .size(side)
        .flex_shrink_0()
        .rounded(corner)
        .overflow_hidden()
        .bg(p.bg_tertiary)
        .child(
            img(url.to_owned())
                .size_full()
                .rounded(corner)
                .object_fit(ObjectFit::Cover),
        )
        .into_any_element()
}

/// The footer a search tab shows: a failed *next* page keeps the rows on
/// screen and shows x-web's inline Retry row, an empty failed page takes the
/// centred error, a spinner shows while a page is in flight, else the tab's
/// empty state.
fn search_footer(feed: &Feed, p: Pal, retry: &ClickHandler, empty: &EmptyFn) -> AnyElement {
    if feed.error().is_some() {
        if feeds::inline_page_error(loaded_rows(feed)) {
            status::inline_error(Rc::clone(retry), p)
        } else {
            status::error_state(status::ERROR_SENTENCE, Rc::clone(retry), p)
        }
    } else if feed.is_loading() || feed.is_loading_more() {
        status::loading_state(p)
    } else {
        empty()
    }
}

/// The rows the tab already shows; any of them means a failed page is a
/// failed *next* page.
fn loaded_rows(feed: &Feed) -> usize {
    feed.posts().len() + feed.users().len() + feed.lists().len() + feed.notifications().len()
}

/// A retry handler: after a failed next page it re-requests that page's cursor
/// (the feed keeps it until a page lands), and after a first page that never
/// loaded it starts the page again.
fn retry_handler(feed: Entity<Feed>) -> ClickHandler {
    Rc::new(move |_, cx| {
        feed.update(cx, |feed, cx| {
            let action = feeds::retry_action(loaded_rows(feed));
            match action {
                feeds::RetryAction::LoadMore => feed.load_more(cx),
                feeds::RetryAction::Refresh => feed.refresh(cx),
            }
        });
    })
}

/// A handler that opens an account's profile.
fn profile_open(screen_name: &str) -> ClickHandler {
    let handle = screen_name.to_owned();
    Rc::new(move |_, cx| nav::navigate(cx, Route::Profile(handle.clone())))
}

/// What a tab says when it loaded nothing: x-web's bold headline over the
/// hint, in a 350px block centred in the column and left-aligned inside it.
pub(super) fn empty_state(
    p: Pal,
    headline: &str,
    hint: &str,
    on_settings: ClickHandler,
) -> EmptyFn {
    let headline = headline.to_owned();
    let hint = hint.to_owned();
    Rc::new(move || {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(size::EMPTY_BLOCK())
                    // x-web's headline ink starts 39 rows under the tab divider
                    // (145 in the Dim 1280 shot); our title's ink sits 2 higher
                    // in its line box, so the block starts 2 rows sooner.
                    .pt(space::XXXL() - space::XXS())
                    .flex()
                    .flex_col()
                    // x-web leaves 8px between the headline and the hint and
                    // draws the headline at weight 800 (DOM at 1280).
                    .gap(space::SM())
                    .child(
                        common::text(div(), type_scale::EMPTY_TITLE())
                            .font_weight(weight::HEAVY)
                            .child(headline.clone()),
                    )
                    .child(hint_block(&hint, p, Rc::clone(&on_settings))),
            )
            .into_any_element()
    })
}
/// The hint under the empty headline, with x-web's "Search settings" phrase
/// as an accent link that opens the settings pane. The sentence stays one
/// wrapping text so its line breaks match x-web's.
fn hint_block(hint: &str, p: Pal, on_settings: ClickHandler) -> AnyElement {
    const LINK: &str = "Search settings";
    let start = hint.find(LINK);
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    if let Some(start) = start {
        let range = start..start + LINK.len();
        highlights.push((range.clone(), HighlightStyle::from(p.accent)));
        ranges.push(range);
    }
    let text = InteractiveText::new(
        "search-empty-hint",
        StyledText::new(hint.to_owned()).with_highlights(highlights),
    )
    .on_click(ranges, move |_ix, window, cx| on_settings(window, cx));
    div()
        .w_full()
        .with_text(type_scale::BODY())
        .text_color(p.fg_secondary)
        .child(text)
        .into_any_element()
}

/// A one-item list that always renders `row`.
pub(super) fn single_row(row: EmptyFn) -> RowFn {
    Rc::new(move |_, _, _| row())
}

#[cfg(test)]
mod tests {
    use super::{LIST_PILL_SLOT, LIST_ROW_SLOT};
    use crate::ui::focus::{ROW_BASE, row_index};

    #[test]
    fn media_cells_take_three_ordered_stops_per_row() {
        // The Media grid's cells are its stops, left to right: Tab walks a
        // row's three cells and then the next row's.
        for row in [0_usize, 1, 57] {
            assert!(super::media_cell_stop(row, 0) < super::media_cell_stop(row, 1));
            assert!(super::media_cell_stop(row, 1) < super::media_cell_stop(row, 2));
            assert!(
                super::media_cell_stop(row, 2) < super::media_cell_stop(row + 1, 0),
                "the next row follows the last cell"
            );
        }
    }

    #[test]
    fn a_list_row_and_its_plus_have_ordered_stops() {
        // Every Lists result takes two stops - the row, then its + pill - so
        // Tab walks row, pill, next row, and the square ring has a stop to
        // land on for the row and a pill ring for the button.
        for row in 0..4 {
            assert!(row_index(row, LIST_ROW_SLOT) < row_index(row, LIST_PILL_SLOT));
            assert!(
                row_index(row, LIST_PILL_SLOT) < row_index(row + 1, LIST_ROW_SLOT),
                "the next row follows the pill"
            );
        }
        assert_eq!(row_index(0, LIST_ROW_SLOT), ROW_BASE);
        assert_eq!(row_index(0, LIST_PILL_SLOT), ROW_BASE + 1);
    }
}
