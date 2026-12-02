//! Lists discovery: the lists pinned to the profile, X's suggestions and the
//! lists the account follows, laid out like x-web's /i/lists page.
//!
//! The page is read-only. Rows draw the list's banner as a 48px thumbnail, its
//! name with the member count, the member faces over the follower sentence and
//! a follow affordance that explains lists are not editable here.

use gpui::{
    AnyElement, Context, Entity, ObjectFit, Render, Subscription, Task, Window, div, img,
    prelude::*,
};

use crate::data::{List, ListsOverview};
use crate::service::{self, ServiceEvent, ServiceEventBus};
use crate::ui::components::Claim;
use crate::ui::components::format;
use crate::ui::components::status;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds;
use crate::ui::pages::list_sheet;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, avatar as avatar_size, icon as icon_size, radius, size, space, type_scale,
    weight,
};

/// The "Discover new lists" heading, x-web's own wording (i18n `a57c3292`:
/// a lower-case "lists", which our earlier copy capitalised).
const DISCOVER_HEADING: &str = "Discover new lists";
/// The "Your Lists" empty state's heading and explanation, as the served
/// bundle has them (i18n `h243711c` and `f5978664`).
const LISTS_EMPTY_TITLE: &str = "You haven't created any Lists yet";
const LISTS_EMPTY_BODY: &str = "When they do, they'll show up here.";

/// Member faces drawn before the follower sentence (x-web shows three).
const MAX_FACES: usize = 3;

/// What a row's trailing affordance reads.
#[derive(Clone, Copy)]
enum RowKind {
    /// A list the account already follows: no follow button.
    Mine,
    /// A discoverable list with the circular follow affordance.
    Suggested,
}

/// Lists page state: the last loaded overview plus its load state.
pub struct ListsPage {
    overview: Option<ListsOverview>,
    error: Option<String>,
    loading: bool,
    load: Option<Task<()>>,

    _subscriptions: Vec<Subscription>,
    /// The section column's scroll, for the page scrollbar.
    scroll: gpui::ScrollHandle,
}

impl ListsPage {
    /// Builds the page and starts loading the lists.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(
                &bus,
                |this: &mut Self, _: Entity<ServiceEventBus>, event: &ServiceEvent, cx| {
                    if matches!(event, ServiceEvent::Auth(_)) {
                        this.reload(cx);
                    }
                    // A list the page wrote (created, edited, followed) is
                    // read back from X, like x-web reloading its list page.
                    if matches!(event, ServiceEvent::Write { .. }) {
                        this.reload(cx);
                    }
                },
            ));
        }
        let mut page = Self {
            overview: None,
            error: None,
            loading: true,
            load: None,

            _subscriptions: subscriptions,
            scroll: gpui::ScrollHandle::new(),
        };
        page.reload(cx);
        page
    }

    /// Loads the lists again, replacing what the page shows.
    fn reload(&mut self, cx: &mut Context<'_, Self>) {
        self.loading = true;
        self.error = None;
        let task = service::fetch_lists(cx);
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |page: &mut Self, cx| {
                page.loading = false;
                match result {
                    Ok(overview) => {
                        page.error = None;
                        page.overview = Some(overview);
                    }
                    Err(message) => page.error = Some(message),
                }
                cx.notify();
            }) {
                log::debug!("lists page closed before its data arrived: {error}");
            }
        }));
    }

    /// x-web's lists bar: the back arrow, "Lists" and the account handle under
    /// it, with the create action beside them. x.com has no create button on
    /// this page; xrs keeps one here (wider windows only) so a list can still
    /// be made.
    fn header(pal: Pal, compact: bool, cx: &mut Context<'_, Self>) -> AnyElement {
        let create = div()
            .id("lists-create")
            .size(size::ACTION_TARGET())
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::PILL())
            .hover(move |style| style.bg(pal.hover))
            .on_click(cx.listener(|_: &mut ListsPage, _, _, cx| {
                list_sheet::open_create(false, cx);
            }))
            .child(icon_el(Icon::Lists, pal.fg, icon_size::SM()))
            .into_any_element();
        common::back_title_handle(
            "lists-header",
            "Lists",
            compact,
            (!compact).then_some(create),
            pal,
            cx,
        )
    }
    /// The scrolling sections, in x-web's order: pinned, discovery, yours.
    fn body(&mut self, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut column = div()
            .id("lists-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col();
        if let Some(message) = self.error.clone() {
            let retry = feeds::page_retry(&cx.entity(), ListsPage::reload);
            column = column.child(status::failed_state(&message, retry, pal));
        }
        if self.loading && self.overview.is_none() {
            return column.child(status::loading_state(pal)).into_any_element();
        }
        let overview = self.overview.clone().unwrap_or_default();
        column = column.child(Self::sections(&overview, pal, cx));
        column.into_any_element()
    }

    /// The three list sections with their dividers.
    fn sections(overview: &ListsOverview, pal: Pal, cx: &mut Context<'_, ListsPage>) -> AnyElement {
        let mut column = div().flex().flex_col();
        if !overview.pinned.is_empty() {
            column =
                column
                    .child(common::section_heading("Pinned Lists"))
                    .children(overview.pinned.iter().enumerate().map(|(ix, list)| {
                        list_row("lists-pinned", ix, list, RowKind::Mine, pal, cx)
                    }))
                    .child(hairline(pal));
        }
        if !overview.suggested.is_empty() {
            column = column
                .child(common::section_heading(DISCOVER_HEADING))
                .children(overview.suggested.iter().enumerate().map(|(ix, list)| {
                    list_row("lists-suggested", ix, list, RowKind::Suggested, pal, cx)
                }))
                .child(unavailable_row(
                    "lists-discover-more",
                    "Show more",
                    "More suggested Lists aren't available in xrs yet",
                    pal,
                    cx,
                ))
                .child(hairline(pal));
        }
        column = column.child(common::section_heading("Your Lists"));
        if overview.yours.is_empty() {
            column = column.child(empty_prompt(pal));
        } else {
            column =
                column.children(
                    overview.yours.iter().enumerate().map(|(ix, list)| {
                        list_row("lists-yours", ix, list, RowKind::Mine, pal, cx)
                    }),
                );
        }
        column.into_any_element()
    }
}

