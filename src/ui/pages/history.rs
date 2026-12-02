//! History: the saved-posts timeline and the liked-posts timeline, the two
//! tabs x-web shows at /i/history.
//!
//! Both x.com/i/history and x.com/i/bookmarks land here: the Bookmarks route
//! opens the same page on its saved-posts tab, so there is one implementation
//! of the two tabs. Each tab owns its feed and pages on its own; a tab's first
//! open fetches its timeline, and returning to it keeps the pages already
//! loaded.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, ElementId, FocusHandle, KeyBinding, Render, Subscription, Window,
    actions, div, prelude::*,
};

use crate::data::BookmarkFolder;
use crate::service::{self, BookmarkFolderChange, FeedKind};
use crate::shell::{bookmark_folder_menu, bookmark_folder_sheet};
use crate::ui::components::post::PostAction;
use crate::ui::components::tabs::{TabLabel, tabs_growing_with_icons};
use crate::ui::components::{ClickHandler, SelectHandler, activates, track_focus_ring};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{
    self, EmptyFn, FeedList, PostKey, PostSelection, RowFn, ScrollKey, TrackedFeed,
};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{
    WithTextStyle, alpha, icon as icon_size, radius, shadow, size, space, type_scale, weight,
};

/// The History bar's Tab stops: the back arrow, then the search button. The
/// band sits above the shell chrome and the post page's tools, above the
/// list header's 600..601, and below the rows.
const STOP_BACK: isize = 620;
const STOP_SEARCH: isize = 621;
/// The saved-posts strip's "Clear all" link, then a chip per folder.
const STOP_CLEAR: isize = 622;
const STOP_FOLDERS: isize = 630;
const STOP_CREATE: isize = 990;
const FOLDER_KEYS: &str = "bookmark-folder-chip";

actions!(bookmark_strip, [FirstFolder, LastFolder]);

/// Gives a focused folder chip precedence over the timeline's Home/End keys.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("home", FirstFolder, Some(FOLDER_KEYS)),
        KeyBinding::new("end", LastFolder, Some(FOLDER_KEYS)),
    ]);
}

/// The history tabs, in display order.
const TABS: [TabLabel<'static>; 2] = [
    TabLabel::with_icon(Icon::Bookmarks, "Bookmarks"),
    TabLabel::with_icon(Icon::Like, "Likes"),
];

/// Which history timeline is showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Bookmarks,
    Likes,
}

impl Tab {
    /// The tab at an index; out-of-range values fall back to Bookmarks.
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Likes,
            _ => Self::Bookmarks,
        }
    }

    /// The tab's index in the bar.
    fn index(self) -> usize {
        match self {
            Self::Bookmarks => 0,
            Self::Likes => 1,
        }
    }

    /// The tab's feed.
    fn kind(self) -> FeedKind {
        match self {
            Self::Bookmarks => FeedKind::Bookmarks,
            Self::Likes => FeedKind::Likes,
        }
    }

    /// The tab's empty-state heading and explanation.
    fn empty(self) -> (&'static str, &'static str) {
        match self {
            Self::Bookmarks => (
                "Save posts for later",
                "Bookmark posts to easily find them again in the future.",
            ),
            Self::Likes => (
                "Nothing to see here — yet",
                "Tap the heart on any post to show it some love.",
            ),
        }
    }
}

/// The strip's chips in order: "All Bookmarks", then each folder.
fn strip_entries(folders: &[BookmarkFolder]) -> Vec<(Option<String>, String)> {
    let mut entries = vec![(None, String::from("All Bookmarks"))];
    entries.extend(
        folders
            .iter()
            .map(|folder| (Some(folder.id.clone()), folder.name.clone())),
    );
    entries
}

/// The Tab stop of the strip's `ix`th chip ("All Bookmarks" first).
fn folder_chip_stop(ix: usize) -> isize {
    STOP_FOLDERS + 2 * ix.cast_signed()
}

/// The chip a folder shows on ("All Bookmarks" is 0), for the strip's scroll.
fn chip_index(folders: &[BookmarkFolder], folder: Option<&str>) -> Option<usize> {
    strip_entries(folders)
        .iter()
        .position(|(known, _)| known.as_deref() == folder)
}

/// Arrows wrap; Home and End go straight to the first and last folder.
fn step_chip(current: usize, len: usize, key: &str) -> Option<usize> {
    if len == 0 || current >= len {
        return None;
    }
    match key {
        "left" => Some(current.checked_sub(1).unwrap_or(len - 1)),
        "right" => Some((current + 1) % len),
        "home" => Some(0),
        "end" => Some(len - 1),
        _ => None,
    }
}

/// The "Clear all Bookmarks" question, in x-web's words: the shared confirm
/// dialog asks it (its layer outranks the page and Escape reaches it through
/// the shell's chain).
const CLEAR_TITLE: &str = "Clear all Bookmarks?";
const CLEAR_BODY: &str =
    "This can’t be undone and you’ll remove all posts you’ve added to your Bookmarks.";
