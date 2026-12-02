//! The List members dialog: the sheet x-web opens from a list's member count.
//!
//! The route stays for screenshot runs (`XRS_ROUTE=listmembers:<id>`) and as a
//! direct link, but the affordance on a list page is this dialog: x-web draws
//! it as a 598px card over a scrim, with the close glyph and the title on a
//! 53px row above a paged account list (ref-list-members.png).
//!
//! Escape, the close button and a click on the scrim all close it. The list is
//! read-only: every row is the shared user cell with its follow pill, and
//! nothing here adds or removes a member.

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, Render, Subscription, Window, div,
    prelude::*,
};

use crate::ui::icons::{Icon, icon_el};
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::pages::list_members::{MemberCell, member_rows};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, color, icon as icon_size, radius, shadow, size, space, type_scale, weight,
};

/// The members sheet; installed once by the shell.
pub struct ListMembersSheet {
    /// The list the sheet belongs to, and its members feed once opened.
    list_id: Option<String>,
    feed: Option<TrackedFeed>,
    subscriptions: Vec<Subscription>,
    list: FeedList,
    focus: FocusHandle,
}

impl ListMembersSheet {
    /// A closed sheet with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            list_id: None,
            feed: None,
            subscriptions: Vec::new(),
            list: FeedList::new(),
            focus: cx.focus_handle(),
        }
    }

    /// Whether the sheet is up.
    fn is_open(&self) -> bool {
        self.list_id.is_some()
    }

    /// Opens the sheet for a list, loading its first page.
    fn show(&mut self, list_id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let same = self.list_id.as_deref() == Some(list_id);
        self.list_id = Some(list_id.to_owned());
        if !same {
            let mut subscriptions = std::mem::take(&mut self.subscriptions);
            self.feed = Some(TrackedFeed::open(
                crate::service::FeedKind::ListMembers(list_id.to_owned()),
                cx,
                &mut subscriptions,
            ));
            self.subscriptions = subscriptions;
            self.list = FeedList::new();
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Closes the sheet and drops its feed.
    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.list_id = None;
        self.feed = None;
        self.subscriptions.clear();
        self.list = FeedList::new();
        if self.focus.is_focused(window) {
            window.blur(cx);
        }
        cx.notify();
    }

    /// How many rows the list holds, the footer included.
    fn item_count(&self, cx: &App) -> usize {
        let Some(tracked) = self.feed.as_ref() else {
            return 1;
        };
        let state = tracked.feed.read(cx);
        let rows = state.users().len();
        rows + usize::from(rows == 0 || feeds::is_pending(state))
    }
}

impl Render for ListMembersSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.is_open() {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let rows = if let Some(tracked) = self.feed.as_ref() {
            let empty: EmptyFn = feeds::empty_message(pal, "No members yet");
            member_rows(&tracked.feed, empty, pal, MemberCell::Dialog)
        } else {
            let loading: RowFn =
                std::rc::Rc::new(move |_, _, _| crate::ui::components::status::loading_state(pal));
            loading
        };
        self.list.sync(self.item_count(cx));
        if let Some(tracked) = self.feed.as_ref() {
            self.list.set_load_more(&tracked.feed);
        }
        let body = self.list.render(rows, cx).into_any_element();
        let scrim = if crate::ui::components::is_dark(pal) {
            color::SCRIM_DARK
        } else {
            color::SCRIM
        };
        div()
            .id("list-members-sheet")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(scrim)
            // A click on the scrim closes the sheet, the way x-web does.
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close(window, cx)),
            )
            .child(card(pal, &self.focus, body, cx))
            .into_any_element()
    }
}

/// The dialog card: title row, then the account list.
fn card(
    pal: Pal,
    focus: &FocusHandle,
    body: AnyElement,
    cx: &mut Context<'_, ListMembersSheet>,
) -> AnyElement {
    div()
        .id("list-members-card")
        .track_focus(focus)
        .w(size::LIST_MEMBERS())
        // A definite height: the list inside needs its available space, and
        // x-web's dialog keeps its size rather than hugging a short list.
        .h(size::LIST_MEMBERS_HEIGHT())
        .flex()
        .flex_col()
        .rounded(radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(shadow::menu())
        .overflow_hidden()
        .text_color(pal.fg)
        // The card claims the pointer so a click inside it is not a click on
        // the scrim behind it.
        .occlude()
        .child(
            div()
                .h(size::HEADER())
                .w_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(space::MD())
                .px(space::LG())
                .border_b_1()
                .border_color(pal.divider)
                .child(
                    div()
                        .id("list-members-close")
                        .w(size::BUTTON_SMALL())
                        .h(size::BUTTON_SMALL())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL())
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover))
                        .child(icon_el(Icon::Close, pal.fg, icon_size::SM()))
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                )
                .child(
                    div()
                        .with_text(type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .child("List members"),
                ),
        )
        .child(div().flex_1().min_h_0().overflow_hidden().child(body))
        .into_any_element()
}

/// Global handle to the sheet, installed by the shell.
pub struct ListMembersSheetHandle(pub Entity<ListMembersSheet>);

impl Global for ListMembersSheetHandle {}

/// Opens the members sheet for a list; a no-op before the shell installs it.
pub fn open(list_id: &str, cx: &mut App) {
    let Some(sheet) = cx
        .try_global::<ListMembersSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    if let Some(window) = cx.active_window() {
        drop(window.update(cx, |_, window, cx| {
            sheet.update(cx, |sheet, cx| sheet.show(list_id, window, cx));
        }));
    }
}

/// Closes the sheet if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(sheet) = cx
        .try_global::<ListMembersSheetHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !sheet.read(cx).is_open() {
        return false;
    }
    if let Some(window) = cx.active_window() {
        drop(window.update(cx, |_, window, cx| {
            sheet.update(cx, |sheet, cx| sheet.close(window, cx));
        }));
    }
    true
}
