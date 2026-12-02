//! One List's members: the dialog x-web opens from a list's member count,
//! served here as a page.
//!
//! The page adds and removes members: a search field finds accounts through
//! the same typeahead the search box uses, and each member row carries a
//! remove pill. Both writes go through `ListAddMember`/`ListRemoveMember`.

use std::rc::Rc;

use gpui::{
    AnyElement, Context, ElementId, Entity, Render, Subscription, Task, Window, div, prelude::*,
};

use crate::data::User;
use crate::service::{self, Feed, FeedKind};
use crate::ui::components::ClickHandler;
use crate::ui::components::button::follow_handler;
use crate::ui::components::user_cell::user_cell_dialog;
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale};

/// Removes one member: the page turns it into a `ListRemoveMember` write.
type RemoveHandler = Rc<dyn Fn(&User, &mut gpui::App)>;

/// A List's members as a paged account list.
pub struct ListMembersPage {
    /// The list the writes name.
    list_id: String,
    feed: TrackedFeed,
    _subscriptions: Vec<Subscription>,
    list: FeedList,
    /// The "add a member" field and its typeahead answer.
    search: Entity<TextInput>,
    results: Vec<User>,
    searching: Option<Task<()>>,
    /// Kept so the field's events keep arriving while the page is open.
    _search_subscription: Subscription,
}

impl ListMembersPage {
    /// Opens the members feed for one list.
    pub fn new(list_id: String, cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        let feed = TrackedFeed::open(
            FeedKind::ListMembers(list_id.clone()),
            cx,
            &mut subscriptions,
        );
        let search = cx.new(|cx| TextInput::new(cx, "Search people"));
        // Typing in the field asks X's typeahead for accounts; the answer
        // fills the add-a-member list under it.
        let search_subscription =
            cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
                if let InputEvent::Changed(query) = event {
                    this.search_changed(query.clone(), cx);
                }
            });
        Self {
            list_id,
            feed,
            _subscriptions: subscriptions,
            list: FeedList::new(),
            search,
            results: Vec::new(),
            searching: None,
            _search_subscription: search_subscription,
        }
    }

    /// Asks the typeahead for accounts matching the query.
    fn search_changed(&mut self, query: String, cx: &mut Context<'_, Self>) {
        let query = query.trim().to_owned();
        if query.is_empty() {
            self.results.clear();
            self.searching = None;
            cx.notify();
            return;
        }
        let task = service::fetch_typeahead(query, cx);
        self.searching = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |page: &mut Self, cx| {
                page.searching = None;
                if let Ok(answer) = result {
                    page.results = answer.users;
                    cx.notify();
                }
            }) {
                log::debug!("members page closed before its typeahead arrived: {error}");
            }
        }));
    }

    /// Adds or removes an account, then reloads the member list.
    fn write_member(&mut self, user: &User, add: bool, cx: &mut Context<'_, Self>) {
        let list_id = self.list_id.clone();
        let user_id = user.id.clone();
        let handle = user.screen_name.clone();
        let label = if add {
            "ListAddMember"
        } else {
            "ListRemoveMember"
        };
        service::write(
            label,
            move |api| {
                if add {
                    api.add_list_member(&list_id, &user_id)?;
                } else {
                    api.remove_list_member(&list_id, &user_id)?;
                }
                Ok(String::new())
            },
            Rc::new(move |cx, outcome| match outcome {
                Ok(_) => {
                    crate::shell::toast::show_message(
                        cx,
                        &if add {
                            format!("@{handle} added to the List.")
                        } else {
                            format!("@{handle} removed from the List.")
                        },
                    );
                }
                Err(reason) => crate::shell::toast::show_message(cx, &reason),
            }),
            cx,
        );
        // The write reloads the members feed when it lands.
        self.feed.feed.update(cx, Feed::refresh);
        if add {
            self.results.clear();
        }
    }

    /// The add-a-member block: the field plus the typeahead's accounts.
    fn add_member(&mut self, p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut block = div()
            .flex()
            .flex_col()
            .w_full()
            .px(space::LG())
            .pt(space::MD())
            .pb(space::SM())
            .gap(space::SM())
            .border_b_1()
            .border_color(p.divider)
            .child(
                div().flex().items_center().gap(space::SM()).child(
                    div().flex_1().min_w_0().child(
                        div()
                            .h(size::BUTTON())
                            .w_full()
                            .rounded(radius::PILL())
                            .border_1()
                            .border_color(p.border)
                            .px(space::LG())
                            .flex()
                            .items_center()
                            .child(self.search.clone()),
                    ),
                ),
            );
        for user in self.results.clone() {
            let row_user = user.clone();
            let weak = cx.weak_entity();
            let add: ClickHandler = Rc::new(move |_, cx| {
                if let Some(page) = weak.upgrade() {
                    page.update(cx, |page, cx| page.write_member(&row_user, true, cx));
                }
            });
            block = block.child(member_result_row(&user, p, add));
        }
        block.into_any_element()
    }

    /// The number of list items: the accounts plus the footer row.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let feed = self.feed.feed.read(cx);
        let rows = feed.users().len();
        rows + usize::from(rows == 0 || feeds::is_pending(feed))
    }
}