/// One list row: banner thumbnail, name, member count, faces and sentence.
fn list_row(
    group: &'static str,
    ix: usize,
    list: &List,
    kind: RowKind,
    pal: Pal,
    cx: &mut Context<'_, ListsPage>,
) -> AnyElement {
    let claim = Claim::new();
    let row_claim = claim.clone();
    let list_id = list.id.clone();
    let mut row = row_base(group, ix, list, pal, move |_, _, cx| {
        if !row_claim.take() {
            nav::navigate(cx, Route::List(list_id.clone()));
        }
    });
    if matches!(kind, RowKind::Suggested) {
        row = row.child(follow_button(pal, cx, claim));
    }
    row.into_any_element()
}

/// A read-only list row: the same anatomy without the follow affordance, for
/// pages that only show a profile's Lists (its Lists page).
pub(crate) fn plain_list_row(group: &'static str, ix: usize, list: &List, pal: Pal) -> AnyElement {
    let list_id = list.id.clone();
    row_base(group, ix, list, pal, move |_, _, cx| {
        nav::navigate(cx, Route::List(list_id.clone()));
    })
    .into_any_element()
}

/// The row's shell: banner thumbnail and the two text lines, with the caller's
/// click handler.
fn row_base(
    group: &'static str,
    ix: usize,
    list: &List,
    pal: Pal,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id((group, ix))
        .w_full()
        .flex()
        .items_start()
        // x-web leaves 16px between a list's 48px banner and its text.
        .gap(space::LG())
        .px(space::LG())
        .py(space::MD())
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(on_click)
        .child(thumbnail(list, pal))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(space::XXS())
                .child(name_line(list, pal))
                .child(followers_line(list, pal)),
        )
}

/// The list's 48px banner, or a list glyph on a tinted square.
fn thumbnail(list: &List, pal: Pal) -> AnyElement {
    let base = div()
        .w(size::LIST_THUMB())
        .h(size::LIST_THUMB())
        .flex_shrink_0()
        .rounded(radius::MEDIA())
        .overflow_hidden()
        .bg(pal.bg_tertiary)
        .flex()
        .items_center()
        .justify_center();
    match list
        .thumbnail_url
        .as_deref()
        .and_then(crate::data::models::image_url_allowed)
    {
        Some(url) => base
            .child(img(url.to_owned()).size_full().object_fit(ObjectFit::Cover))
            .into_any_element(),
        None => base
            .child(icon_el(Icon::Lists, pal.fg_secondary, icon_size::SM()))
            .into_any_element(),
    }
}

/// "Politker · 55 members", the name in bold and the count in secondary.
fn name_line(list: &List, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_baseline()
        .gap(space::XXS())
        .min_w_0()
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .truncate()
                .child(crate::ui::text::display(&list.name)),
        )
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .flex_shrink_0()
                .child(format!("· {}", members_label(list))),
        )
        .into_any_element()
}

/// The member faces over "1.7K followers including @handle".
fn followers_line(list: &List, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(space::XS())
        .min_w_0()
        .child(
            div().flex().items_center().children(
                list.faces
                    .iter()
                    .filter(|url| crate::data::models::image_url_allowed(url).is_some())
                    .take(MAX_FACES)
                    .enumerate()
                    .map(|(ix, url)| face(url.clone(), ix, pal)),
            ),
        )
        .child(
            div()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .truncate()
                .child(followers_label(list)),
        )
        .into_any_element()
}