const CLEAR_LABEL: &str = "Clear all Bookmarks";
const DELETE_TITLE: &str = "Delete Folder?";
const DELETE_BODY: &str = r#"Your posts will still be saved in the "All Bookmarks" folder"#;

/// Saved-post and liked-post timelines behind the History tabs.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag stands for its own one-shot state (aid done, folder read, cleared)"
)]
pub struct HistoryPage {
    tab: Tab,
    feeds: [Option<TrackedFeed>; 2],
    subscriptions: Vec<Subscription>,
    list: FeedList,
    /// The row the keyboard selected, and where j/k move it.
    selection: PostSelection,
    /// The bar's Tab stops, created once so re-renders keep them.
    back_focus: FocusHandle,
    search_focus: FocusHandle,
    /// Whether the `XRS_HISTORY_FOCUS` aid has put the ring on its stop.
    aid_focus_done: bool,
    /// The bookmark folders the saved-posts strip lists; empty until the
    /// slice read lands (and on an account without folders).
    folders: Vec<BookmarkFolder>,
    /// Whether the slice read has answered at all. An account X refuses
    /// bookmark collections to gets no strip, which is x-web's behaviour too.
    folders_read: bool,
    /// The folder the saved-posts tab is showing, by id; `None` is All
    /// Bookmarks.
    folder: Option<String>,
    /// Each folder's timeline once it has been opened.
    folder_feeds: Vec<(String, TrackedFeed)>,
    /// Whether "Clear all Bookmarks" emptied the saved posts.
    cleared: bool,
    /// The strip's horizontal scroll: at a narrow window the folders run past
    /// the column, so the row scrolls to the chip the keyboard is on.
    strip_scroll: gpui::ScrollHandle,
    /// Whether the `XRS_BOOKMARKS_CLEAR` aid has run.
    clear_aid_done: bool,
}