impl Render for ListMembersPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let header =
            common::back_title_header("list-members-header", "List members", None, None, pal, cx);
        let empty: EmptyFn = feeds::empty_message(pal, "No members yet");
        let weak = cx.weak_entity();
        let remove: RemoveHandler = Rc::new(move |user, cx| {
            let user = user.clone();
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.write_member(&user, false, cx));
            }
        });
        let rows = page_member_rows(&self.feed.feed, empty, pal, remove);
        self.list.sync(self.item_count(cx));
        self.list.set_load_more(&self.feed.feed);
        let add = self.add_member(pal, cx);
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(add)
            .child(self.list.render(rows, cx))
            .into_any_element();
        common::page(pal, header, body)
    }
}

/// One account in the typeahead answer, with the Add pill.
fn member_result_row(user: &User, p: Pal, add: ClickHandler) -> AnyElement {
    div()
        .id(ElementId::Name(format!("member-result-{}", user.id).into()))
        .flex()
        .items_center()
        .gap(space::MD())
        .py(space::SM())
        .child(crate::ui::components::avatar::avatar(
            user,
            tokens::avatar::MD(),
            p,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .text_color(p.fg)
                        .truncate()
                        .child(crate::ui::text::display(&user.name)),
                )
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(p.fg_secondary)
                        .truncate()
                        .child(format!("@{}", crate::ui::text::sanitize(&user.screen_name))),
                ),
        )
        .child(crate::ui::components::button::button(
            ElementId::Name(format!("member-add-{}", user.id).into()),
            "Add",
            crate::ui::components::ButtonVariant::Outline,
            crate::ui::components::ButtonSize::Sm,
            p,
            Some(add),
        ))
        .into_any_element()
}

/// The routed page's member rows: the same person details as the shared cell,
/// with x-web's Remove pill in place of the follow pill.
fn page_member_rows(feed: &Entity<Feed>, empty: EmptyFn, pal: Pal, remove: RemoveHandler) -> RowFn {
    let feed = feed.clone();
    let retry = feeds::feed_retry(feed.clone());
    Rc::new(move |ix, _window, cx| {
        let user = feed.read(cx).users().get(ix).cloned();
        let Some(user) = user else {
            let state = feed.read(cx);
            return feeds::footer(state, pal, &retry, &empty);
        };
        let handle = user.screen_name.clone();
        let open: ClickHandler = Rc::new(move |_, cx| {
            nav::navigate(cx, Route::Profile(handle.clone()));
        });
        let remove = Rc::clone(&remove);
        let target = user.clone();
        member_page_row(&user, pal, open, Rc::new(move |_, cx| remove(&target, cx)))
    })
}

