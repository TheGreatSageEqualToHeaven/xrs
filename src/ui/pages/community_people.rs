//! One community's people list: the moderators and members the About tab links
//! to with its "Show more" footer, each a paged list of user rows.
//!
//! x-web serves them under /i/communities/<id>/moderators and /members; both come
//! from the community's members slice timeline, so the page is a two-tab feed of
//! accounts with the shared user cell and its follow pill.

use std::rc::Rc;

use gpui::{AnyElement, Context, Entity, Render, Subscription, Window, div, prelude::*};

use crate::data::{CommunityPeopleTab, User};
use crate::service::{self, Feed, FeedKind};
use crate::ui::components::button::follow_handler;
use crate::ui::components::status;
use crate::ui::components::tabs::tabs;
use crate::ui::components::user_cell::user_cell_in_community;
use crate::ui::components::{self, ClickHandler, SelectHandler};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{self, EmptyFn, FeedList, RowFn, TrackedFeed};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, radius, size, space};

/// How many tabs the page has, and how many feeds it can hold.
const TAB_COUNT: usize = CommunityPeopleTab::ALL.len();

/// A community's moderators and members as two paged user lists.
pub struct CommunityPeoplePage {
    community: String,
    tab: usize,
    feeds: [Option<TrackedFeed>; TAB_COUNT],
    subscriptions: Vec<Subscription>,
    list: FeedList,
    /// x-web's "Search for people" field; it filters the rows already
    /// loaded, with no new read.
    search: Entity<TextInput>,
    query: String,
    _search: Subscription,
}