impl HistoryPage {
    /// Opens the page on its saved-posts tab, the tab /i/bookmarks lands on.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut page = Self {
            tab: Tab::from_index(nav::take_tab(cx).unwrap_or_default()),
            feeds: [None, None],
            subscriptions: Vec::new(),
            list: FeedList::new(),
            selection: PostSelection::default(),
            back_focus: crate::ui::focus::handle(cx, "history-back", STOP_BACK),
            search_focus: crate::ui::focus::handle(cx, "history-search-stop", STOP_SEARCH),
            aid_focus_done: false,
            folders: Vec::new(),
            folders_read: false,
            folder: None,
            folder_feeds: Vec::new(),
            cleared: false,
            strip_scroll: gpui::ScrollHandle::new(),
            clear_aid_done: false,
        };
        page.open_tab(page.tab, cx);
        page.watch_picker(cx);
        Self::load_folders(cx);
        page
    }

    /// Ensures the tab's feed exists, opening it on first use.
    /// Applies a per-post key to the row the keyboard selected.
    pub(crate) fn handle_post_key(&mut self, key: PostKey, cx: &mut Context<'_, Self>) -> bool {
        let Some(feed) = self.current_feed().map(|tracked| tracked.feed.clone()) else {
            return false;
        };
        let pal = theme::pal(cx);
        let applied = feeds::handle_post_key(&feed, &self.list, &mut self.selection, key, pal, cx);
        if applied {
            cx.notify();
        }
        applied
    }

    /// Applies one of x-web's timeline scroll keys to the page's list.
    pub(crate) fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        self.list.scroll_key(key);
        cx.notify();
    }

    fn open_tab(&mut self, tab: Tab, cx: &mut Context<'_, Self>) {
        if self.feeds.get(tab.index()).is_none_or(Option::is_some) {
            return;
        }
        let mut subscriptions = std::mem::take(&mut self.subscriptions);
        let tracked = TrackedFeed::open(tab.kind(), cx, &mut subscriptions);
        self.subscriptions = subscriptions;
        if let Some(slot) = self.feeds.get_mut(tab.index()) {
            *slot = Some(tracked);
        }
    }

    /// The selected tab's feed, once it has been opened: the folder's
    /// timeline while the saved-posts tab shows one.
    fn current_feed(&self) -> Option<&TrackedFeed> {
        if self.tab == Tab::Bookmarks
            && let Some(id) = self.folder.as_ref()
        {
            return self
                .folder_feeds
                .iter()
                .find(|(folder, _)| folder == id)
                .map(|(_, tracked)| tracked);
        }
        self.feeds.get(self.tab.index()).and_then(Option::as_ref)
    }

    /// A picker opened over this page can create a folder, and either the
    /// picker or this page's own menu can put a post in one: the strip reads
    /// its index back once either lands.
    fn watch_picker(&mut self, cx: &mut Context<'_, Self>) {
        let Some(bus) = service::bus(cx) else {
            return;
        };
        self.subscriptions.push(cx.subscribe(
            &bus,
            |page, _, event: &service::ServiceEvent, cx| {
                if !matches!(event, service::ServiceEvent::BookmarkFolderChanged(_)) {
                    return;
                }
                if let Some(folders) = service::fixture_bookmark_folders(cx) {
                    page.folders = folders;
                    cx.notify();
                } else {
                    Self::load_folders(cx);
                }
            },
        ));
    }

    /// Reads the bookmark folders once; the strip draws when they land.
    fn load_folders(cx: &mut Context<'_, Self>) {
        let read = service::fetch_bookmark_folders(cx);
        cx.spawn(async move |this, cx| {
            let Ok(folders) = read.await else {
                return;
            };
            cx.update(|cx| {
                // The Add to Folder sheet opens on this answer, and a strip
                // that has read once offers its folder edits.
                service::remember_folders(&folders, cx);
                if let Some(page) = this.upgrade() {
                    page.update(cx, |page, cx| page.folders_landed(folders, cx));
                }
            });
        })
        .detach();
    }

    /// Draws a folder list a read returned, and honours the screenshot aid
    /// that opens one folder by id.
    fn folders_landed(&mut self, folders: Vec<BookmarkFolder>, cx: &mut Context<'_, Self>) {
        self.show_folders(folders, cx);
        let Some(wanted) = crate::dev_aid::value("XRS_BOOKMARK_FOLDER") else {
            return;
        };
        if self.folders.iter().any(|folder| folder.id == wanted.trim()) {
            self.select_folder(Some(wanted.trim().to_owned()), cx);
        }
    }

    /// Shows one folder, opening its timeline the first time it is picked;
    /// `None` returns to All Bookmarks.
    fn select_folder(&mut self, folder: Option<String>, cx: &mut Context<'_, Self>) {
        if self.folder == folder {
            return;
        }
        self.folder = folder;
        if let Some(id) = self.folder.clone()
            && !self.folder_feeds.iter().any(|(known, _)| *known == id)
        {
            let mut subscriptions = std::mem::take(&mut self.subscriptions);
            let tracked =
                TrackedFeed::open(FeedKind::BookmarkFolder(id.clone()), cx, &mut subscriptions);
            self.subscriptions = subscriptions;
            self.folder_feeds.push((id, tracked));
        }
        let count = self.item_count(cx);
        self.list.reset_to_top(count);
        // A narrow window can run the folders past the column: bring the
        // picked chip into view.
        if let Some(ix) = chip_index(&self.folders, self.folder.as_deref()) {
            self.strip_scroll.scroll_to_item(ix);
        }
        cx.notify();
    }

    /// Whether the saved posts hold anything "Clear all" can remove.
    fn can_clear(&self, cx: &Context<'_, Self>) -> bool {
        !self.cleared
            && self.tab == Tab::Bookmarks
            && self.folder.is_none()
            && self
                .current_feed()
                .is_some_and(|tracked| !tracked.feed.read(cx).posts().is_empty())
    }

    /// Asks x-web's "Clear all Bookmarks?" question, then sends the delete-all
    /// write and empties the saved-posts pages.
    fn ask_clear(cx: &mut Context<'_, Self>) {
        let weak = cx.weak_entity();
        crate::shell::confirm::ask(
            CLEAR_TITLE,
            Some(CLEAR_BODY),
            CLEAR_LABEL,
            true,
            move |cx| {
                service::write(
                    "BookmarksAllDelete",
                    |api| {
                        api.delete_all_bookmarks()?;
                        Ok(String::new())
                    },
                    Rc::new(|cx, outcome| {
                        if let Err(reason) = outcome {
                            crate::shell::toast::show_message(cx, &reason);
                        }
                    }),
                    cx,
                );
                if let Some(page) = weak.upgrade() {
                    page.update(cx, HistoryPage::clear_saved);
                }
            },
            cx,
        );
    }

    /// Empties every saved-posts page after the clear was confirmed.
    fn clear_saved(&mut self, cx: &mut Context<'_, Self>) {
        self.cleared = true;
        self.folder = None;
        if let Some(tracked) = self.feeds[Tab::Bookmarks.index()].as_ref() {
            tracked.feed.update(cx, service::Feed::clear_saved);
        }
        for (_, tracked) in &self.folder_feeds {
            tracked.feed.update(cx, service::Feed::clear_saved);
        }
        self.list.reset_to_top(1);
        cx.notify();
    }

    /// The number of list items: the selected tab's rows, footer included.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        self.current_feed().map_or(1, |tracked| {
            feeds::post_row_count(tracked.feed.read(cx), None)
        })
    }

    /// A handler that switches tabs, opening the tab's feed and returning the
    /// list to its first row.
    fn select_handler(cx: &Context<'_, Self>) -> SelectHandler {
        let weak = cx.weak_entity();
        Rc::new(move |index, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.select_tab(Tab::from_index(index), cx));
            }
        })
    }

    /// Switches to a tab that is not the current one.
    fn select_tab(&mut self, tab: Tab, cx: &mut Context<'_, Self>) {
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.open_tab(tab, cx);
        let count = self.item_count(cx);
        self.list.reset_to_top(count);
        cx.notify();
    }

    /// The tab content: post rows for the selected feed, each wrapped as its
    /// own Tab stop so a keyboard walk reaches the row before its actions.
    fn rows(&self, pal: Pal) -> RowFn {
        // A folder with nothing saved says so with x-web's saved-posts copy;
        // the tab's own empty state stands for All Bookmarks.
        let (title, body) = if self.folder.is_some() {
            (
                "Save posts for later",
                "Bookmark posts to save them for later.",
            )
        } else {
            self.tab.empty()
        };
        let empty: EmptyFn = Rc::new(move || common::empty_state(pal, title, body));
        let Some(tracked) = self.current_feed() else {
            return Rc::new(move |_, _, _| empty());
        };
        let handler = feeds::feed_action_handler(&tracked.feed);
        let feed = tracked.feed.clone();
        let inner = feeds::post_rows(&tracked.feed, None, Rc::clone(&handler), pal, empty);
        Rc::new(move |ix, window, cx| {
            let post_id = feed.read(cx).posts().get(ix).map(|post| post.id.clone());
            let row = inner(ix, window, cx);
            let Some(post_id) = post_id else {
                // The footer row has no post and takes no stop.
                return row;
            };
            let focus = crate::ui::focus::handle(cx, &format!("history-row-{ix}"), row_stop(ix));
            let open = Rc::clone(&handler);
            let key_id = post_id.clone();
            track_focus_ring(div().w_full().child(row), Some(&focus), window, pal)
                .on_key_down(move |event, window, cx| {
                    if activates(&event.keystroke.key) {
                        open(PostAction::Open(key_id.clone()), window, cx);
                    }
                    cx.stop_propagation();
                })
                .into_any_element()
        })
    }
}