/// One 24px member face above the follower sentence. Faces overlap slightly
/// with a background-coloured ring, the way x-web stacks them.
fn face(url: String, ix: usize, pal: Pal) -> AnyElement {
    div()
        .w(avatar_size::XS())
        .h(avatar_size::XS())
        .flex_shrink_0()
        .rounded(radius::PILL())
        .overflow_hidden()
        .border_2()
        .border_color(pal.bg)
        .bg(pal.bg_tertiary)
        .when(ix > 0, |el| el.ml(-space::XS()))
        .child(img(url).size_full().object_fit(ObjectFit::Cover))
        .into_any_element()
}

/// X's ready-to-print follower sentence, or the plain count when it sent none.
fn followers_label(list: &List) -> String {
    if !list.followers_context.is_empty() {
        return list.followers_context.clone();
    }
    format!(
        "{} {}",
        format::compact_count(list.subscriber_count),
        format::noun(list.subscriber_count, "follower")
    )
}

/// X's ready-to-print member sentence, or the count when it sent none.
fn members_label(list: &List) -> String {
    if !list.members_context.is_empty() {
        return list.members_context.clone();
    }
    format!(
        "{} {}",
        format::compact_count(list.member_count),
        format::noun(list.member_count, "member")
    )
}

/// The dark circular follow affordance on a discoverable list.
///
/// Clicking it explains that following is not available, and claims the click
/// so the row does not also open the list.
fn follow_button(pal: Pal, cx: &mut Context<'_, ListsPage>, claim: Claim) -> AnyElement {
    div()
        .id("lists-follow")
        .w(size::BUTTON_SMALL())
        .h(size::BUTTON_SMALL())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .bg(pal.fg)
        .hover(move |style| style.bg(pal.fg_secondary))
        .child(icon_el(Icon::Plus, pal.bg, icon_size::SM()))
        .on_click(cx.listener(move |_, _, _, cx| {
            claim.set();
            crate::shell::toast::show_message(cx, "Following Lists isn't available in xrs yet");
        }))
        .into_any_element()
}

/// An accent row that explains a destination xrs does not have.
fn unavailable_row(
    id: &'static str,
    label: &'static str,
    message: &'static str,
    pal: Pal,
    cx: &mut Context<'_, ListsPage>,
) -> AnyElement {
    div()
        .id(id)
        .px(space::LG())
        .py(space::LG())
        .with_text(type_scale::BODY())
        .text_color(pal.accent)
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |_, _, _, cx| {
            crate::shell::toast::show_message(cx, message);
        }))
        .child(label)
        .into_any_element()
}

/// The inline prompt x-web shows while the account has no lists: its own two
/// strings from the served bundle (i18n `h243711c` and `f5978664`).
fn empty_prompt(pal: Pal) -> AnyElement {
    div()
        .px(space::XXXL())
        .py(space::XXXL())
        .flex()
        .flex_col()
        .gap(space::XS())
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .child(LISTS_EMPTY_TITLE),
        )
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(LISTS_EMPTY_BODY),
        )
        .into_any_element()
}

/// A 1px hairline, the divider x-web draws between list sections, with the
/// 8px the section above leaves above it and the 4px the next heading adds
/// (settings-free measurement: x-web's line sits 26px under "Show more" and
/// its next heading starts 20px below the line).
fn hairline(pal: Pal) -> AnyElement {
    div()
        .w_full()
        .mt(space::SM())
        .mb(space::XS())
        .child(div().w_full().h(size::HAIRLINE()).bg(pal.divider))
        .into_any_element()
}

impl Render for ListsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // x-web's bar is the same at every width; only the title size steps
        // down on the phone layout, which also drops the create action.
        let compact = crate::shell::layout::breakpoint(window.viewport_size().width)
            == crate::shell::layout::Breakpoint::Compact;
        let header = Self::header(pal, compact, cx);
        let body = self.body(pal, cx);
        common::page(pal, header, body).when_some(
            crate::ui::pages::scrollbar::overlay_scrolled(&self.scroll, window, cx),
            ParentElement::child,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{DISCOVER_HEADING, LISTS_EMPTY_BODY, LISTS_EMPTY_TITLE};

    #[test]
    fn the_lists_copy_is_x_webs_own() {
        // i18n-en.js ids a57c3292, h243711c and f5978664.
        assert_eq!(DISCOVER_HEADING, "Discover new lists");
        assert_eq!(LISTS_EMPTY_TITLE, "You haven't created any Lists yet");
        assert_eq!(LISTS_EMPTY_BODY, "When they do, they'll show up here.");
    }
}