/// One member of a List the viewer owns: avatar, name, handle and Remove.
fn member_page_row(user: &User, p: Pal, open: ClickHandler, remove: ClickHandler) -> AnyElement {
    div()
        .id(ElementId::Name(format!("list-member-{}", user.id).into()))
        .w_full()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .py(space::SM())
        .cursor_pointer()
        .hover(move |style| style.bg(p.hover))
        .on_click(move |_, window, cx| open(window, cx))
        .child(crate::ui::components::avatar::avatar(
            user,
            tokens::avatar::MD(),
            p,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .text_color(p.fg)
                        .truncate()
                        .child(crate::ui::text::display(&user.name)),
                )
                .child(
                    div()
                        .with_text(type_scale::CAPTION())
                        .text_color(p.fg_secondary)
                        .truncate()
                        .child(format!(
                            "@{}",
                            crate::ui::text::sanitize(&user.screen_name)
                        )),
                )
                // x-web's List members sheet carries the account's one-line bio
                // under the handle (r36 probe rows measure 65-129px).
                .when_some(user.bio.clone(), |el, bio| {
                    el.child(
                        div()
                            .with_text(type_scale::BODY())
                            .text_color(p.fg_secondary)
                            .truncate()
                            .child(bio.lines().next().unwrap_or_default().to_owned()),
                    )
                }),
        )
        .child(crate::ui::components::button::button_state(
            ElementId::Name(format!("list-remove-{}", user.id).into()),
            "Remove",
            crate::ui::components::ButtonVariant::Outline,
            crate::ui::components::ButtonSize::Sm,
            p,
            crate::ui::components::button::forced_pill_state(),
            Some(remove),
        ))
        .into_any_element()
}

/// Which user-cell size the rows draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemberCell {
    /// The members dialog: x-web's 48px avatar.
    Dialog,
}

/// Rows for a list's accounts: the shared user cell with its bio and follow
/// pill, so a member row reads like every other people list.
pub(crate) fn member_rows(
    feed: &Entity<Feed>,
    empty: EmptyFn,
    pal: Pal,
    cell: MemberCell,
) -> RowFn {
    let feed = feed.clone();
    let retry = feeds::feed_retry(feed.clone());
    Rc::new(move |ix, window, cx| {
        // The user is cloned out of the feed first: the cell needs the app
        // mutably for its focus handle.
        let user = feed.read(cx).users().get(ix).cloned();
        let Some(user) = user else {
            let state = feed.read(cx);
            return feeds::footer(state, pal, &retry, &empty);
        };
        // The store carries a follow made from any other view, so the pill
        // here agrees with the profile header.
        let shown = service::follow_store::render(&user, cx);
        let handle = shown.screen_name.clone();
        let open: ClickHandler = Rc::new(move |_, cx| {
            nav::navigate(cx, Route::Profile(handle.clone()));
        });
        let follow = follow_handler(&shown);
        let id = ("list-member", ix);
        match cell {
            MemberCell::Dialog => {
                user_cell_dialog(id, &shown, true, open, follow, pal, ix, window, cx)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use crate::ui::focus::{ROW_BASE, ROW_STRIDE, row_index};

    #[test]
    fn member_rows_take_the_row_then_its_pill_the_cell_uses() {
        // The shared user cell claims (ix, 0) for the row (Enter opens the
        // profile) and (ix, 1) for its Follow / Remove pill; the members list
        // hands it the row index as the ordinal.
        for ix in 0..4usize {
            assert_eq!(row_index(ix, 0), ROW_BASE + ix.cast_signed() * ROW_STRIDE);
            assert!(row_index(ix, 0) < row_index(ix, 1));
            assert!(row_index(ix, 1) < row_index(ix + 1, 0));
        }
        assert!(crate::ui::components::activates("enter"));
    }
}