impl HistoryPage {
    /// The horizontal row keeps Clear all visible while the folders scroll.
    fn folder_strip(
        &self,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        // An account without bookmark collections draws no strip at all;
        // one whose slice read answered (even with no folders yet) gets the
        // folder edits.
        if self.tab != Tab::Bookmarks || (self.folders.is_empty() && !self.folders_read) {
            return None;
        }
        let mut chips = div()
            .id("history-folders")
            .flex()
            .items_center()
            .gap(space::XS())
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.strip_scroll)
            .child(folder_scroll_item().child(self.folder_chip(
                0,
                None,
                "All Bookmarks".into(),
                pal,
                window,
                cx,
            )));
        for (index, folder) in self.folders.iter().enumerate() {
            chips = chips.child(self.folder_group(index + 1, folder, pal, window, cx));
        }
        chips = chips.child(folder_scroll_item().child(self.create_folder_button(pal, window, cx)));
        Some(
            div()
                .flex()
                .items_center()
                .gap(space::SM())
                .px(space::LG())
                .py(space::XS())
                .border_b_1()
                .border_color(pal.divider)
                .child(chips)
                .when(self.can_clear(cx), |row| {
                    row.child(Self::clear_link(pal, window, cx))
                })
                .into_any_element(),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "a folder chip is its position, data and render contexts"
    )]
    fn folder_chip(
        &self,
        ix: usize,
        folder: Option<&str>,
        label: String,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let focus = chip_focus(folder, ix, cx);
        if focus.is_focused(window) {
            self.strip_scroll.scroll_to_item(ix);
        }
        let selected = folder == self.folder.as_deref();
        let target = folder.map(str::to_owned);
        let weak = cx.weak_entity();
        let click: ClickHandler = Rc::new(move |_, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.select_folder(target.clone(), cx));
            }
        });
        let chip = div()
            .id("history-folder-chip")
            .key_context(FOLDER_KEYS)
            .min_w_0()
            .h(size::BUTTON())
            .px(space::LG())
            .rounded(radius::PILL())
            .border_1()
            .border_color(if selected { pal.accent } else { pal.border })
            .text_color(if selected { pal.accent } else { pal.fg })
            .when(selected, |el| {
                el.bg(crate::ui::tokens::with_alpha(pal.accent, alpha::WASH))
            })
            .flex()
            .items_center()
            .with_text(type_scale::BODY())
            .font_weight(weight::BOLD)
            .cursor_pointer()
            .hover(move |style| style.bg(pal.hover))
            .child(div().min_w_0().truncate().child(label));
        strip_stop(chip, &focus, click, pal, window)
    }

    fn folder_group(
        &self,
        ix: usize,
        folder: &BookmarkFolder,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        folder_scroll_item()
            .id(ElementId::Name(
                format!("history-folder-group-{}", folder.id).into(),
            ))
            .flex()
            .items_center()
            .child(self.folder_chip(ix, Some(&folder.id), folder.name.clone(), pal, window, cx))
            .child(self.folder_overflow(ix, folder, pal, window, cx))
            .into_any_element()
    }

    fn folder_overflow(
        &self,
        ix: usize,
        folder: &BookmarkFolder,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let focus = crate::ui::focus::handle(
            cx,
            &format!("history-folder-menu-{}", folder.id),
            folder_chip_stop(ix) + 1,
        );
        if focus.is_focused(window) {
            self.strip_scroll.scroll_to_item(ix);
        }
        let weak = cx.weak_entity();
        let folder = folder.clone();
        let opener = focus.clone();
        let scroll = self.strip_scroll.clone();
        let click: ClickHandler = Rc::new(move |window, cx| {
            let Some(page) = weak.upgrade() else {
                return;
            };
            let position = scroll.bounds_for_item(ix).map_or_else(
                || window.mouse_position(),
                |bounds| {
                    gpui::point(
                        bounds.right() + scroll.offset().x - folder_focus_gutter(),
                        bounds.bottom() - folder_focus_gutter(),
                    )
                },
            );
            let edit =
                Self::name_folder_handler(Some(folder.clone()), opener.clone(), page.downgrade());
            let id = folder.id.clone();
            let delete: ClickHandler = Rc::new(move |_, cx| {
                Self::ask_delete_folder(id.clone(), page.downgrade(), cx);
            });
            bookmark_folder_menu::open(position, Some(opener.clone()), edit, delete, cx);
        });
        let more = div()
            .id("history-folder-overflow")
            .size(size::BUTTON())
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::PILL())
            .cursor_pointer()
            .hover(move |style| style.bg(pal.hover))
            .child(icon_el(Icon::More, pal.fg, icon_size::SM()));
        strip_stop(more, &focus, click, pal, window)
    }

    fn create_folder_button(
        &self,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let ix = self.folders.len() + 1;
        let focus = crate::ui::focus::handle(cx, "history-folder-create", STOP_CREATE);
        if focus.is_focused(window) {
            self.strip_scroll.scroll_to_item(ix);
        }
        let click = Self::name_folder_handler(None, focus.clone(), cx.weak_entity());
        let create = div()
            .id("history-folder-create")
            .flex_shrink_0()
            .h(size::BUTTON())
            .px(space::SM())
            .flex()
            .items_center()
            .rounded(radius::PILL())
            .text_color(pal.accent)
            .with_text(type_scale::BODY())
            .cursor_pointer()
            .hover(move |style| style.bg(pal.hover))
            .child("Create Folder");
        strip_stop(create, &focus, click, pal, window)
    }

    fn name_folder_handler(
        folder: Option<BookmarkFolder>,
        opener: FocusHandle,
        page: gpui::WeakEntity<Self>,
    ) -> ClickHandler {
        Rc::new(move |window, cx| {
            if let Some(page) = page.upgrade() {
                page.update(cx, |page, cx| {
                    page.name_folder(folder.as_ref(), opener.clone(), window, cx);
                });
            }
        })
    }

    fn name_folder(
        &self,
        editing: Option<&BookmarkFolder>,
        opener: FocusHandle,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let names = self
            .folders
            .iter()
            .filter(|folder| editing.is_none_or(|current| folder.id != current.id))
            .map(|folder| folder.name.clone())
            .collect();
        let weak = cx.weak_entity();
        bookmark_folder_sheet::open(
            editing,
            names,
            opener,
            Rc::new(move |cx, change| {
                Self::apply_folder_change(weak.clone(), change, cx);
            }),
            window,
            cx,
        );
    }

    fn ask_delete_folder(id: String, page: gpui::WeakEntity<Self>, cx: &mut App) {
        crate::shell::confirm::ask(
            DELETE_TITLE,
            Some(DELETE_BODY),
            "Delete",
            true,
            move |cx| {
                if page.upgrade().is_some() {
                    Self::apply_folder_change(
                        page.clone(),
                        BookmarkFolderChange::Delete(id.clone()),
                        cx,
                    );
                    // The confirmation's opener was deleted. Restore a real stop.
                    let all = chip_focus(None, 0, cx);
                    crate::shell::with_compose_window(cx, move |window, cx| window.focus(&all, cx));
                }
            },
            cx,
        );
    }

    /// Posts one folder edit and draws the list X answers with. The edit runs
    /// off-thread, so the page is found through a weak handle.
    fn apply_folder_change(
        this: gpui::WeakEntity<Self>,
        change: BookmarkFolderChange,
        cx: &mut App,
    ) {
        let message = change.message();
        let done: service::FoldersDone = Rc::new(move |cx, outcome| {
            let folders = match outcome {
                Ok(folders) => folders,
                Err(reason) => {
                    crate::shell::toast::show_message(cx, &reason);
                    return;
                }
            };
            if let Some(message) = message {
                crate::shell::toast::show_message(cx, message);
            }
            if let Some(page) = this.upgrade() {
                page.update(cx, |page, cx| page.show_folders(folders, cx));
            }
        });
        service::change_bookmark_folder(change, done, cx);
    }

    /// Draws the folder index one read or edit returned, dropping the timeline
    /// of a folder that is gone.
    fn show_folders(&mut self, folders: Vec<BookmarkFolder>, cx: &mut Context<'_, Self>) {
        self.folders = folders;
        self.folders_read = true;
        self.folder_feeds
            .retain(|(id, _)| self.folders.iter().any(|folder| folder.id == *id));
        if self
            .folder
            .as_ref()
            .is_some_and(|id| !self.folders.iter().any(|folder| folder.id == *id))
        {
            self.select_folder(None, cx);
        }
        cx.notify();
    }

    fn clear_link(pal: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let focus = crate::ui::focus::handle(cx, "history-clear", STOP_CLEAR);
        let weak = cx.weak_entity();
        let click: ClickHandler = Rc::new(move |_, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |_, cx| Self::ask_clear(cx));
            }
        });
        let link = div()
            .id("history-clear-all")
            .flex_shrink_0()
            .h(size::BUTTON())
            .px(space::SM())
            .flex()
            .items_center()
            .text_color(pal.accent)
            .with_text(type_scale::BODY())
            .cursor_pointer()
            .hover(move |style| style.text_color(pal.accent_hover))
            .child("Clear all");
        strip_stop(link, &focus, click, pal, window)
    }

    /// The bar's search button: x-web keeps it 10px from the column's right
    /// edge, not the bar's 16 (the button box ends on 871 in a column ending
    /// on 881; live r24, and 687 of 698 at 1100). It is the bar's second stop,
    /// and Enter or Space opens the same search the click does.
    fn search_stop(&self, pal: Pal, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        div()
            .mr(-space::XS() - space::XXS())
            .child(
                track_focus_ring(
                    div().flex().flex_shrink_0().child(search_button(pal, cx)),
                    Some(&self.search_focus),
                    window,
                    pal,
                )
                .on_key_down(move |event, window, cx| {
                    if activates(&event.keystroke.key) {
                        nav::navigate(cx, Route::Search(String::new()));
                    }
                    cx.stop_propagation();
                    window.refresh();
                }),
            )
            .into_any_element()
    }

    /// Moves the keyboard to the neighbouring folder chip and picks it, when
    /// one of them holds the focus; returns whether it moved.
    fn step_chips(&mut self, key: &str, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        if self.tab != Tab::Bookmarks || self.folders.is_empty() {
            return false;
        }
        let entries = strip_entries(&self.folders);
        let len = entries.len();
        let Some(current) = entries
            .iter()
            .enumerate()
            .position(|(ix, (folder, _))| chip_focus(folder.as_deref(), ix, cx).is_focused(window))
        else {
            return false;
        };
        let Some(next) = step_chip(current, len, key) else {
            return false;
        };
        crate::ui::focus_visible::note_keyboard();
        if let Some((folder, _)) = entries.get(next) {
            let handle = chip_focus(folder.as_deref(), next, cx);
            window.focus(&handle, cx);
            self.select_folder(folder.clone(), cx);
        }
        true
    }

    /// Screenshot aid: `XRS_BOOKMARKS_CLEAR=ask` opens the "Clear all"
    /// question once the saved posts have loaded, and `done` runs it, so both
    /// states can be captured with no pointer.
    fn clear_aid(&mut self, cx: &mut Context<'_, Self>) {
        if self.clear_aid_done {
            return;
        }
        let Some(mode) = crate::dev_aid::value("XRS_BOOKMARKS_CLEAR") else {
            return;
        };
        let loaded = self.feeds[Tab::Bookmarks.index()]
            .as_ref()
            .is_some_and(|tracked| !tracked.feed.read(cx).posts().is_empty());
        if !loaded {
            return;
        }
        self.clear_aid_done = true;
        if mode.trim() == "ask" {
            Self::ask_clear(cx);
        } else if mode.trim() == "done" {
            self.clear_saved(cx);
        }
    }

    /// Puts the `XRS_HISTORY_FOCUS` ring on its stop once, when the row it
    /// names has loaded.
    fn aid_focus(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.aid_focus_done {
            return;
        }
        let Some(spec) = crate::dev_aid::value("XRS_HISTORY_FOCUS") else {
            return;
        };
        let spec = spec.trim().to_owned();
        let handle = if spec == "back" {
            Some(self.back_focus.clone())
        } else if spec == "search" {
            Some(self.search_focus.clone())
        } else if let Some(rest) = spec.strip_prefix("row:") {
            rest.parse::<usize>().ok().and_then(|ix| {
                let loaded = self
                    .current_feed()
                    .is_some_and(|tracked| tracked.feed.read(cx).posts().len() > ix);
                loaded.then(|| {
                    crate::ui::focus::handle(cx, &format!("history-row-{ix}"), row_stop(ix))
                })
            })
        } else {
            None
        };
        if let Some(handle) = handle {
            self.aid_focus_done = true;
            crate::ui::focus_visible::note_keyboard();
            window.focus(&handle, cx);
        }
    }
}