impl CommunityPeoplePage {
    /// Opens one community's people list on the requested tab.
    pub fn new(
        community: String,
        // The route carries the community's name for the page header; x-web
        // titles this page "Members", so it is accepted and unused.
        _name: String,
        tab: CommunityPeopleTab,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let tab_ix = CommunityPeopleTab::ALL
            .iter()
            .position(|entry| *entry == tab)
            .unwrap_or_default();
        // `XRS_PEOPLE_QUERY=<text>` seeds the field so a filtered capture can
        // show the local filter without typing.
        let seeded = crate::dev_aid::value("XRS_PEOPLE_QUERY").unwrap_or_default();
        let search = cx.new(|cx| {
            let input = TextInput::new(cx, "Search for people").padding(gpui::Pixels::ZERO);
            if seeded.is_empty() {
                input
            } else {
                input.with_text(seeded.clone())
            }
        });
        let search_subscription =
            cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
                if let InputEvent::Changed(query) = event {
                    this.filter(query.clone(), cx);
                }
            });
        let mut page = Self {
            community,
            tab: tab_ix,
            feeds: [None, None],
            subscriptions: Vec::new(),
            list: FeedList::new(),
            search,
            query: seeded,
            _search: search_subscription,
        };
        page.open_tab(tab_ix, cx);
        page
    }

    /// The tab on screen.
    fn current_tab(&self) -> CommunityPeopleTab {
        CommunityPeopleTab::ALL
            .get(self.tab)
            .copied()
            .unwrap_or_default()
    }

    /// Applies the field's text and keeps the list at the top of the new
    /// result set.
    fn filter(&mut self, query: String, cx: &mut Context<'_, Self>) {
        self.query = query;
        let count = self.item_count(cx);
        self.list.reset_to_top(count);
        cx.notify();
    }

    /// The members the field keeps, in feed order.
    fn visible_users(&self, cx: &Context<'_, Self>) -> Vec<User> {
        let Some(tracked) = self.current_feed() else {
            return Vec::new();
        };
        matching_users(tracked.feed.read(cx).users(), &self.query)
    }

    /// The selected tab's feed, once it has been opened.
    fn current_feed(&self) -> Option<&TrackedFeed> {
        self.feeds.get(self.tab).and_then(Option::as_ref)
    }

    /// Opens a tab's feed on first use, keeping the ones already loaded.
    fn open_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if self.feeds.get(tab).is_none_or(Option::is_some) {
            return;
        }
        let Some(&kind) = CommunityPeopleTab::ALL.get(tab) else {
            return;
        };
        let mut subscriptions = std::mem::take(&mut self.subscriptions);
        let tracked = TrackedFeed::open(
            FeedKind::CommunityPeople {
                tab: kind,
                community_id: self.community.clone(),
            },
            cx,
            &mut subscriptions,
        );
        self.subscriptions = subscriptions;
        if let Some(slot) = self.feeds.get_mut(tab) {
            *slot = Some(tracked);
        }
    }

    /// Switches to a tab that is not the current one.
    fn select_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if tab >= TAB_COUNT || tab == self.tab {
            return;
        }
        self.tab = tab;
        self.open_tab(tab, cx);
        let count = self.item_count(cx);
        self.list.reset_to_top(count);
        cx.notify();
    }

    /// The number of list items: the selected tab's rows after the filter,
    /// footer included.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        let Some(tracked) = self.current_feed() else {
            return 1;
        };
        let feed = tracked.feed.read(cx);
        let rows = matching_users(feed.users(), &self.query).len();
        rows + usize::from(rows == 0 || feeds::is_pending(feed))
    }

    /// The rows of the selected tab: x-web's 65px member rows, the name with
    /// its role chip, the handle under it and the Follow pill.
    fn rows(&self, pal: Pal, cx: &Context<'_, Self>) -> RowFn {
        let Some(tracked) = self.current_feed() else {
            return Rc::new(move |_, _, _| status::loading_state(pal));
        };
        let users = self.visible_users(cx);
        people_rows(&tracked.feed, users, self.empty_message(pal), pal)
    }

    /// The sentence the selected tab shows once it loaded nothing; a filtered
    /// list that matches nobody takes x-web's own line.
    fn empty_message(&self, pal: Pal) -> EmptyFn {
        let message = if self.query.trim().is_empty() {
            match self.current_tab() {
                CommunityPeopleTab::Moderators => "No moderators yet",
                CommunityPeopleTab::Members => "No members yet",
            }
        } else {
            "No people found."
        };
        feeds::empty_message(pal, message)
    }

    /// x-web's "Search for people" field above the strip: a 44px pill 16px in
    /// from the column, 8px under the header and 16px above the tabs, with the
    /// magnifier ink 16 from its left and the placeholder's ink at 39 (the r35
    /// live members capture measures 300..866, glyph 315 and text 339).
    fn search_field(&self, window: &Window, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let focused = self.search.read(cx).is_focused(window);
        let has_clear = !self.search.read(cx).text().is_empty();
        let border = if focused {
            pal.accent
        } else {
            pal.field_border()
        };
        let glyph = if focused {
            pal.accent
        } else {
            pal.fg_secondary
        };
        let clear = search_clear_handler(cx);
        div()
            .px(space::LG())
            // x-web puts 8px between its 53px header and the field; our
            // header carries its 1px hairline outside the box and the field
            // adds its border row, so the row takes 6 to land on the same
            // 61 and leave the strip's hairline on x-web's 174.
            .pt(space::SM() - space::XXS())
            .pb(space::LG())
            .child(
                div()
                    .h(size::SEARCH())
                    .w_full()
                    .flex()
                    .items_center()
                    .pr(if has_clear {
                        tokens::search_pill::CLEAR_INSET()
                    } else {
                        space::SM()
                    })
                    .rounded(radius::PILL())
                    .border_1()
                    .border_color(border)
                    .child(components::search_pill_leading(
                        glyph,
                        tokens::search_pill::HEADER_INSET(),
                        tokens::search_pill::MEMBERS_TEXT(),
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.search.clone())
                            .into_any_element(),
                    ))
                    .when(has_clear, |el| {
                        el.child(components::search_clear_button(
                            "community-people-clear",
                            pal,
                            clear,
                        ))
                    }),
            )
            .into_any_element()
    }
}