impl Render for HistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        self.aid_focus(window, cx);
        self.clear_aid(cx);
        let search = self.search_stop(pal, window, cx);
        // x-web's History bar: back, the title 74px into the column, search on
        // the right (bookmarks.png).
        // x-web's History divider sits under the tab strip, not under the
        // title, so the bar itself carries no hairline.
        let back: Option<ClickHandler> =
            crate::ui::components::header::shows_back(nav::can_go_back(cx)).then(|| {
                Rc::new(|_: &mut Window, cx: &mut App| nav::navigate(cx, Route::Back))
                    as ClickHandler
            });
        let header = crate::ui::components::header::header_plain(
            "history-header",
            "History",
            None,
            back,
            Some(search),
            Some(&self.back_focus),
            Some(window),
            pal,
        );
        self.list.sync(self.item_count(cx));
        if let Some(tracked) = self.current_feed() {
            self.list.set_load_more(&tracked.feed);
        }
        if let Some(feed) = self.current_feed().map(|tracked| tracked.feed.clone()) {
            feeds::autoplay_visible_video(&feed, &self.list, window, cx);
        }
        let rows = self.rows(pal);
        let body = div()
            .flex_1()
            .overflow_hidden()
            // x-web's History tabs grow from their labels (Bookmarks with its
            // glyph is wider than Likes), and the strip stops 12px short of a
            // full-width column like the inbox's (ref-history-r13.png).
            .child(tabs_growing_with_icons(
                "history-tabs",
                &TABS,
                self.tab.index(),
                crate::ui::components::tabs::TabInsets::standard(
                    crate::shell::layout::tab_strip_inset(
                        window.viewport_size().width,
                        crate::shell::layout::breakpoint(window.viewport_size().width),
                        &Route::History,
                    ),
                ),
                Self::select_handler(cx),
                pal,
            ))
            .children(self.folder_strip(pal, window, cx))
            .child(
                self.list
                    .render_selected(rows, self.selection.selected(), pal, cx),
            );
        common::page(pal, header, body.into_any_element())
            .key_context("posts")
            .on_action(cx.listener(|this, _: &FirstFolder, window, cx| {
                if this.step_chips("home", window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &LastFolder, window, cx| {
                if this.step_chips("end", window, cx) {
                    cx.stop_propagation();
                }
            }))
            // Left/Right walk the folder chips while one holds the focus.
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if matches!(key, "left" | "right")
                    && this.step_chips(key, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .when_some(
                self.list.scrollbar_overlay(window, cx),
                ParentElement::child,
            )
    }
}

/// The scroll mask clips paint outside an item. Reserve room for its outer
/// keyboard ring so scrolling the item flush to an edge still shows it.
fn folder_scroll_item() -> gpui::Div {
    div().flex_shrink_0().max_w_full().p(folder_focus_gutter())
}

fn folder_focus_gutter() -> gpui::Pixels {
    shadow::RING_SPREAD() + space::XXS()
}

fn chip_focus(folder: Option<&str>, ix: usize, cx: &mut App) -> FocusHandle {
    let key = folder.map_or_else(
        || String::from("history-folder-all"),
        |id| format!("history-folder-select-{id}"),
    );
    crate::ui::focus::handle(cx, &key, folder_chip_stop(ix))
}

fn strip_stop(
    element: gpui::Stateful<gpui::Div>,
    focus: &FocusHandle,
    click: ClickHandler,
    pal: Pal,
    window: &Window,
) -> AnyElement {
    let press = Rc::clone(&click);
    track_focus_ring(element, Some(focus), window, pal)
        .on_click(move |_, window, cx| click(window, cx))
        .on_key_down(move |event, window, cx| {
            if activates(&event.keystroke.key) {
                press(window, cx);
                cx.stop_propagation();
            }
        })
        .into_any_element()
}

/// The Tab stop of a row itself. The post row's six actions claim slots 0..5
/// of the row's band, so the row takes the slot just before them (the
/// previous row's last spare slot), which keeps the walk row, actions, next
/// row without sharing an index.
fn row_stop(ix: usize) -> isize {
    crate::ui::focus::row_index(ix, 0) - 1
}

/// The header's magnifier, which opens search on x.com.
fn search_button(pal: Pal, cx: &mut Context<'_, HistoryPage>) -> AnyElement {
    common::icon_button(
        "history-search",
        Icon::Search,
        pal,
        icon_size::SM(),
        cx,
        Route::Search(String::new()),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        CLEAR_BODY, CLEAR_LABEL, CLEAR_TITLE, STOP_BACK, STOP_CLEAR, STOP_CREATE, STOP_FOLDERS,
        STOP_SEARCH, TABS, Tab, chip_index, folder_chip_stop, row_stop, step_chip, strip_entries,
    };
    use crate::ui::components::activates;
    use crate::ui::focus::{ROW_BASE, ROW_STRIDE, row_index};

    #[test]
    fn the_folder_chips_step_with_the_arrows_and_wrap() {
        let folders = crate::data::fixtures::bookmark_folders();
        let len = strip_entries(&folders).len();
        assert!(len >= 2 && folders.len() + 1 == len);
        // Right/Left walk one chip at a time and wrap at both ends, like the
        // community strip's arrows.
        assert_eq!(step_chip(0, len, "right"), Some(1));
        assert_eq!(
            step_chip(len - 1, len, "right"),
            Some(0),
            "Right wraps to the first"
        );
        assert_eq!(
            step_chip(0, len, "left"),
            Some(len - 1),
            "Left wraps to the last"
        );
        assert_eq!(step_chip(2, len, "left"), Some(1));
        assert_eq!(step_chip(1, len, "home"), Some(0));
        assert_eq!(step_chip(1, len, "end"), Some(len - 1));
        assert_eq!(step_chip(1, len, "tab"), None);
        assert_eq!(step_chip(0, 0, "end"), None);
        // Each folder's overflow stop fits between its chip and the next chip.
        // The strip sits after the header and Clear all, before the rows.
        assert_eq!(folder_chip_stop(0), STOP_FOLDERS);
        assert_eq!(folder_chip_stop(1) - folder_chip_stop(0), 2);
        const _: () = assert!(STOP_SEARCH < STOP_CLEAR && STOP_CLEAR < STOP_FOLDERS);
        assert!(folder_chip_stop(len - 1) + 1 < STOP_CREATE);
        assert!(STOP_CREATE < row_stop(0));
    }

    #[test]
    fn the_selected_chip_is_the_one_the_strip_scrolls_to() {
        let folders = crate::data::fixtures::bookmark_folders();
        // All Bookmarks is the strip's first chip, then each folder in order;
        // a folder the strip does not list has no chip to scroll to.
        assert_eq!(chip_index(&folders, None), Some(0));
        assert_eq!(chip_index(&folders, Some(&folders[1].id)), Some(2));
        assert_eq!(chip_index(&folders, Some("bookmark-folder-missing")), None);
    }

    #[test]
    fn the_clear_all_question_is_x_webs_and_asks_through_the_shared_dialog() {
        // The bundle's copy for the question, its sentence and the pill.
        assert_eq!(CLEAR_TITLE, "Clear all Bookmarks?");
        assert_eq!(CLEAR_LABEL, "Clear all Bookmarks");
        assert!(CLEAR_BODY.starts_with("This can’t be undone"));
        assert!(CLEAR_BODY.ends_with("you’ve added to your Bookmarks."));
        // The shared question paints above every menu it can be asked from,
        // and it is the first overlay ESCAPE_CHAIN hands Escape to (its layer
        // sits under the toast and above the hover card).
        use crate::shell::layer::Layer;
        assert!(Layer::Confirm.priority() > Layer::Menu.priority());
        assert!(Layer::Confirm.priority() > Layer::HoverCard.priority());
        assert!(Layer::Confirm.priority() < Layer::Toast.priority());
    }
    #[test]
    fn the_bookmarks_walk_runs_header_then_row_then_its_actions() {
        // The bar: the back arrow, then the search magnifier.
        use std::hint::black_box;
        assert!(black_box(STOP_BACK) < black_box(STOP_SEARCH));
        // Both sit above the rows and below the page tools.
        assert!(black_box(STOP_SEARCH) < black_box(ROW_BASE - 1));
        assert!(black_box(STOP_BACK) > black_box(601));
        // A row's own stop comes before its first action, and the previous
        // row's last action ends before it: row, actions, next row.
        assert!(row_stop(0) < row_index(0, 0));
        assert_eq!(row_index(0, 0) - row_stop(0), 1);
        assert!(row_index(0, 5) < row_stop(1));
        assert_eq!(row_stop(1) - row_stop(0), ROW_STRIDE);
        // Enter or Space opens the focused row; j does not.
        assert!(activates("enter") && activates("space") && !activates("j"));
    }
    use crate::service::FeedKind;

    #[test]
    fn the_saved_posts_strip_reads_all_then_each_folder() {
        // x-web's strip starts on "All Bookmarks" and then lists the viewer's
        // folders in the slice's order.
        let folders = crate::data::fixtures::bookmark_folders();
        let entries = strip_entries(&folders);
        assert_eq!(entries[0], (None, String::from("All Bookmarks")));
        assert_eq!(entries.len(), folders.len() + 1);
        for (entry, folder) in entries.iter().skip(1).zip(&folders) {
            assert_eq!(entry.0.as_deref(), Some(folder.id.as_str()));
            assert_eq!(entry.1, folder.name);
        }
        // The strip's stops run "Clear all", then the chips, all above the
        // rows and below the bar.
        const _: () = assert!(STOP_SEARCH < STOP_CLEAR && STOP_CLEAR < STOP_FOLDERS);
        assert!(folder_chip_stop(entries.len()) < row_stop(0));
    }

    #[test]
    fn the_history_tabs_match_x_web() {
        let labels: Vec<&str> = TABS.iter().map(|tab| tab.text).collect();
        assert_eq!(labels, ["Bookmarks", "Likes"]);
        assert_eq!(TABS[0].icon, Some(crate::ui::icons::Icon::Bookmarks));
        assert_eq!(TABS[1].icon, Some(crate::ui::icons::Icon::Like));
    }

    #[test]
    fn each_tab_pages_its_own_timeline() {
        assert_eq!(Tab::from_index(0), Tab::Bookmarks);
        assert_eq!(Tab::from_index(1), Tab::Likes);
        assert_eq!(Tab::from_index(9), Tab::Bookmarks);
        assert_eq!(Tab::Bookmarks.kind(), FeedKind::Bookmarks);
        assert_eq!(Tab::Likes.kind(), FeedKind::Likes);
        assert_eq!(Tab::Likes.index(), 1);
    }
}