impl Render for CommunityPeoplePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // x-web titles the page "Members" for both tabs.
        let header =
            common::back_title_header("community-people-header", "Members", None, None, pal, cx);
        let select: SelectHandler = {
            let weak = cx.weak_entity();
            Rc::new(move |tab, _, cx| {
                if let Some(page) = weak.upgrade() {
                    page.update(cx, |page, cx| page.select_tab(tab, cx));
                }
            })
        };
        let labels: Vec<&str> = CommunityPeopleTab::ALL
            .iter()
            .map(|tab| tab.label())
            .collect();
        let tabs = tabs("community-people-tabs", &labels, self.tab, select, pal);
        let search = self.search_field(window, pal, cx);
        let rows = self.rows(pal, cx);
        self.list.sync(self.item_count(cx));
        if let Some(tracked) = self.current_feed() {
            self.list.set_load_more(&tracked.feed);
        }
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(search)
            .child(tabs)
            .child(self.list.render(rows, cx));
        common::page(pal, header, body.into_any_element())
    }
}

/// Rows for the accounts of one people list, after the local search filter.
fn people_rows(feed: &Entity<Feed>, users: Vec<User>, empty: EmptyFn, pal: Pal) -> RowFn {
    let feed = feed.clone();
    let retry = feeds::feed_retry(feed.clone());
    Rc::new(move |ix, window, cx| {
        let Some(user) = users.get(ix) else {
            let state = feed.read(cx);
            return feeds::footer(state, pal, &retry, &empty);
        };
        // The store carries a follow made from any other view, so the pill
        // here agrees with the profile header.
        let shown = service::follow_store::render(user, cx);
        let handle = shown.screen_name.clone();
        let open: ClickHandler = Rc::new(move |_, cx| {
            nav::navigate(cx, Route::Profile(handle.clone()));
        });
        let follow = follow_handler(&shown);
        // x-web's member row: no bio, the name with its role chip and the
        // handle under it, 65px tall with the Follow pill on the right.
        user_cell_in_community(
            ("community-person", ix),
            &shown,
            open,
            follow,
            pal,
            ix,
            window,
            cx,
        )
    })
}

/// The clear-cross button of the people search field.
fn search_clear_handler(cx: &mut Context<'_, CommunityPeoplePage>) -> ClickHandler {
    let weak = cx.entity().downgrade();
    Rc::new(move |window, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, |page, cx| {
                page.search.update(cx, |input, cx| input.clear(window, cx));
            });
        }
    })
}

/// The member rows a query keeps: case-insensitive, on the display name or
/// the handle, with a leading "@" allowed. An empty query keeps everyone.
fn matching_users(users: &[User], query: &str) -> Vec<User> {
    let needle = query.trim().trim_start_matches('@').to_lowercase();
    if needle.is_empty() {
        return users.to_vec();
    }
    users
        .iter()
        .filter(|user| {
            user.name.to_lowercase().contains(&needle)
                || user.screen_name.to_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::matching_users;
    use crate::data::User;

    fn person(name: &str, handle: &str) -> User {
        User {
            name: name.to_owned(),
            screen_name: handle.to_owned(),
            ..User::default()
        }
    }

    fn everyone() -> Vec<User> {
        vec![
            person("X Engineering", "XEng"),
            person("Rust Weekly", "rustweekly"),
            person("Ada Lovelace", "ada"),
        ]
    }

    #[test]
    fn an_empty_query_keeps_every_member() {
        assert_eq!(matching_users(&everyone(), "").len(), 3);
        assert_eq!(matching_users(&everyone(), "   ").len(), 3);
    }

    #[test]
    fn the_query_matches_names_and_handles_without_case_or_at() {
        let names: Vec<String> = matching_users(&everyone(), "rust")
            .into_iter()
            .map(|user| user.screen_name)
            .collect();
        assert_eq!(names, ["rustweekly"]);
        assert_eq!(matching_users(&everyone(), "ADA")[0].screen_name, "ada");
        assert_eq!(matching_users(&everyone(), "@xeng")[0].screen_name, "XEng");
        assert_eq!(
            matching_users(&everyone(), "engineering")[0].screen_name,
            "XEng"
        );
        assert!(matching_users(&everyone(), "zzz").is_empty());
    }
}
