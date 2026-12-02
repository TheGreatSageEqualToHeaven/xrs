//! Profile page: the identity header, its tab bar and one feed per tab.
//!
//! The page resolves the routed screen name with the profile query, then draws
//! x-web's profile header - banner, avatar and actions, identity, meta line,
//! counts - followed by the tab bar, all as the scroll list's first row, so
//! the header scrolls away under the sticky page header. Each tab owns its own
//! feed: posts (without reposts), posts and replies, reposts and media (a
//! three-column square grid, like the X apps), and every feed pages on its
//! own. x-web's profile has no Likes tab any more, so none is drawn; liked
//! posts live in History (`FeedKind::Likes`).

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use chrono::DateTime;
use gpui::{
    Anchor, AnyElement, App, Context, ElementId, Entity, FocusHandle, ListOffset, ObjectFit,
    ParentElement, Pixels, Point, Render, Rgba, Subscription, Window, anchored, deferred, div, img,
    point, prelude::*, px,
};
use log::debug;

use crate::data::{ConnectionsTab, Media, MediaKind, Post, User};
use crate::service::{self, AuthState, Feed, FeedKind, ServiceEvent, ServiceEventBus};
use crate::shell::layout::{self, Breakpoint};
use crate::ui::components::avatar::{avatar, name_badges};
use crate::ui::components::button::{
    ButtonSize, ButtonVariant, button, follow_button, follow_handler,
};
use crate::ui::components::format::abbreviated_count;
use crate::ui::components::header::{header_plain, header_plain_faded, header_plain_floating};
use crate::ui::components::menu_step;
use crate::ui::components::rich_text::rich_text;
use crate::ui::components::status;
use crate::ui::components::{Claim, ClickHandler, SelectHandler};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::pages::feeds::{
    self, EmptyFn, FeedList, PostFilter, PostKey, PostSelection, RowFn, ScrollKey, TrackedFeed,
};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};

/// One tab of the profile: its label, the feed behind it and what it draws.
///
/// x-web shows Posts, Replies and Reposts for every account, adds Highlights
/// only for accounts that highlighted posts, and closes with Media. The
/// reference profile (profile.png, 2026-11-30) has no highlights, so its bar
/// reads Posts, Replies, Reposts, Media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    /// The account's own posts.
    Posts,
    /// The account's replies, filtered out of its reply feed.
    Replies,
    /// What the account reposted.
    Reposts,
    /// The posts the account highlighted.
    Highlights,
    /// The account's subscriber-only posts (x-web's "Subs").
    Subs,
    /// The account's photos and videos, drawn as a grid.
    Media,
}

impl Tab {
    /// The tab's label.
    fn label(self) -> &'static str {
        match self {
            Self::Posts => "Posts",
            Self::Replies => "Replies",
            Self::Reposts => "Reposts",
            Self::Highlights => "Highlights",
            Self::Subs => "Subs",
            Self::Media => "Media",
        }
    }

    /// The feed behind the tab.
    fn kind(self, user_id: &str, order: PostOrder) -> FeedKind {
        let id = user_id.to_owned();
        match self {
            Self::Posts if order == PostOrder::MostLiked => FeedKind::UserMostLiked(id),
            Self::Posts => FeedKind::User(id),
            Self::Replies => FeedKind::UserReplies(id),
            Self::Reposts => FeedKind::UserReposts(id),
            Self::Highlights => FeedKind::UserHighlights(id),
            Self::Subs => FeedKind::UserSubs(id),
            Self::Media => FeedKind::UserMedia(id),
        }
    }

    /// The posts predicate of the tab: the API already scopes the feed, but
    /// `UserTweets` still carries the account's reposts, which x-web keeps for
    /// the Reposts tab.
    fn filter(self) -> Option<PostFilter> {
        match self {
            Self::Posts => Some(Rc::new(|post: &Post| post.reposted_by.is_none())),
            // The reply feed groups each answer with the post it answers, and
            // x-web draws that parent above the reply under the same rail. A
            // conversation module's rows carry no "Replying to" (the rail says
            // it), so every member of a thread stays: the parent through
            // `thread_len` as much as the answer.
            Self::Replies => Some(Rc::new(|post: &Post| {
                post.replying_to.is_some() || post.thread_len > 1
            })),
            _ => None,
        }
    }

    /// Whether the tab carries x-web's filter chevron and opens a menu.
    fn owns_menu(self) -> bool {
        matches!(self, Self::Posts | Self::Media)
    }
}

/// The tabs the account shows.
///
/// The current web client draws no Highlights tab: its own DOM for
/// x.com/elonmusk shows Posts, Replies, Reposts, Subs and Media although the
/// payload reports 1,132 highlighted posts
/// (`highlights_info.highlighted_tweets`, `can_highlight_tweets: true`), and
/// x.com/NASA and x.com/nasa are the same. The enum keeps the variant
/// for its empty-state copy and tests, but the bar never lists it.
///
/// **Articles** is drawn only on some profiles (x.com/X's DOM has it after
/// Media) and no field in the profile payload tells them apart: @X and
/// @elonmusk carry the same keys (the differences are `professional_type`
/// "Business" vs "Creator", which cannot be the rule, and nothing about
/// articles). The tab's timeline is `UserArticlesTweets` and its fetch takes
/// an `isPaymentsEnrolled` flag that comes from a payments lookup outside
/// this payload, so this client cannot gate the tab and does not draw it.
///
/// Subs is x-web's subscriber-only timeline. It follows the subscription
/// *count*, not the pill: @elonmusk hides his subscriptions (no Subscribe
/// button) yet still shows the tab.
fn tabs_for(user: &User) -> Vec<Tab> {
    let mut tabs = vec![Tab::Posts, Tab::Replies, Tab::Reposts];
    if user.has_subscriptions {
        tabs.push(Tab::Subs);
    }
    tabs.push(Tab::Media);
    tabs
}

/// How many faces the "Followed by ..." facepile draws before it stops.
const FACE_COUNT: usize = 3;

/// The profile header's Tab stops.
///
/// They sit above every other page's stops - the shell's chrome ends at 302
/// (the composer modal's run is 300..307), the post page's composer tools take
/// 400..406 - and below `focus::ROW_BASE` (1000), where timeline rows start.
/// The order is x-web's reading order: the page bar's back arrow, the ⋯ menu,
/// the primary action (Follow or Edit profile), then the tab strip.
pub(crate) const STOP_BACK: isize = 500;
pub(crate) const STOP_MORE: isize = 501;
pub(crate) const STOP_ACTION: isize = 502;
/// The tab filter menu's own stop: it takes focus only while the menu is open
/// from the keyboard, so it sits in the band but not in the Tab walk.
pub(crate) const STOP_MENU: isize = 503;
/// The counts row's two links: Following, then Followers.
pub(crate) const STOP_FOLLOWING: isize = 504;
pub(crate) const STOP_FOLLOWERS: isize = 505;
/// The professional category row, which opens the Categories sheet; it is
/// the last chrome stop, after the counts and before the tab strip.
pub(crate) const STOP_CATEGORY: isize = 508;
/// The banner and avatar, which the photo viewer hands focus back to. They are
/// not part of the Tab walk (the pictures are opened with the pointer), but
/// they are stops so Escape from the viewer can land on the one that opened it.
pub(crate) const STOP_BANNER_PHOTO: isize = 506;
pub(crate) const STOP_AVATAR_PHOTO: isize = 507;
/// The first tab stop; the strip's tabs follow in order.
pub(crate) const STOP_TAB_BASE: isize = 510;
/// How many tab stops the strip reserves (x-web draws at most five tabs).
pub(crate) const MAX_TAB_STOPS: usize = 6;

/// What a key does on one of the header's keyboard stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopKey {
    /// Enter or Space: the stop acts as its click does.
    Activate,
    /// Escape: the stop lets go and the page keeps the keyboard.
    Leave,
}

/// The key rule for every header stop: Enter and Space activate, Escape
/// returns focus to the page (the element blurs and the shell's own Escape,
/// which walks back, is told to stand down).
fn stop_key(key: &str) -> Option<StopKey> {
    match key {
        "enter" | "space" => Some(StopKey::Activate),
        "escape" => Some(StopKey::Leave),
        _ => None,
    }
}

/// The Escape half of every header stop: let go and keep the shell's own
/// Escape from walking back. Returns whether it took the key.
fn stop_leave(key: &str, window: &mut Window, cx: &mut App) -> bool {
    if stop_key(key) != Some(StopKey::Leave) {
        return false;
    }
    window.blur(cx);
    cx.stop_propagation();
    true
}

/// The header's Tab order as tab indices, for the given number of tabs.
fn header_stops(tab_count: usize) -> Vec<isize> {
    let mut stops = vec![
        STOP_BACK,
        STOP_MORE,
        STOP_ACTION,
        STOP_FOLLOWING,
        STOP_FOLLOWERS,
        STOP_CATEGORY,
    ];
    stops.extend((0..tab_count.min(MAX_TAB_STOPS)).map(|tab| STOP_TAB_BASE + tab.cast_signed()));
    stops
}
/// Whether the profile column is too narrow for the full-size header art.
///
/// The column is the timeline width capped by what the shell leaves beside the
/// rail, so the test mirrors the shell's own arithmetic.
fn compact_header(window: &Window) -> bool {
    let width = window.viewport_size().width;
    let rail = if width >= tokens::breakpoint::RAIL_EXPANDED {
        tokens::size::RAIL_EXPANDED()
    } else {
        tokens::size::RAIL_COLLAPSED()
    };
    let column = tokens::size::TIMELINE().min(width - rail - tokens::size::RAIL_GAP());
    column < tokens::size::PROFILE_COMPACT_MIN()
}
/// The line a tab adds above its rows: "Pinned" above the account's pinned
/// post on the Posts tab, and "<name> reposted" on the Reposts tab, where the
/// account's own name leads the line (elon-reposts).
///
/// Neither is in the timeline payload: the pinned id lives on the account and
/// the repost tab implies who reposted the entry.
fn tab_decorator(tab: Tab, pinned: Option<&str>, name: &str) -> Decorate {
    match tab {
        Tab::Posts => {
            let pinned = pinned.map(str::to_owned);
            Rc::new(move |post: &mut Post| {
                // Fixture feeds suffix their sample ids, so the pinned id also
                // matches the paginated copy of that post.
                let matches = pinned.as_deref().is_some_and(|pinned| {
                    post.id == pinned
                        || post
                            .id
                            .strip_prefix(pinned)
                            .is_some_and(|rest| rest.starts_with('-'))
                });
                if matches {
                    post.is_pinned = true;
                }
            })
        }
        Tab::Reposts => {
            let name = name.to_owned();
            Rc::new(move |post: &mut Post| {
                if post.reposted_by.take().is_some() {
                    post.social_context = Some(format!("{name} reposted"));
                }
            })
        }
        _ => Rc::new(|_: &mut Post| {}),
    }
}

/// Callback that opens a tab's filter menu at an anchor point. The menu takes
/// focus and starts its arrow-key highlight on the current choice, whether a
/// click or the keyboard opened it.
type MenuHandler = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// Callback that applies a choice from the posts tab's filter menu.
type OrderHandler = Rc<dyn Fn(PostOrder, &mut Window, &mut App)>;

/// Callback for a key inside an open tab menu (arrows, Enter/Space, Escape).
type MenuKeyHandler = Rc<dyn Fn(&gpui::KeyDownEvent, &mut Window, &mut App)>;

/// Which timeline the Posts tab shows: x-web's "Filter Posts" menu, whose
/// "Most liked" is the same `UserTweets` read with `sortByMostLiked` set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum PostOrder {
    /// The timeline's own order (x-web's "Most recent").
    #[default]
    Recent,
    /// Likes first (x-web's "Most liked").
    MostLiked,
}

impl PostOrder {
    /// The row label x-web's "Filter Posts" menu prints.
    fn label(self) -> &'static str {
        match self {
            Self::Recent => "Most recent",
            Self::MostLiked => "Most liked",
        }
    }
}

/// The rows the "Filter Posts" menu lists, in order.
fn order_choices() -> [PostOrder; 2] {
    [PostOrder::Recent, PostOrder::MostLiked]
}

/// The rows the media filter menu lists, in order.
fn filter_choices() -> [MediaFilter; 2] {
    [MediaFilter::Videos, MediaFilter::Photos]
}

/// Callback that applies a media filter choice.
type FilterHandler = Rc<dyn Fn(MediaFilter, &mut Window, &mut App)>;

/// Hook that labels a post the way the selected tab implies.
type Decorate = Rc<dyn Fn(&mut Post)>;

/// The media tab's filter, which x-web's "Videos" dropdown switches between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaFilter {
    /// Videos and animated GIFs, the filter x-web's media route opens on.
    Videos,
    /// Still photos.
    Photos,
}

impl MediaFilter {
    /// The label the media tab shows while this filter is active.
    fn label(self) -> &'static str {
        match self {
            Self::Videos => "Videos",
            Self::Photos => "Photos",
        }
    }

    /// Whether a media item belongs to the filter.
    fn matches(self, media: &Media) -> bool {
        match self {
            Self::Videos => media.kind != MediaKind::Photo,
            Self::Photos => media.kind == MediaKind::Photo,
        }
    }
}

/// How long a resolved profile and its feeds stay reusable. x-web refreshes a
/// profile in the background when it is reopened inside this window, so the
/// page never fetches the same timeline twice in a minute.
const PROFILE_CACHE_TTL: Duration = Duration::from_secs(60);

/// How many profiles the session keeps before the oldest is dropped.
const PROFILE_CACHE_LIMIT: usize = 8;

/// A profile this session already resolved: its header, the tabs it shows and
/// the feeds opened so far, so navigating back to it is instant.
struct CachedProfile {
    user: User,
    tabs: Vec<Tab>,
    feeds: Vec<Option<Entity<Feed>>>,
    fetched_at: Instant,
}

thread_local! {
    /// Profiles resolved this session, keyed by viewer and handle. Entities
    /// are UI-thread objects, so the cache lives on the UI thread.
    static PROFILES: RefCell<HashMap<String, CachedProfile>> = RefCell::new(HashMap::new());
    /// Translated bios fetched in this account session, keyed by account id.
    static BIO_TRANSLATIONS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// The cache key of a profile: the viewer plus the handle, so switching
/// accounts never shows another session's profile.
fn cache_key(handle: &str, cx: &App) -> String {
    let viewer = match service::auth_state(cx) {
        AuthState::LoggedIn(Some(me)) => me.id,
        _ => String::new(),
    };
    cache_key_for(&viewer, handle)
}

/// The cache key's shape, split out so a test can pin it: X handles are
/// case-insensitive, the account id keeps two viewers apart.
fn cache_key_for(viewer: &str, handle: &str) -> String {
    format!("{viewer}/{}", handle.to_ascii_lowercase())
}

/// Reads a cached profile, when the session still has it.
fn cached_profile(key: &str) -> Option<CachedProfile> {
    PROFILES.with(|cache| {
        let cache = cache.borrow();
        let entry = cache.get(key)?;
        Some(CachedProfile {
            user: entry.user.clone(),
            tabs: entry.tabs.clone(),
            feeds: entry.feeds.clone(),
            fetched_at: entry.fetched_at,
        })
    })
}

/// Stores (or refreshes) a resolved profile and the feeds it has open.
fn remember_profile(key: &str, entry: CachedProfile) {
    PROFILES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= PROFILE_CACHE_LIMIT && !cache.contains_key(key) {
            // Oldest first: the map is small and only ever grows by one.
            if let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, entry)| entry.fetched_at)
                .map(|(key, _)| key.clone())
            {
                cache.remove(&oldest);
            }
        }
        cache.insert(key.to_owned(), entry);
    });
}

/// Restarts a cached profile's freshness window after its timeline was
/// refetched, so the next visit inside a minute reuses it.
fn touch_profile(key: &str) {
    PROFILES.with(|cache| {
        if let Some(entry) = cache.borrow_mut().get_mut(key) {
            entry.fetched_at = Instant::now();
        }
    });
}

/// Drops every cached profile, for a session change.
pub(crate) fn clear_profiles() {
    PROFILES.with(|cache| cache.borrow_mut().clear());
}

/// Clears translated profile text when the signed-in account changes.
pub(crate) fn clear_bio_translations() {
    BIO_TRANSLATIONS.with(|cache| cache.borrow_mut().clear());
}

/// How many translated bios the session keeps before it starts over.
const BIO_TRANSLATIONS_LIMIT: usize = 64;

fn cached_bio_translation(user_id: &str) -> Option<String> {
    BIO_TRANSLATIONS.with(|cache| cache.borrow().get(user_id).cloned())
}

/// Remembers a translated bio, bounded like the other session caches.
fn remember_bio_translation(user_id: &str, text: String) {
    BIO_TRANSLATIONS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= BIO_TRANSLATIONS_LIMIT && !cache.contains_key(user_id) {
            cache.clear();
        }
        cache.insert(user_id.to_owned(), text);
    });
}

#[cfg(test)]
pub(crate) fn seed_cache(key: &str, user: User) -> impl Fn() -> bool {
    remember_profile(
        key,
        CachedProfile {
            user,
            tabs: Vec::new(),
            feeds: Vec::new(),
            fetched_at: Instant::now(),
        },
    );
    let key = key.to_owned();
    move || cached_profile(&key).is_some()
}

/// Profile surface populated from a screen name in the route.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the page's load, missing, follows and startup-aid state are independent flags"
)]
pub struct ProfilePage {
    screen_name: String,
    user: Option<User>,
    loading: bool,
    error: Option<String>,
    generation: u64,
    /// Set when X resolved the handle to nothing, which is how a deleted or
    /// never-existing account answers.
    missing: bool,
    /// The viewer's follows that also follow this account, for the
    /// "Followed by ..." row, and whether that query has answered yet (x-web
    /// prints a line either way for another account).
    followed_by: Vec<User>,
    followed_by_loaded: bool,
    /// Whether the resolved profile came from the live API, so a route that
    /// answered from fixtures before the session landed can refetch.
    source_live: Option<bool>,
    /// The selected tab's index into `tabs`, the tabs this account shows,
    /// and one feed slot per tab.
    tab: usize,
    tabs: Vec<Tab>,
    /// The media tab's active filter, and the position of its open dropdown.
    media_filter: MediaFilter,
    media_menu: Option<Point<Pixels>>,
    /// The row the arrows highlight in each open tab menu, when it was opened
    /// from the keyboard.
    post_menu_highlight: Option<usize>,
    media_menu_highlight: Option<usize>,
    /// The menu's keyboard focus (one menu is open at a time), and whether the
    /// next paint should take it because the keyboard opened the menu.
    menu_focus: FocusHandle,
    menu_wants_focus: bool,
    /// The posts tab's order (x-web's "Filter Posts" dropdown) and the
    /// position of its open dropdown.
    post_order: PostOrder,
    post_menu: Option<Point<Pixels>>,
    /// Whether the live answer to a "Most liked" read has been checked for the
    /// sort X was asked for, so the notice shows once per page.
    most_liked_checked: bool,
    feeds: Vec<Option<TrackedFeed>>,
    subscriptions: Vec<Subscription>,
    list: FeedList,
    /// The row the keyboard selected on the current tab's timeline.
    selection: PostSelection,
    /// A scroll offset the `XRS_PROFILE_SCROLL` screenshot aid asks for, and how
    /// many frames it has been re-applied for (a feed page arriving resets the
    /// list, so the jump is repeated across the first few frames).
    startup_scroll: Option<Pixels>,
    startup_frames: u16,
    /// The point `XRS_PROFILE_MENU=x,y` asks the ⋯ menu to open at.
    startup_menu: Option<Point<Pixels>>,
    /// Whether `XRS_PROFILE_AVATAR=1` asks for the avatar's photo viewer.
    startup_avatar: bool,
    /// Whether `XRS_PROFILE_BANNER=1` asks for the banner's.
    startup_banner: bool,
    /// Whether `XRS_VERIFIED_POPOVER=1` asks for the badge's card.
    startup_verified: bool,
    /// Whether `XRS_CATEGORY_SHEET=1` asks for the professional-category sheet.
    startup_category: bool,
    /// Whether `XRS_UNFOLLOW_CONFIRM=1` asks for the Unfollow question.
    startup_unfollow: bool,
    /// The row `XRS_PROFILE_SELECT=<n>` starts selected, so a capture can show
    /// the ring j/k puts on a timeline row.
    startup_select: Option<usize>,
    /// The scroll position each tab was left at, so switching back returns to
    /// it instead of the top (x-web keeps each tab's place).
    tab_scroll: Vec<Option<ListOffset>>,
    /// A saved position still to restore, and how many frames it has been
    /// re-applied for (the list lays out after the tab's rows change).
    restore: Option<(ListOffset, u8)>,
    /// The header's keyboard stops (see `header_stops`), created once when the
    /// page opens and kept by the focus registry so they survive re-renders.
    back_focus: FocusHandle,
    more_focus: FocusHandle,
    action_focus: FocusHandle,
    following_focus: FocusHandle,
    followers_focus: FocusHandle,
    /// The professional category row, when the account has one.
    category_focus: FocusHandle,
    /// The Translate bio link's state and the text it fetched.
    bio_translation: BioTranslation,
    translated_bio: Option<String>,
    banner_photo_focus: FocusHandle,
    avatar_photo_focus: FocusHandle,
    tab_focus: Vec<FocusHandle>,
    /// The tab strip's horizontal scroll: a 150% text scale no longer fits
    /// four tabs in a phone's column, and x-web's strip scrolls rather than
    /// clipping the last one.
    strip_scroll: gpui::ScrollHandle,
    /// Whether the viewer chose "View posts" on a blocked profile, which lifts
    /// x-web's blocked state for this visit.
    show_blocked: bool,
    /// Whether `XRS_BLOCK_REVEAL=1` starts with that choice already made, for
    /// the screenshot of the revealed timeline.
    reveal_aid: bool,
    /// Whether this render draws x-web's blocked state instead of the tab's
    /// rows (the header card and tab strip stay).
    blocked: bool,
    /// Whether this render draws x-web's "You're blocked" state: the account
    /// blocked the viewer, so the header stands but no timeline is fetched.
    blocked_by: bool,
}

impl ProfilePage {
    /// Steps the Translate bio link: fetch the translation, then hide and
    /// re-show it (x-web's Translate bio, Show original and Show translated
    /// bio).
    fn step_translation(&mut self, cx: &mut Context<'_, Self>) {
        match self.bio_translation {
            BioTranslation::None => {
                let Some(user) = self.user.clone() else {
                    return;
                };
                if let Some(text) = cached_bio_translation(&user.id) {
                    self.translated_bio = Some(text);
                    self.bio_translation = BioTranslation::Showing;
                    cx.notify();
                    return;
                }
                self.bio_translation = BioTranslation::Translating;
                cx.notify();
                let task = service::fetch_bio_translation(&user.id, cx);
                cx.spawn(async move |this, cx| {
                    let answer = task.await;
                    this.update(cx, |page, cx| {
                        if let Ok(text) = answer {
                            remember_bio_translation(&user.id, text.clone());
                            page.translated_bio = Some(text);
                            page.bio_translation = BioTranslation::Showing;
                        } else {
                            page.bio_translation = BioTranslation::None;
                            crate::shell::toast::show_message(cx, "Unable to fetch translation");
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            BioTranslation::Showing => {
                self.bio_translation = BioTranslation::Hidden;
                cx.notify();
            }
            BioTranslation::Hidden => {
                self.bio_translation = BioTranslation::Showing;
                cx.notify();
            }
            BioTranslation::Translating => {}
        }
    }
    /// Applies a per-post key to the row the keyboard selected.
    /// Applies one of x-web's timeline scroll keys to the page's list.
    pub(crate) fn scroll_keys(&mut self, key: ScrollKey, cx: &mut Context<'_, Self>) {
        self.list.scroll_key(key);
        cx.notify();
    }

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

    /// Starts resolving the profile for a screen name from the navigator.
    ///
    /// The rail's Profile entry routes with an empty name, meaning "my
    /// profile", so an empty route resolves to the signed-in account. While
    /// that account is still loading, the auth event retries the resolve.
    #[expect(
        clippy::too_many_lines,
        reason = "the page's fields are one constructor, like the shell's"
    )]
    pub fn new(screen_name: String, cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(&bus, Self::on_service_event));
        }
        // The header's keyboard order, allocated once: back, ⋯, the primary
        // action, then the strip's tabs (see `header_stops`).
        let stops = header_stops(MAX_TAB_STOPS);
        let (back_stop, more_stop, action_stop) = (stops[0], stops[1], stops[2]);
        let (following_stop, followers_stop) = (stops[3], stops[4]);
        let mut page = Self {
            screen_name: resolve_screen_name(&screen_name, cx),
            user: None,
            loading: true,
            error: None,
            generation: 0,
            missing: false,
            followed_by: Vec::new(),
            followed_by_loaded: false,
            source_live: None,
            tab: 0,
            tabs: Vec::new(),
            media_filter: startup_filter(),
            media_menu: None,
            post_menu_highlight: None,
            media_menu_highlight: None,
            menu_focus: crate::ui::focus::handle(cx, "profile-tab-menu", STOP_MENU),
            menu_wants_focus: false,
            post_order: startup_order(),
            post_menu: startup_posts_menu(),
            most_liked_checked: false,
            feeds: Vec::new(),
            subscriptions,
            list: FeedList::new(),
            selection: PostSelection::default(),
            startup_scroll: startup_scroll(),
            startup_frames: 0,
            startup_menu: startup_menu(),
            startup_avatar: crate::dev_aid::value("XRS_PROFILE_AVATAR")
                .is_some_and(|value| value == "1"),
            startup_banner: crate::dev_aid::value("XRS_PROFILE_BANNER")
                .is_some_and(|value| value == "1"),
            startup_verified: crate::dev_aid::value("XRS_VERIFIED_POPOVER")
                .is_some_and(|value| value == "1"),
            startup_category: crate::dev_aid::value("XRS_CATEGORY_SHEET")
                .is_some_and(|value| value == "1"),
            startup_unfollow: crate::dev_aid::value("XRS_UNFOLLOW_CONFIRM")
                .is_some_and(|value| value == "1"),
            startup_select: startup_select(),
            tab_scroll: Vec::new(),
            restore: None,
            // Screenshot aid: `XRS_BLOCK_REVEAL=1` starts with "View posts"
            // already pressed, so the revealed timeline can be captured. Kept
            // apart from the click's flag because a fetch resets that one.
            reveal_aid: crate::dev_aid::value("XRS_BLOCK_REVEAL").is_some_and(|value| value == "1"),
            back_focus: crate::ui::focus::handle(cx, "profile-back", back_stop),
            more_focus: crate::ui::focus::handle(cx, "profile-more", more_stop),
            action_focus: crate::ui::focus::handle(cx, "profile-action", action_stop),
            following_focus: crate::ui::focus::handle(cx, "profile-following", following_stop),
            followers_focus: crate::ui::focus::handle(cx, "profile-followers", followers_stop),
            category_focus: crate::ui::focus::handle(cx, "profile-category", STOP_CATEGORY),
            bio_translation: BioTranslation::None,
            translated_bio: None,
            strip_scroll: gpui::ScrollHandle::new(),
            banner_photo_focus: crate::ui::focus::handle(
                cx,
                "profile-banner-photo",
                STOP_BANNER_PHOTO,
            ),
            avatar_photo_focus: crate::ui::focus::handle(
                cx,
                "profile-avatar-photo",
                STOP_AVATAR_PHOTO,
            ),
            tab_focus: stops[5..]
                .iter()
                .enumerate()
                .map(|(tab, stop)| {
                    crate::ui::focus::handle(cx, &format!("profile-tab-{tab}"), *stop)
                })
                .collect(),
            show_blocked: false,
            blocked: false,
            blocked_by: false,
        };
        if page.screen_name.is_empty() {
            page.loading = false;
            if !service::is_logged_in(cx) {
                page.error = Some(String::from("Sign in to view your profile"));
            }
            return page;
        }
        // A profile this session already opened comes back instantly: its
        // header and feeds are reused, and the header is refreshed behind them
        // so the counts stay honest without the page flashing.
        let key = cache_key(&page.screen_name, cx);
        if let Some(entry) = cached_profile(&key) {
            let age = entry.fetched_at.elapsed();
            debug!(
                "profile @{}: cache hit after {}s, {} feeds",
                page.screen_name,
                age.as_secs(),
                entry.feeds.iter().flatten().count()
            );
            page.loading = false;
            page.user = Some(entry.user);
            page.tabs = entry.tabs;
            page.tab = startup_tab(&page.tabs);
            let mut subscriptions = std::mem::take(&mut page.subscriptions);
            page.feeds = entry
                .feeds
                .into_iter()
                .map(|feed| feed.map(|feed| TrackedFeed::adopt(feed, cx, &mut subscriptions)))
                .collect();
            page.subscriptions = subscriptions;
            page.open_tab(page.tab, cx);
            // The header always refreshes in the background; the tab's page is
            // only fetched again once the cached one is older than the window.
            debug!(
                "profile @{}: reusing {} cached feed(s), refreshing the header",
                page.screen_name,
                page.feeds.iter().flatten().count()
            );
            if age >= PROFILE_CACHE_TTL {
                debug!(
                    "profile @{}: cached page is {}s old, refreshing",
                    page.screen_name,
                    age.as_secs()
                );
                if let Some(tracked) = page.feeds.get(page.tab).and_then(Option::as_ref) {
                    tracked.feed.update(cx, Feed::refresh);
                }
                touch_profile(&key);
            }
            page.start_fetch(cx);
            return page;
        }
        debug!("profile @{}: cache miss", page.screen_name);
        page.start_fetch(cx);
        page
    }

    /// Resolves an empty or still-waiting screen name once the session lands,
    /// and keeps the signed-in account's own header in step with its saved
    /// profile.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        // A mute or block changes the header and the blocked state, so any
        // moderation outcome redraws the page from the store.
        if matches!(event, ServiceEvent::Moderation { .. }) {
            cx.notify();
            return;
        }
        let ServiceEvent::Auth(state) = event else {
            return;
        };
        let AuthState::LoggedIn(profile) = &**state else {
            // Signing out drops every profile this session cached.
            if matches!(
                **state,
                AuthState::LoggedOut | AuthState::Error(_) | AuthState::Unknown
            ) {
                clear_profiles();
            }
            return;
        };
        // A route opened before the session landed read fixtures; now that the
        // live client is installed the profile (and its numeric id) is fetched
        // again, and the tab feeds are dropped so they reopen against it.
        let live_now = !service::use_fixtures(cx);
        if self.source_live.is_some_and(|live| live != live_now)
            && !self.screen_name.trim().is_empty()
        {
            self.feeds.clear();
            self.tabs.clear();
            self.user = None;
            self.start_fetch(cx);
            return;
        }
        if self.user.is_some() {
            self.sync_auth_profile(profile.as_ref(), cx);
            return;
        }
        if self.screen_name.trim().is_empty() {
            self.screen_name = resolve_screen_name("", cx);
            if !self.screen_name.is_empty() {
                self.error = None;
                self.start_fetch(cx);
            }
        }
    }

    /// Replaces the header's account when the edited profile belongs to it.
    fn sync_auth_profile(&mut self, profile: Option<&User>, cx: &mut Context<'_, Self>) {
        let Some(profile) = profile else {
            return;
        };
        if !profile.screen_name.eq_ignore_ascii_case(&self.screen_name) {
            return;
        }
        self.user = Some(profile.clone());
        cx.notify();
    }

    /// Resolves the profile, dropping stale answers via the generation guard.
    fn start_fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let screen_name = self.screen_name.clone();
        self.source_live = Some(!service::use_fixtures(cx));
        self.loading = true;
        self.error = None;
        self.show_blocked = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_user(&screen_name, cx));
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| {
                page.apply_fetch(generation, fetched, cx);
            }) {
                debug!("profile page closed before its user arrived: {err}");
            }
        })
        .detach();
    }

    /// Applies the resolved profile when it is still the latest one, opening
    /// the selected tab's feed.
    fn apply_fetch(
        &mut self,
        generation: u64,
        fetched: Result<User, String>,
        cx: &mut Context<'_, Self>,
    ) {
        if generation != self.generation {
            debug!("dropping a stale profile from generation {generation}");
            return;
        }
        self.loading = false;
        self.missing = false;
        match fetched {
            // An account X cannot resolve comes back empty; x-web answers the
            // same way with its "This account doesn't exist" page.
            Ok(user) if user.suspended => self.user = Some(user),
            Ok(user) if user.screen_name.is_empty() => self.missing = true,
            Ok(user) => {
                // A background refresh keeps the feeds already on screen; a
                // different account (or tab set) starts from empty slots.
                let tabs = tabs_for(&user);
                if tabs != self.tabs {
                    self.tabs = tabs;
                    self.feeds = std::iter::repeat_with(|| None)
                        .take(self.tabs.len())
                        .collect();
                    self.tab_scroll = vec![None; self.tabs.len()];
                    self.tab = startup_tab(&self.tabs);
                }
                self.user = Some(user);
                self.open_tab(self.tab, cx);
                self.fetch_followed_by(cx);
                self.remember(cx);
            }
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// Loads the mutual follows x-web names under the counts of another
    /// account's profile; the viewer's own profile never shows that row.
    ///
    /// The answer is dropped when the page has moved to a different account.
    fn fetch_followed_by(&mut self, cx: &mut Context<'_, Self>) {
        // A refresh keeps the row on screen until the new answer lands, so a
        // cached profile never flashes its mutual follows away.
        if !self.followed_by_loaded {
            self.followed_by.clear();
        }
        let Some(user) = self.user.as_ref() else {
            return;
        };
        if is_me(user, cx) || user.id.is_empty() {
            return;
        }
        let id = user.id.clone();
        let subject = id.clone();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::fetch_followers_you_know(&subject, cx));
            let fetched = task.await;
            let users = fetched.unwrap_or_default();
            if let Err(err) = this.update(cx, |page, cx| {
                if page.user.as_ref().is_some_and(|user| user.id == id) {
                    page.followed_by = users;
                    page.followed_by_loaded = true;
                    cx.notify();
                }
            }) {
                debug!("profile page closed before its mutual follows arrived: {err}");
            }
        })
        .detach();
    }

    /// Ensures the tab's feed exists, opening it on first use.
    ///
    /// Each tab keeps its feed, so switching back shows the pages already
    /// loaded instead of fetching them again.
    fn open_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if self.feeds.get(tab).is_none_or(Option::is_some) {
            return;
        }
        let Some(user_id) = self.user.as_ref().map(|user| user.id.clone()) else {
            return;
        };
        let Some(kind) = self
            .tabs
            .get(tab)
            .map(|tab| tab.kind(&user_id, self.post_order))
        else {
            return;
        };
        let mut subscriptions = std::mem::take(&mut self.subscriptions);
        let tracked = TrackedFeed::open(kind, cx, &mut subscriptions);
        self.subscriptions = subscriptions;
        if let Some(slot) = self.feeds.get_mut(tab) {
            *slot = Some(tracked);
        }
        self.remember(cx);
    }

    /// Stores this page's header and feeds so the next visit reuses them.
    fn remember(&self, cx: &Context<'_, Self>) {
        let Some(user) = self.user.as_ref() else {
            return;
        };
        let key = cache_key(&self.screen_name, cx);
        let feeds = self
            .feeds
            .iter()
            .map(|feed| feed.as_ref().map(|tracked| tracked.feed.clone()))
            .collect();
        let fetched_at = cached_profile(&key).map_or_else(Instant::now, |entry| entry.fetched_at);
        remember_profile(
            &key,
            CachedProfile {
                user: user.clone(),
                tabs: self.tabs.clone(),
                feeds,
                fetched_at,
            },
        );
    }

    /// The selected tab's feed, once it has been opened.
    fn current_feed(&self) -> Option<&TrackedFeed> {
        self.feeds.get(self.tab).and_then(Option::as_ref)
    }

    /// The selected tab.
    fn current_tab(&self) -> Tab {
        self.tabs.get(self.tab).copied().unwrap_or(Tab::Posts)
    }

    /// The posts filter of the selected tab.
    ///
    /// x-web's media tab is a timeline of the account's posts, narrowed to the
    /// active filter (its videos by default, its photos through the menu), so
    /// the filter becomes a predicate over the same feed.
    fn tab_filter(&self) -> Option<PostFilter> {
        if self.current_tab() == Tab::Media {
            let filter = self.media_filter;
            return Some(Rc::new(move |post: &Post| {
                post.media.iter().any(|media| filter.matches(media))
            }));
        }
        self.current_tab().filter()
    }

    /// The number of list items: the header row plus the tab's rows.
    fn item_count(&self, cx: &Context<'_, Self>) -> usize {
        // A blocked (or blocked-by) profile draws the header card plus its
        // state, and a protected one the card plus its notice.
        if self.blocked || self.blocked_by {
            return 2;
        }
        if self
            .user
            .as_ref()
            .is_some_and(|user| shows_protected(user, cx))
        {
            return 2;
        }
        let Some(tracked) = self.current_feed() else {
            return 2;
        };
        let feed = tracked.feed.read(cx);
        1 + feeds::post_row_count(feed, self.tab_filter().as_ref())
    }

    /// The sticky header's subtitle: the tab's count, as x-web shows it.
    ///
    /// The media tab names its own tally, which X ships with the profile.
    fn subtitle(&self, user: &User, _cx: &Context<'_, Self>) -> String {
        // The media tab always names its own tally, even at zero
        // (x-web prints "0 photos & videos" for an account without media).
        // Counts use x-web's profile form: "4,028 posts", "15.7K posts".
        if self.current_tab() == Tab::Media {
            return format!("{} photos & videos", abbreviated_count(user.media_count));
        }
        format!("{} posts", abbreviated_count(user.posts_count))
    }

    /// The sticky bar: name and count, faded on a phone as the avatar scrolls
    /// under it (x-web's app behaviour; the desktop bar stays opaque).
    fn sticky_header(
        &self,
        user: &User,
        subtitle: &str,
        back: ClickHandler,
        window: &Window,
        pal: Pal,
    ) -> AnyElement {
        let width = window.viewport_size().width;
        let mode = layout::breakpoint(width);
        // x-web's bar paints nothing at the top of the page, so the banner runs
        // to its foot with no edge; once the list scrolls, content passes under
        // the translucent bar (which is what "floats over the banner" means).
        let scrolled = self.list.first_item_offset() > tokens::space::XS();
        if mode != Breakpoint::Compact {
            if !scrolled {
                return header_plain_floating(
                    "profile-header",
                    user.name.as_str(),
                    Some(subtitle),
                    Some(back),
                    Some(header_trailing(pal)),
                    1.0,
                    Some(&self.back_focus),
                    Some(window),
                    pal,
                );
            }
            return header_plain(
                "profile-header",
                user.name.as_str(),
                Some(subtitle),
                Some(back),
                Some(header_trailing(pal)),
                Some(&self.back_focus),
                Some(window),
                pal,
            );
        }
        let column = layout::column_width(width, mode, &Route::Profile(user.screen_name.clone()));
        let banner = column / tokens::ratio::BANNER;
        let offset = self.list.first_item_offset();
        let opacity = compact_bar_title_opacity(offset, banner);
        if !scrolled {
            return header_plain_floating(
                "profile-header",
                user.name.as_str(),
                Some(subtitle),
                Some(back),
                Some(header_trailing(pal)),
                opacity,
                Some(&self.back_focus),
                Some(window),
                pal,
            );
        }
        // On the phone the bar turns into a solid X-app header as soon as
        // there is content under it: GPUI has no backdrop blur, and the
        // translucent surface would show the identity block's name through the
        // bar (a doubled name). The title keeps fading in on top of the solid
        // surface while the avatar slides under it.
        div()
            .bg(pal.bg)
            .child(header_plain_faded(
                "profile-header",
                user.name.as_str(),
                Some(subtitle),
                Some(back),
                Some(header_trailing(pal)),
                opacity,
                Some(&self.back_focus),
                Some(window),
                pal,
            ))
            .into_any_element()
    }
    /// A handler that switches tabs, opening the tab's feed and returning the
    /// list to its first row.
    fn select_handler(cx: &Context<'_, Self>) -> SelectHandler {
        let weak = cx.weak_entity();
        Rc::new(move |tab, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.select_tab(tab, cx));
            }
        })
    }

    /// Switches to a real tab that is not the current one.
    fn select_tab(&mut self, tab: usize, cx: &mut Context<'_, Self>) {
        if tab >= self.tabs.len() || tab == self.tab {
            return;
        }
        debug!(
            "profile tab -> {}",
            self.tabs.get(tab).map_or("-", |tab| tab.label())
        );
        // Remember where the tab being left was, and put the next one back
        // where it was left (or at the top on its first visit).
        let leaving = self.list.position();
        if let Some(slot) = self.tab_scroll.get_mut(self.tab) {
            *slot = Some(leaving);
        }
        self.tab = tab;
        self.media_menu = None;
        self.open_tab(tab, cx);
        let count = self.item_count(cx);
        match self.tab_scroll.get(tab).copied().flatten() {
            Some(position) => self.restore = Some((position, 4)),
            None => self.list.reset_to_top(count),
        }
        cx.notify();
    }

    /// The rows of the list: the header card, then the selected tab's content.
    #[expect(
        clippy::too_many_lines,
        reason = "the row factory covers the header card, the blocked state and the tab's rows"
    )]
    fn rows(&self, user: &User, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> RowFn {
        let spec = CardSpec {
            user: user.clone(),
            me: is_me(user, cx),
            pal,
            tab: self.tab,
            tabs: self.tabs.clone(),
            filter: self.media_filter,
            followed_by: self.followed_by.clone(),
            followed_by_loaded: self.followed_by_loaded,
            compact: compact_header(window),
            more_focus: Some(self.more_focus.clone()),
            action_focus: Some(self.action_focus.clone()),
            following_focus: Some(self.following_focus.clone()),
            followers_focus: Some(self.followers_focus.clone()),
            category_focus: Some(self.category_focus.clone()),
            banner_photo_focus: Some(self.banner_photo_focus.clone()),
            avatar_photo_focus: Some(self.avatar_photo_focus.clone()),
            strip_scroll: self.strip_scroll.clone(),
            tab_focus: self.tab_focus.clone(),
            bio: shown_bio(
                user.bio.as_deref(),
                self.translated_bio.as_deref(),
                self.bio_translation,
            ),
            translation: self.bio_translation,
            translate: translate_handler(cx),
        };
        let select = Self::select_handler(cx);
        let open_menu = Some(Self::media_menu_handler(cx));
        let open_posts_menu = Some(Self::post_menu_handler(cx));
        let edit = edit_handler();
        let empty = tab_empty(
            self.current_tab(),
            &user.screen_name,
            self.media_filter,
            pal,
        );
        if shows_protected(user, cx) {
            let protected = user.clone();
            return Rc::new(move |ix, window, _| {
                if ix == 0 {
                    card(
                        &spec,
                        Rc::clone(&select),
                        open_posts_menu.clone(),
                        open_menu.clone(),
                        Rc::clone(&edit),
                        window,
                    )
                } else {
                    protected_state(&protected, pal)
                }
            });
        }
        if self.blocked_by {
            let name = user.clone();
            return Rc::new(move |ix, window, _| {
                if ix == 0 {
                    card(
                        &spec,
                        Rc::clone(&select),
                        open_posts_menu.clone(),
                        open_menu.clone(),
                        Rc::clone(&edit),
                        window,
                    )
                } else {
                    blocked_by_state(&name, pal)
                }
            });
        }
        if self.blocked {
            let weak = cx.weak_entity();
            let reveal: ClickHandler = Rc::new(move |_, cx| {
                if let Some(page) = weak.upgrade() {
                    page.update(cx, |page, cx| {
                        page.show_blocked = true;
                        page.blocked = false;
                        cx.notify();
                    });
                }
            });
            let name = user.clone();
            return Rc::new(move |ix, window, _| {
                if ix == 0 {
                    card(
                        &spec,
                        Rc::clone(&select),
                        open_posts_menu.clone(),
                        open_menu.clone(),
                        Rc::clone(&edit),
                        window,
                    )
                } else {
                    blocked_state(&name, pal, Rc::clone(&reveal))
                }
            });
        }
        let Some(tracked) = self.current_feed() else {
            return Rc::new(move |ix, window, _| {
                if ix == 0 {
                    card(
                        &spec,
                        Rc::clone(&select),
                        open_posts_menu.clone(),
                        open_menu.clone(),
                        Rc::clone(&edit),
                        window,
                    )
                } else {
                    empty()
                }
            });
        };
        let handler = feeds::feed_action_handler(&tracked.feed);
        let decorate = tab_decorator(
            self.current_tab(),
            self.user
                .as_ref()
                .and_then(|user| user.pinned_tweet_id.as_deref()),
            &user.name,
        );
        let body = feeds::post_rows_with(
            &tracked.feed,
            self.tab_filter(),
            // The "Most liked" page is asked of X sorted, and ordered here too
            // because X answers it in the plain timeline order (r36 probe).
            self.post_order == PostOrder::MostLiked,
            // x-web's media tab draws a video's poster without the play
            // circle; an inline video in a post keeps it.
            self.current_tab() == Tab::Media,
            handler,
            pal,
            empty,
            move |post| decorate(post),
        );
        Rc::new(move |ix, window, cx| {
            if ix == 0 {
                card(
                    &spec,
                    Rc::clone(&select),
                    open_posts_menu.clone(),
                    open_menu.clone(),
                    Rc::clone(&edit),
                    window,
                )
            } else {
                body(ix - 1, window, cx)
            }
        })
    }

    /// A handler that opens (or closes) the media tab's filter menu at a
    /// window position.
    fn media_menu_handler(cx: &Context<'_, Self>) -> MenuHandler {
        let weak = cx.weak_entity();
        Rc::new(move |position, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.toggle_media_menu(position, cx));
            }
        })
    }

    /// Opens the media filter menu at a click, or closes an open one.
    fn toggle_media_menu(&mut self, position: Point<Pixels>, cx: &mut Context<'_, Self>) {
        self.media_menu = if self.media_menu.is_some() {
            None
        } else {
            // The menu opens on the current choice, as an ARIA menu does, and
            // takes focus so arrows, Enter and Escape work straight away.
            self.media_menu_highlight = Some(
                filter_choices()
                    .iter()
                    .position(|choice| *choice == self.media_filter)
                    .unwrap_or(0),
            );
            self.menu_wants_focus = true;
            Some(position)
        };
        self.post_menu = None;
        self.post_menu_highlight = None;
        cx.notify();
    }

    /// A handler that applies a media filter choice.
    fn choose_filter_handler(cx: &Context<'_, Self>) -> FilterHandler {
        let weak = cx.weak_entity();
        Rc::new(move |filter, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.choose_media_filter(filter, cx));
            }
        })
    }

    /// A handler that closes whichever tab filter menu is open.
    fn close_menu_handler(cx: &Context<'_, Self>) -> ClickHandler {
        let weak = cx.weak_entity();
        Rc::new(move |_window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| {
                    page.media_menu = None;
                    page.post_menu = None;
                    page.media_menu_highlight = None;
                    page.post_menu_highlight = None;
                    cx.notify();
                });
            }
        })
    }

    /// A handler that opens (or closes) the posts tab's filter menu at a
    /// click.
    fn post_menu_handler(cx: &Context<'_, Self>) -> MenuHandler {
        let weak = cx.weak_entity();
        Rc::new(move |position, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.toggle_post_menu(position, cx));
            }
        })
    }

    /// The open tab filter menu, if any: the posts tab's "Filter Posts" or the
    /// media tab's photo/video choice.
    fn tab_menu(&self, pal: Pal, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let weak = cx.weak_entity();
        let key: MenuKeyHandler = Rc::new(move |event, window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.menu_key(event, window, cx));
            }
        });
        if let Some(position) = self.post_menu {
            let choose = Self::choose_order_handler(cx);
            let close = Self::close_menu_handler(cx);
            return Some(posts_menu(
                position,
                self.post_order,
                self.post_menu_highlight,
                &self.menu_focus,
                key,
                pal,
                choose,
                close,
            ));
        }
        self.media_menu.map(|position| {
            let choose = Self::choose_filter_handler(cx);
            let close = Self::close_menu_handler(cx);
            media_menu(
                position,
                self.media_filter,
                self.media_menu_highlight,
                &self.menu_focus,
                key,
                pal,
                choose,
                close,
            )
        })
    }

    /// Opens the posts filter menu at a click, or closes an open one.
    fn toggle_post_menu(&mut self, position: Point<Pixels>, cx: &mut Context<'_, Self>) {
        self.post_menu = if self.post_menu.is_some() {
            None
        } else {
            self.post_menu_highlight = Some(
                order_choices()
                    .iter()
                    .position(|choice| *choice == self.post_order)
                    .unwrap_or(0),
            );
            self.menu_wants_focus = true;
            Some(position)
        };
        self.media_menu = None;
        self.media_menu_highlight = None;
        cx.notify();
    }

    /// Arrow, Enter/Space and Escape inside an open tab menu.
    ///
    /// The menu is a dropdown, not a focus trap: Escape closes it and stops
    /// the shell's Escape (which would walk back), and the page keeps focus on
    /// the menu's own handle while it is up.
    fn menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let key = event.keystroke.key.as_str();
        // Tab stays in the menu, like the ⋯ menu and x-web's popovers.
        if crate::ui::components::menu_traps(key) {
            cx.stop_propagation();
            return;
        }
        if self.post_menu.is_some() {
            let choices = order_choices();
            match (key, menu_step(self.post_menu_highlight, choices.len(), key)) {
                ("escape", _) => {
                    self.post_menu = None;
                    self.post_menu_highlight = None;
                    cx.notify();
                }
                ("enter" | "space", Some(ix)) => {
                    if let Some(order) = choices.get(ix) {
                        self.choose_post_order(*order, cx);
                    }
                }
                (_, Some(ix)) => {
                    self.post_menu_highlight = Some(ix);
                    cx.notify();
                }
                _ => return,
            }
            cx.stop_propagation();
            let _ = window;
            return;
        }
        if self.media_menu.is_some() {
            let choices = filter_choices();
            match (
                key,
                menu_step(self.media_menu_highlight, choices.len(), key),
            ) {
                ("escape", _) => {
                    self.media_menu = None;
                    self.media_menu_highlight = None;
                    cx.notify();
                }
                ("enter" | "space", Some(ix)) => {
                    if let Some(filter) = choices.get(ix) {
                        self.choose_media_filter(*filter, cx);
                    }
                }
                (_, Some(ix)) => {
                    self.media_menu_highlight = Some(ix);
                    cx.notify();
                }
                _ => return,
            }
            cx.stop_propagation();
        }
    }

    /// A handler that applies a posts order choice.
    fn choose_order_handler(cx: &Context<'_, Self>) -> OrderHandler {
        let weak = cx.weak_entity();
        Rc::new(move |order, _window, cx| {
            if let Some(page) = weak.upgrade() {
                page.update(cx, |page, cx| page.choose_post_order(order, cx));
            }
        })
    }

    /// Switches the posts order and returns the tab to its first row.
    ///
    /// x-web's "Most liked" is a different read of the same account timeline,
    /// so the Posts slot is reopened on the feed that asks for it instead of
    /// reordering the page already loaded.
    fn choose_post_order(&mut self, order: PostOrder, cx: &mut Context<'_, Self>) {
        self.post_menu = None;
        self.post_menu_highlight = None;
        self.menu_wants_focus = false;
        if self.post_order == order {
            cx.notify();
            return;
        }
        self.post_order = order;
        self.most_liked_checked = false;
        if let Some(ix) = self.tabs.iter().position(|tab| *tab == Tab::Posts) {
            if let Some(slot) = self.feeds.get_mut(ix) {
                *slot = None;
            }
            self.open_tab(ix, cx);
        }
        let count = self.item_count(cx);
        self.list.reset_to_top(count);
        cx.notify();
    }

    /// Switches the media filter and returns the grid to its first row.
    fn choose_media_filter(&mut self, filter: MediaFilter, cx: &mut Context<'_, Self>) {
        self.media_menu = None;
        self.media_menu_highlight = None;
        self.menu_wants_focus = false;
        if self.media_filter != filter {
            self.media_filter = filter;
            self.open_tab(self.tab, cx);
            let count = self.item_count(cx);
            self.list.reset_to_top(count);
        }
        cx.notify();
    }

    /// x-web's suspended sentence, as its message table compounds it: the words
    /// up to the link, then the link's label, then the full stop.
    const SUSPENDED_TITLE: &str = "Account suspended";
    const SUSPENDED_SENTENCE: &str = "X suspends accounts which violate the ";
    const SUSPENDED_RULES_LABEL: &str = "X Rules";
    /// Where the sentence's "X Rules" link goes: x-web's rules hub. The bundle's
    /// string is a compound whose component carries the URL, and that component is
    /// not in the captured chunk.
    const SUSPENDED_RULES_URL: &str = "https://help.x.com/en/rules-and-policies";

    /// The suspended page's centred block: the heavy title over the sentence, its
    /// "X Rules" a link at the end.
    fn suspended_notice(pal: Pal) -> AnyElement {
        let mut body = String::from(Self::SUSPENDED_SENTENCE);
        let start = body.len();
        body.push_str(Self::SUSPENDED_RULES_LABEL);
        let range = start..body.len();
        body.push('.');
        let links = vec![crate::ui::components::rich_text::RichLink {
            range,
            action: crate::ui::components::post::PostAction::OpenUrl(String::from(
                Self::SUSPENDED_RULES_URL,
            )),
        }];
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(tokens::size::EMPTY_STATE_MAX())
                    .max_w_full()
                    .px(tokens::space::XL())
                    .pt(tokens::space::XXXL())
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .with_text(tokens::type_scale::EMPTY_TITLE())
                            .font_weight(tokens::weight::HEAVY)
                            .text_color(pal.fg)
                            .mb(tokens::space::SM())
                            .child(Self::SUSPENDED_TITLE),
                    )
                    .child(
                        div()
                            .with_text(tokens::type_scale::BODY())
                            .text_color(pal.fg_secondary)
                            .child(crate::ui::components::rich_text::rich_text_prepared(
                                ElementId::Name("suspended-rules".into()),
                                body.into(),
                                Rc::from(links),
                                pal,
                                crate::ui::components::rich_text::nav_handler(),
                                Claim::new(),
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The page x-web draws when the handle resolves to no account:
    /// a plain Profile header over "This account doesn't exist".
    fn missing_page(pal: Pal) -> impl IntoElement {
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let header = header_plain(
            "profile-header",
            "Profile",
            None,
            Some(back),
            None,
            None,
            None,
            pal,
        );
        common::page(
            pal,
            header.into_any_element(),
            // The profile's empty state sits 14px further left than the
            // timeline one (profile-other.png).
            common::empty_state_inset(
                pal,
                "This account doesn’t exist",
                "Try searching for another.",
                tokens::space::XL(),
            ),
        )
    }

    /// The page x-web draws for a suspended account: a plain Profile header
    /// over "Account suspended" and the sentence its message table compounds
    /// ("X suspends accounts which violate the " + the "X Rules" link).
    fn suspended_page(pal: Pal) -> impl IntoElement {
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let header = header_plain(
            "profile-header",
            "Profile",
            None,
            Some(back),
            None,
            None,
            None,
            pal,
        );
        common::page(
            pal,
            header.into_any_element(),
            Self::suspended_notice(pal).into_any_element(),
        )
    }

    /// The body while the profile is unresolved: a loading or retry row.
    fn pending_body(&self, pal: Pal, cx: &Context<'_, Self>) -> impl IntoElement {
        let row = match self.error.as_deref() {
            Some(message) => status::failed_state(
                message,
                feeds::page_retry(&cx.entity(), ProfilePage::start_fetch),
                pal,
            ),
            None => status::loading_state(pal),
        };
        div().flex_1().child(row)
    }

    /// The full page while the profile is unresolved: the same root builder as
    /// the resolved page so render keeps a single return type.
    fn unresolved(&self, pal: Pal, cx: &Context<'_, Self>) -> impl IntoElement {
        let title = if self.screen_name.trim().is_empty() {
            "Profile"
        } else {
            self.screen_name.as_str()
        };
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let header = header_plain(
            "profile-header",
            title,
            None,
            Some(back),
            Some(header_trailing(pal)),
            None,
            None,
            pal,
        );
        common::page(
            pal,
            header.into_any_element(),
            self.pending_body(pal, cx).into_any_element(),
        )
    }
}

impl ProfilePage {
    /// Opens a profile picture when a screenshot aid or a deep link asks for
    /// one: `XRS_PROFILE_AVATAR`, `XRS_PROFILE_BANNER`, or an
    /// `x.com/<handle>/photo` link that arrived before the profile resolved.
    fn open_startup_photos(&mut self, user: &User, cx: &mut Context<'_, Self>) {
        if std::mem::take(&mut self.startup_avatar) {
            let full = original_avatar(&user.avatar_url);
            if !full.is_empty() {
                open_photo(
                    &full,
                    crate::shell::media_viewer::PhotoFrame::Avatar,
                    None,
                    cx,
                );
            }
        }
        if std::mem::take(&mut self.startup_banner)
            && let Some(url) = user
                .banner_url
                .as_deref()
                .and_then(crate::data::models::image_url_allowed)
        {
            open_photo(
                url,
                crate::shell::media_viewer::PhotoFrame::Banner,
                None,
                cx,
            );
        }
        // A deep link (x.com/<handle>/photo) asked for one of this account's
        // pictures; it opens once the profile it names has resolved.
        if let Some(banner) = take_profile_photo(cx, &user.screen_name) {
            if banner {
                if let Some(url) = user
                    .banner_url
                    .as_deref()
                    .and_then(crate::data::models::image_url_allowed)
                {
                    open_photo(
                        url,
                        crate::shell::media_viewer::PhotoFrame::Banner,
                        None,
                        cx,
                    );
                }
            } else {
                let full = original_avatar(&user.avatar_url);
                if !full.is_empty() {
                    open_photo(
                        &full,
                        crate::shell::media_viewer::PhotoFrame::Avatar,
                        None,
                        cx,
                    );
                }
            }
        }
    }
}

impl Render for ProfilePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        // x-web draws a suspended account's own page, not the 404 one.
        if self.user.as_ref().is_some_and(|user| user.suspended) {
            return Self::suspended_page(pal).into_any_element();
        }
        if self.missing {
            return Self::missing_page(pal).into_any_element();
        }
        let Some(user) = self.user.clone() else {
            return self.unresolved(pal, cx).into_any_element();
        };
        // A follow toggled anywhere else (who-to-follow, search) must show on
        // this header too, so the store's state wins over the fetched payload.
        let user = service::follow_store::render(&user, cx).into_owned();
        // A mute or block from the ⋯ menu must show on this header too.
        let user = service::moderation::render(&user, cx).into_owned();
        self.blocked = blocked_for(&user, self.show_blocked || self.reveal_aid);
        self.blocked_by = user.blocked_by;
        self.run_startup_aids(&user, window, cx);
        let subtitle = self.subtitle(&user, cx);
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let header = self.sticky_header(&user, &subtitle, back, window, pal);
        self.list.sync(self.item_count(cx));
        if let Some((position, frames)) = self.restore {
            // The list re-lays out after the tab's rows change, so the saved
            // position is re-applied for a few frames.
            cx.on_next_frame(window, move |page, _window, cx| {
                page.list.scroll_to_position(position);
                page.restore = (frames > 1).then(|| (position, frames - 1));
                cx.notify();
            });
        }
        if let Some(offset) = self.startup_scroll {
            // The list has not been laid out on the frame the page appears, and
            // a page of posts arriving afterwards resets it, so the jump is
            // repeated until well past the screenshot harness's wait (a page
            // can land a few seconds in, and re-applying only briefly left a
            // late capture at the top of the page).
            if self.startup_frames < 900 {
                self.startup_frames += 1;
                cx.on_next_frame(window, move |page, window, cx| {
                    page.list.scroll_to_first_item_offset(offset);
                    // Keep the fade's offset honest while the first page lands.
                    cx.notify();
                    let _ = window;
                });
            } else {
                self.startup_scroll = None;
            }
            self.list.scroll_to_first_item_offset(offset);
        }
        if let Some(tracked) = self.current_feed() {
            self.list.set_load_more(&tracked.feed);
        }
        if let Some(feed) = self.current_feed().map(|tracked| tracked.feed.clone()) {
            feeds::autoplay_visible_video(&feed, &self.list, window, cx);
        }
        self.check_most_liked(cx);
        // A tab menu takes the keyboard as soon as it opens (its own stop),
        // so arrows, Enter and Escape work without a click.
        if self.menu_wants_focus && (self.post_menu.is_some() || self.media_menu.is_some()) {
            self.menu_wants_focus = false;
            window.focus(&self.menu_focus, cx);
        }
        let body = self.body(&user, pal, window, cx);
        let menu = self.tab_menu(pal, cx);
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(pal.bg)
            .text_color(pal.fg)
            .child(header)
            .child(body)
            .when_some(menu, ParentElement::child)
            .when_some(
                self.list.scrollbar_overlay(window, cx),
                ParentElement::child,
            )
            .key_context("posts")
            .into_any_element()
    }
}

impl ProfilePage {
    /// The screenshot aids that open an overlay or a viewer (the ⋯ menu, the
    /// category sheet, the badge card, the Unfollow question and the photo
    /// viewers), none of which a headless run can reach.
    fn run_startup_aids(&mut self, user: &User, window: &mut Window, cx: &mut Context<'_, Self>) {
        // `XRS_PROFILE_TRANSLATED=1` shows the bio's translation, so its
        // state can be captured without pressing the link.
        if self.translated_bio.is_none() && crate::dev_aid::aid("XRS_PROFILE_TRANSLATED").is_some()
        {
            self.translated_bio = Some(crate::data::fixtures::translated_bio());
            self.bio_translation = BioTranslation::Showing;
        }
        // `XRS_PROFILE_SELECT=<row>` starts with that timeline row selected,
        // so a capture can show the ring j/k puts on the row under it.
        if let Some(ix) = self.startup_select.take() {
            self.selection.select(Some(ix));
        }
        // `XRS_PROFILE_FOCUS=back|more|action|following|followers|category|tab:<n>`
        // puts the keyboard on
        // one of the header's stops once, so the ring can be captured without
        // typing a Tab.
        if let Some(which) = crate::dev_aid::value("XRS_PROFILE_FOCUS") {
            let target = match which.trim() {
                "back" => Some(self.back_focus.clone()),
                "more" => Some(self.more_focus.clone()),
                "action" => Some(self.action_focus.clone()),
                "following" => Some(self.following_focus.clone()),
                "followers" => Some(self.followers_focus.clone()),
                "category" => Some(self.category_focus.clone()),
                other => other
                    .strip_prefix("tab:")
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| self.tab_focus.get(n))
                    .cloned(),
            };
            if let Some(handle) = target
                && !handle.is_focused(window)
            {
                crate::ui::focus_visible::note_keyboard();
                window.focus(&handle, cx);
            }
        }
        if let Some(position) = self.startup_menu.take() {
            crate::shell::profile_menu::open(user, position, None, cx);
            // `XRS_MENU_ASK=block|unblock|mute|unmute` runs that row's action
            // through the same path a click takes, so the confirm's place over
            // the menu can be captured.
            if let Some(which) = crate::dev_aid::value("XRS_MENU_ASK") {
                crate::shell::profile_menu::aid_ask(user, &which, cx);
            }
        }
        if std::mem::take(&mut self.startup_category) {
            crate::shell::category_sheet::open(cx);
        }
        if std::mem::take(&mut self.startup_verified) {
            // Screenshot point: under the name row's badge.
            let here = point(
                tokens::size::HOVER_CARD() - tokens::space::XXL(),
                tokens::size::HEADER() * 6.5,
            );
            crate::shell::verified_sheet::open(user, here, cx);
        }
        if std::mem::take(&mut self.startup_unfollow) {
            // The pill's own handler asks the question without sending it.
            let ask = follow_handler(user);
            ask(window, cx);
        }
        self.open_startup_photos(user, cx);
    }

    /// Checks the live "Most liked" page once: X answers the read in the plain
    /// timeline order (the r36 probe saw the same ids with and without
    /// `sortByMostLiked`), so the page is ordered here and a toast says so.
    fn check_most_liked(&mut self, cx: &mut Context<'_, Self>) {
        if self.most_liked_checked || self.post_order != PostOrder::MostLiked {
            return;
        }
        if self.current_tab() != Tab::Posts {
            return;
        }
        let Some(posts) = self
            .current_feed()
            .map(|tracked| tracked.feed.read(cx).posts().to_vec())
        else {
            return;
        };
        if posts.is_empty() {
            return;
        }
        self.most_liked_checked = true;
        if !service::use_fixtures(cx) && !feeds::posts_run_by_likes(&posts) {
            crate::shell::toast::show_message(
                cx,
                "X returned this timeline unsorted; the page is ordered by likes",
            );
        }
    }

    /// The area under the header: the blocked state, or the selected tab's
    /// timeline.
    ///
    /// x-web replaces a blocked profile's timeline with "@handle is blocked"
    /// and a "View posts" pill; the tab strip above it stays.
    fn body(
        &mut self,
        user: &User,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let rows = self.rows(user, pal, window, cx);
        div()
            .flex_1()
            .overflow_hidden()
            .child(
                self.list
                    .render_selected(rows, self.selection.selected(), pal, cx),
            )
            .into_any_element()
    }
}

/// The Translate bio link's state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum BioTranslation {
    /// No translation yet: the link offers to make one.
    #[default]
    None,
    /// The read is running.
    Translating,
    /// The translation replaced the bio.
    Showing,
    /// A translation is held but the account's own bio is drawn.
    Hidden,
}

impl BioTranslation {
    /// The link's label: x-web's Translate bio, then the translator's
    /// Show original / Show translated bio pair.
    fn label(self) -> &'static str {
        match self {
            Self::None => "Translate bio",
            Self::Translating => "Translating...",
            Self::Showing => "Show original",
            Self::Hidden => "Show translated bio",
        }
    }

    /// Whether the header draws the translation instead of the account's bio.
    fn shows_translation(self) -> bool {
        self == Self::Showing
    }
}

/// The bio the header draws: the translation while it is showing, otherwise
/// the account's own.
fn shown_bio(
    original: Option<&str>,
    translated: Option<&str>,
    state: BioTranslation,
) -> Option<String> {
    if state.shows_translation()
        && let Some(translated) = translated
    {
        return Some(translated.to_owned());
    }
    original.map(str::to_owned)
}
/// What the profile header card draws, gathered once per render.
#[derive(Clone)]
struct CardSpec {
    user: User,
    /// Whether the header belongs to the signed-in account.
    me: bool,
    pal: Pal,
    /// The selected tab's index and the tabs this account shows, which own
    /// the bar's labels and underline.
    tab: usize,
    tabs: Vec<Tab>,
    /// The media tab's active filter, which names its label.
    filter: MediaFilter,
    /// The viewer's mutual follows, for the "Followed by" row.
    followed_by: Vec<User>,
    /// Whether that query has answered, so an empty list can say so.
    followed_by_loaded: bool,
    /// Whether the column is too narrow for the full-size header art.
    compact: bool,
    /// The header's keyboard stops below the back arrow, which the page's own
    /// bar draws: the ⋯ menu, the primary action, the two count links and one
    /// per tab.
    more_focus: Option<FocusHandle>,
    action_focus: Option<FocusHandle>,
    following_focus: Option<FocusHandle>,
    followers_focus: Option<FocusHandle>,
    /// The category row's stop, when the account has a category.
    category_focus: Option<FocusHandle>,
    /// The banner and avatar pictures' stops, which their viewers return to.
    banner_photo_focus: Option<FocusHandle>,
    avatar_photo_focus: Option<FocusHandle>,
    tab_focus: Vec<FocusHandle>,
    /// The bio the header draws (the translation while it shows).
    bio: Option<String>,
    /// The Translate bio link's state and handler.
    translation: BioTranslation,
    translate: ClickHandler,
    /// The tab strip's scroll handle (see the page field).
    strip_scroll: gpui::ScrollHandle,
}

/// The tab a screenshot run opens first (`XRS_PROFILE_TAB=replies|reposts|
/// highlights|media`); normal launches start on Posts.
/// The media filter a screenshot run opens with (`XRS_MEDIA_FILTER=photos`);
/// normal launches open on Videos, like x-web's media route.
/// The point a screenshot run opens the profile menu at
/// (`XRS_PROFILE_MENU=<x>,<y>`).
fn startup_menu() -> Option<Point<Pixels>> {
    startup_point("XRS_PROFILE_MENU")
}

/// The posts order a screenshot run starts with (`XRS_POSTS_ORDER=most_liked`),
/// so the "Most liked" timeline can be captured without opening the menu.
fn startup_order() -> PostOrder {
    match crate::dev_aid::value("XRS_POSTS_ORDER").as_deref() {
        Some("most_liked") => PostOrder::MostLiked,
        _ => PostOrder::default(),
    }
}

/// The point a screenshot run opens the posts tab's filter menu at
/// (`XRS_POSTS_MENU=<x>,<y>`).
fn startup_posts_menu() -> Option<Point<Pixels>> {
    startup_point("XRS_POSTS_MENU")
}

/// A "<x>,<y>" window point from the named environment variable.
fn startup_point(name: &str) -> Option<Point<Pixels>> {
    let value = crate::dev_aid::value(name)?;
    let (x, y) = value.trim().split_once(',')?;
    Some(point(
        px(x.trim().parse().ok()?),
        px(y.trim().parse().ok()?),
    ))
}
/// The scroll offset a screenshot run opens with (`XRS_PROFILE_SCROLL=<px>`),
/// so the sticky bar's fade can be captured without driving the window.
fn startup_scroll() -> Option<Pixels> {
    crate::dev_aid::value("XRS_PROFILE_SCROLL")
        .and_then(|value| value.trim().parse::<f32>().ok())
        .map(px)
}

/// The row a screenshot run starts with selected (`XRS_PROFILE_SELECT=<n>`);
/// j/k move the same selection, so the ring it draws is the one the timeline
/// keys put on a row.
fn startup_select() -> Option<usize> {
    crate::dev_aid::value("XRS_PROFILE_SELECT").and_then(|value| value.trim().parse().ok())
}

/// The opacity of the sticky bar's title on a phone, where x-web's app hides
/// the account name while the profile's avatar is still below the bar and
/// fades it in as the avatar slides under it.
///
/// Zero until the avatar's top reaches the bar, one once its bottom has
/// passed; the desktop bar keeps its title opaque at every scroll position,
/// which is what x-web's served profile DOM and captures show.
fn compact_bar_title_opacity(scroll: Pixels, banner_height: Pixels) -> f32 {
    let bar = tokens::size::HEADER();
    let avatar = tokens::avatar::PROFILE_COMPACT();
    let (scroll, bar, avatar) = (f32::from(scroll), f32::from(bar), f32::from(avatar));
    let banner = f32::from(banner_height);
    let start = banner - avatar * 0.5 - bar;
    let end = banner + avatar * 0.5 - bar;
    let span = (end - start).max(1.0);
    ((scroll - start) / span).clamp(0.0, 1.0)
}
fn startup_filter() -> MediaFilter {
    match crate::dev_aid::value("XRS_MEDIA_FILTER")
        .unwrap_or_default()
        .as_str()
    {
        "photos" => MediaFilter::Photos,
        _ => MediaFilter::Videos,
    }
}

fn startup_tab(tabs: &[Tab]) -> usize {
    let wanted = match crate::dev_aid::value("XRS_PROFILE_TAB")
        .unwrap_or_default()
        .as_str()
    {
        "replies" => Tab::Replies,
        "reposts" => Tab::Reposts,
        "highlights" => Tab::Highlights,
        "subs" => Tab::Subs,
        "media" => Tab::Media,
        _ => return 0,
    };
    tabs.iter()
        .position(|tab| *tab == wanted)
        .unwrap_or_default()
}

/// The screen name a route names, falling back to the signed-in account for
/// the empty name the rail's Profile entry uses.
fn resolve_screen_name(screen_name: &str, cx: &Context<'_, ProfilePage>) -> String {
    let trimmed = screen_name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    service::viewer(cx).map_or_else(String::new, |user| user.screen_name)
}

/// Whether the profile belongs to the signed-in account.
fn is_me(user: &User, cx: &Context<'_, ProfilePage>) -> bool {
    let signed_in = match service::auth_state(cx) {
        AuthState::LoggedIn(Some(me)) => me.screen_name,
        _ => crate::data::fixtures::me().screen_name,
    };
    user.screen_name.eq_ignore_ascii_case(&signed_in)
}

/// The header's trailing affordances: the Grok and search shortcuts x-web puts
/// on a profile.
fn header_trailing(pal: Pal) -> AnyElement {
    let grok: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Grok));
    let search: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Search(String::new())));
    div()
        .flex()
        .items_center()
        .gap(tokens::space::XS())
        .child(icon_button("profile-grok", Icon::Grok, pal, grok))
        .child(icon_button("profile-search", Icon::Search, pal, search))
        .into_any_element()
}

/// One circular icon affordance of the page header.
fn icon_button(id: &'static str, icon: Icon, pal: Pal, on_click: ClickHandler) -> AnyElement {
    div()
        .id(id)
        .size(tokens::size::ACTION_TARGET())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(icon_el(icon, pal.fg, tokens::icon::SM()))
        .into_any_element()
}

/// A handler that opens the Edit profile modal.
fn edit_handler() -> ClickHandler {
    Rc::new(|_, cx| crate::shell::edit_profile::open(cx))
}

/// The header card: banner, avatar with actions, identity, counts, then tabs.
fn card(
    spec: &CardSpec,
    select: SelectHandler,
    open_posts_menu: Option<MenuHandler>,
    open_media_menu: Option<MenuHandler>,
    edit: ClickHandler,
    window: &Window,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        // No bottom padding: x-web's tab bar hairline meets the first row
        // directly (elon-profile.html), so the rows start under the underline.
        .child(banner(spec, window))
        .child(avatar_row(spec, edit, window))
        .child(identity(spec, window))
        // x-web's protected page has no tab strip at all (its live DOM has no
        // tablist there): the notice stands where the strip and timeline go.
        .when(
            !(spec.user.protected && !spec.me && !spec.user.following),
            |el| el.child(tab_bar(spec, select, open_posts_menu, open_media_menu, window)),
        )
        .into_any_element()
}

/// The 200px banner, or a plain tertiary band when the account has none.
///
/// x-web opens the banner at full size in the media viewer when it is clicked,
/// so the band is a viewer target whenever the account has an image.
fn banner(spec: &CardSpec, window: &Window) -> AnyElement {
    // x-web serves the banner 600x200 and scales it with the column, so the
    // band keeps the image's 3:1 ratio at every width (profile-narrow.png).
    let mut base = div()
        .id("profile-banner")
        .w_full()
        // A banner image keeps its own 3:1 ratio, which on the compact header
        // is taller than the fixed 140px band (a 480px column wants 160), and
        // the image painted 20px of itself below the band. The box clips it.
        .overflow_hidden()
        .when(spec.compact, |el| {
            el.h(tokens::size::BANNER_COMPACT())
        })
        .when(!spec.compact, |el| {
            el.aspect_ratio(tokens::ratio::BANNER)
        })
        // The band x-web draws for an account without a banner (and behind a
        // banner while it loads): the palette's gray200, not bg_tertiary.
        .bg(spec.pal.default_banner);
    if let Some(url) = spec
        .user
        .banner_url
        .as_deref()
        .and_then(crate::data::models::image_url_allowed)
    {
        let full = String::from(url);
        let key_full = full.clone();
        let focus = spec.banner_photo_focus.clone();
        base = base
            .cursor_pointer()
            .on_click({
                let focus = focus.clone();
                move |_, _, cx| {
                    // The avatar sits over the banner; its own click must win.
                    cx.stop_propagation();
                    open_photo(
                        &full,
                        crate::shell::media_viewer::PhotoFrame::Banner,
                        focus.as_ref(),
                        cx,
                    );
                }
            })
            .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    open_photo(
                        &key_full,
                        crate::shell::media_viewer::PhotoFrame::Banner,
                        focus.as_ref(),
                        cx,
                    );
                }
            })
            .child(
                img(String::from(url))
                    .w_full()
                    // The compact band is a fixed height the image's 3:1 ratio
                    // would overshoot, so it is given that height outright
                    // rather than a percentage of a box it overpaints.
                    .when(spec.compact, |el| el.h(tokens::size::BANNER_COMPACT()))
                    .when(!spec.compact, Styled::h_full)
                    .object_fit(ObjectFit::Cover),
            );
    }
    // The picture is the stop its viewer hands focus back to.
    crate::ui::components::track_focus_ring(
        base,
        spec.banner_photo_focus.as_ref(),
        window,
        spec.pal,
    )
    .into_any_element()
}

/// Opens one profile image in the shared media viewer at its full size:
/// x.com frames the avatar as a circle and the banner across the window.
fn open_photo(
    url: &str,
    frame: crate::shell::media_viewer::PhotoFrame,
    return_focus: Option<&FocusHandle>,
    cx: &mut App,
) {
    crate::shell::media_viewer::open_profile_photo(cx, url, frame, return_focus.cloned());
}

/// Takes the pending profile-photo request when it names this account (or no
/// account), answering whether the banner was asked for.
fn take_profile_photo(cx: &mut App, screen_name: &str) -> Option<bool> {
    let pending = cx.try_global::<crate::shell::media_viewer::PendingProfilePhoto>()?;
    let matches = pending
        .handle
        .as_deref()
        .is_none_or(|handle| handle.eq_ignore_ascii_case(screen_name));
    if !matches {
        return None;
    }
    let banner = pending.banner;
    cx.remove_global::<crate::shell::media_viewer::PendingProfilePhoto>();
    Some(banner)
}

/// The original-resolution URL behind an avatar.
///
/// The profile query asks X for the 400x400 crop (`_400x400`), and older
/// payloads carry the `_normal` avatar; the photo itself lives at the URL with
/// that suffix removed.
fn original_avatar(url: &str) -> String {
    url.replace("_400x400", "").replace("_normal", "")
}

/// The profile avatar overlapping the banner, with the primary actions.
///
/// x-web draws a 133px avatar whose ring starts 69px above the banner's foot,
/// so the visible half and the identity block below it keep that geometry.
fn avatar_row(spec: &CardSpec, edit: ClickHandler, window: &Window) -> AnyElement {
    // The compact header scales the avatar with the column and keeps half of it
    // over the banner, like the full-size one. At 480 x-web centres the circle
    // exactly on the banner's edge (profile-narrow.png: the avatar runs
    // 145..241 under a banner that ends at 193), so the compact row adds no
    // extra overlap and the Edit pill lands on the same line as the circle.
    let (diameter, overlap) = if spec.compact {
        (tokens::avatar::PROFILE_COMPACT(), Pixels::ZERO)
    } else {
        (tokens::avatar::PROFILE(), tokens::space::SM())
    };
    div()
        .mt(diameter * -0.5 - overlap)
        .pl(tokens::space::LG())
        .flex()
        .flex_wrap()
        .items_end()
        .justify_between()
        .child(crate::ui::components::track_focus_ring(
            div()
                .id("profile-avatar")
                .p(tokens::space::XS())
                .rounded_full()
                .bg(spec.pal.bg)
                // x-web opens the avatar's photo in the media viewer.
                .when(!spec.user.avatar_url.is_empty(), |element| {
                    let full = original_avatar(&spec.user.avatar_url);
                    let key_full = full.clone();
                    let focus = spec.avatar_photo_focus.clone();
                    element
                        .cursor_pointer()
                        .on_click({
                            let focus = focus.clone();
                            move |_, _, cx| {
                                cx.stop_propagation();
                                open_photo(
                                    &full,
                                    crate::shell::media_viewer::PhotoFrame::Avatar,
                                    focus.as_ref(),
                                    cx,
                                );
                            }
                        })
                        .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                open_photo(
                                    &key_full,
                                    crate::shell::media_viewer::PhotoFrame::Avatar,
                                    focus.as_ref(),
                                    cx,
                                );
                            }
                        })
                })
                .child(avatar(&spec.user, diameter, spec.pal)),
            spec.avatar_photo_focus.as_ref(),
            window,
            spec.pal,
        ))
        .child(
            // The avatar's cell keeps 4px of ring room under the circle; the
            // compact row lifts the Edit pill by that much so its bottom sits
            // on the circle's bottom, like x-web's narrow page.
            div()
                // At a large text scale the avatar and the action row cannot
                // share the column; the actions wrap under it, flush right,
                // instead of pushing the pill past the column edge. The right
                // inset rides the cell, so a wrapped line keeps it too.
                .ml_auto()
                // x-web's narrow action row keeps a tighter right edge (the
                // Edit pill ends 6px from the window in profile-narrow.png).
                .pr(if spec.compact {
                    tokens::space::SM() - tokens::space::XXS()
                } else {
                    tokens::space::LG()
                })
                .when(spec.compact, |element| element.pb(tokens::space::XS()))
                .child(actions(spec, edit, window)),
        )
        .into_any_element()
}

/// Another account's action row: ⋯ (its own menu), a message bubble that
/// becomes a notification bell once you follow, the Subscribe pill on accounts
/// that sell subscriptions, then Follow/Following.
fn other_actions(mut row: gpui::Div, spec: &CardSpec, window: &Window) -> AnyElement {
    row = row
        .child(more_button(
            &spec.user,
            spec.pal,
            spec.more_focus.as_ref(),
            window,
        ))
        .child(if spec.user.following {
            notify_button(&spec.user.screen_name, spec.pal)
        } else {
            let message: ClickHandler = Rc::new(|_, cx| {
                crate::shell::webview::open(crate::shell::webview::CHAT_URL, "Chat", cx);
            });
            icon_button("profile-message", Icon::Messages, spec.pal, message)
        })
        .when(spec.user.subscriptions_enabled, |element| {
            // x-web puts the Subscribe pill before Follow on accounts that sell
            // subscriptions; buying one is not wired yet. It is not a keyboard
            // stop of its own (the action stop belongs to Follow).
            let subscribe = subscribe_handler(&spec.user.screen_name);
            element.child(action_ring(
                button(
                    "profile-subscribe",
                    "Subscribe",
                    ButtonVariant::Outline,
                    ButtonSize::Md,
                    spec.pal,
                    Some(Rc::clone(&subscribe)),
                ),
                spec,
                window,
                subscribe,
                None,
            ))
        })
        .child({
            let follow = follow_handler(&spec.user);
            let activate = Rc::clone(&follow);
            action_ring(
                follow_button(
                    "profile-follow",
                    &spec.user,
                    ButtonSize::Md,
                    follow,
                    spec.pal,
                    Claim::new(),
                ),
                spec,
                window,
                activate,
                spec.action_focus.as_ref(),
            )
        });
    row.into_any_element()
}
/// Wraps a pill as the header's primary action stop, with chrome's outside
/// focus ring. The wrapper adds no layout: it shrink-wraps the pill.
fn action_ring(
    el: AnyElement,
    spec: &CardSpec,
    window: &Window,
    activate: ClickHandler,
    focus: Option<&FocusHandle>,
) -> AnyElement {
    let wrapper = div().flex().flex_shrink_0().child(el).on_key_down(
        move |event: &gpui::KeyDownEvent, window, cx| {
            if stop_leave(&event.keystroke.key, window, cx) {
                return;
            }
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                activate(window, cx);
            }
        },
    );
    crate::ui::components::track_focus_ring(wrapper, focus, window, spec.pal).into_any_element()
}

/// Edit profile for the signed-in account; overflow, message and Follow for
/// another account, the way x-web orders them.
fn actions(spec: &CardSpec, edit: ClickHandler, window: &Window) -> AnyElement {
    let row = div()
        .flex()
        .items_center()
        .gap(tokens::space::SM())
        // The compact row already carries the avatar's 4px ring room as its
        // bottom padding, which is what puts the pill's foot on the circle's
        // foot (profile-narrow.png: both end on 241); adding more would lift
        // it above the circle.
        .pb(if spec.compact {
            Pixels::ZERO
        } else {
            tokens::space::SM()
        });
    if spec.me {
        // x-web's Edit profile pill is 36px tall (measured from profile.png:
        // border rows 264 and 299 at 1280, 206 and 241 at 480) and stops just
        // above the avatar's foot; the compact header tucks it in closer
        // (profile-narrow.png) than the full one does (profile.png).
        let gap = if spec.compact {
            Pixels::ZERO
        } else {
            tokens::space::XL()
        };
        let activate = Rc::clone(&edit);
        return row
            .pb(gap)
            .child(action_ring(
                button(
                    "profile-edit",
                    "Edit profile",
                    ButtonVariant::Outline,
                    ButtonSize::Md,
                    spec.pal,
                    Some(edit),
                ),
                spec,
                window,
                activate,
                spec.action_focus.as_ref(),
            ))
            .into_any_element();
    }
    // A blocked account offers no follow or message: the header's row keeps the
    // ⋯ menu and an Unblock pill, and the body explains the state.
    if spec.user.blocking {
        let unblock = unblock_handler(&spec.user);
        let activate = Rc::clone(&unblock);
        return row
            .child(more_button(
                &spec.user,
                spec.pal,
                spec.more_focus.as_ref(),
                window,
            ))
            .child(action_ring(
                button(
                    "profile-unblock",
                    "Unblock",
                    ButtonVariant::Outline,
                    ButtonSize::Md,
                    spec.pal,
                    Some(unblock),
                ),
                spec,
                window,
                activate,
                spec.action_focus.as_ref(),
            ))
            .into_any_element();
    }
    other_actions(row, spec, window)
}

/// The page the protected notice's "Learn more" opens.
///
/// Read from the live notice itself: x-web wraps the trailing "Learn more" in
/// an anchor to `support.x.com/articles/14016`.
const PROTECTED_HELP_URL: &str = "https://support.x.com/articles/14016";

/// Whether the timeline is x-web's protected-account notice: the account is
/// protected and the viewer neither owns nor follows it.
fn shows_protected(user: &User, cx: &Context<'_, ProfilePage>) -> bool {
    user.protected && !is_me(user, cx) && !user.following
}

/// x-web's sentence for a protected account the viewer does not follow: its
/// live notice reads "Only approved followers can see @handle's posts. To
/// request access, click Follow. Learn more" (a straight apostrophe, unlike
/// the message table's curly one).
fn protected_copy(handle: &str) -> String {
    format!("Only approved followers can see @{handle}'s posts. To request access, click Follow.")
}

/// The notice's sentence with its "Learn more" as a link at the end of the
/// same run, so the two wrap together.
fn protected_body(user: &User, pal: Pal) -> AnyElement {
    let mut body = protected_copy(&user.screen_name);
    body.push(' ');
    let start = body.len();
    body.push_str("Learn more");
    let links = vec![crate::ui::components::rich_text::RichLink {
        range: start..body.len(),
        action: crate::ui::components::post::PostAction::OpenUrl(String::from(PROTECTED_HELP_URL)),
    }];
    crate::ui::components::rich_text::rich_text_prepared(
        ElementId::Name("protected-notice-body".into()),
        body.into(),
        Rc::from(links),
        pal,
        crate::ui::components::rich_text::nav_handler(),
        Claim::new(),
    )
    .into_any_element()
}

/// x-web's protected-profile body: a 400px card centred in the column with
/// 40px of vertical and 20px of horizontal padding, holding the heavy title
/// and the sentence with its inline "Learn more".
///
/// Measured on the live page (a protected account, dark, 1280): the card spans
/// x 375..775 (400 wide, 99px margins), its title is 31/36 at weight 800, and
/// the 15/20 sentence wraps inside 360px with the link at its end.
fn protected_state(user: &User, pal: Pal) -> AnyElement {
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .id("protected-notice")
                .w(tokens::size::PROTECTED_NOTICE())
                .my(tokens::space::XXXL())
                .px(tokens::space::XL())
                .py(tokens::space::XL() * 2.0)
                .flex()
                .flex_col()
                .items_start()
                .gap(tokens::space::SM())
                .child(
                    div()
                        .with_text(tokens::type_scale::EMPTY_TITLE())
                        .font_weight(tokens::weight::HEAVY)
                        .child("These posts are protected"),
                )
                // The sentence and "Learn more" are one text run, so the link
                // trails the last word on the same line, as x-web's does.
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .text_color(pal.fg_secondary)
                        .child(protected_body(user, pal)),
                ),
        )
        .into_any_element()
}

/// Whether the header's block still stands: x-web's "@handle is blocked" shows
/// until the viewer lifts it with "View posts", which holds for this visit
/// only (a refetch asks again).
fn blocked_for(user: &User, show_blocked: bool) -> bool {
    user.blocking && !show_blocked
}

/// x-web's copy for the account that blocked the viewer: the message table's
/// "You cannot view this because @handle blocked you."
fn blocked_by_copy(handle: &str) -> String {
    format!("You cannot view this because @{handle} blocked you.")
}

/// The state an account that blocked the viewer leaves in place of its
/// timeline: the header and tab strip stand, and the block's sentence takes
/// the rows. x-web's own profile copy is not in the captured bundle, so the
/// title names the state and the sentence is X's blocker message.
fn blocked_by_state(user: &User, pal: Pal) -> AnyElement {
    common::empty_state_inset(
        pal,
        "You’re blocked",
        &blocked_by_copy(&user.screen_name),
        tokens::space::XL(),
    )
}

/// x-web's blocked-profile body: the account's state and the pill that lifts
/// it for this visit.
fn blocked_state(user: &User, pal: Pal, reveal: ClickHandler) -> AnyElement {
    div()
        .w_full()
        .px(tokens::space::XXXL())
        .py(tokens::space::XXXL())
        .flex()
        .flex_col()
        .items_center()
        .gap(tokens::space::MD())
        .child(
            div()
                .with_text(tokens::type_scale::TITLE())
                .font_weight(tokens::weight::BOLD)
                .text_center()
                .child(format!("@{} is blocked", user.screen_name)),
        )
        .child(button(
            "profile-view-posts",
            "View posts",
            ButtonVariant::Outline,
            ButtonSize::Md,
            pal,
            Some(reveal),
        ))
        .into_any_element()
}

/// The ⋯ button: opens the profile menu under the click.
fn more_button(user: &User, pal: Pal, focus: Option<&FocusHandle>, window: &Window) -> AnyElement {
    let target = user.clone();
    let key_target = user.clone();
    // Escape from the menu returns the keyboard to this button.
    let return_focus = focus.cloned();
    let click_focus = return_focus.clone();
    // The button's laid-out box, so Enter opens the menu under the ⋯ rather
    // than at a pointer that rested somewhere else.
    let bounds: Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>> =
        Rc::new(std::cell::Cell::new(None));
    let recorder = Rc::clone(&bounds);
    let button = div()
        .id("profile-more")
        .size(tokens::size::ACTION_TARGET())
        .rounded_full()
        .cursor_pointer()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |event, _, cx| {
            crate::shell::profile_menu::open(&target, event.position(), click_focus.clone(), cx);
        })
        .child(icon_el(Icon::More, pal.fg_secondary, tokens::icon::SM()));
    let wrapper = div()
        .on_children_prepainted(move |children, _, _| {
            if let Some(bounds) = children.first() {
                recorder.set(Some(*bounds));
            }
        })
        .flex()
        .child(button)
        .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
            if stop_leave(&event.keystroke.key, window, cx) {
                return;
            }
            if matches!(event.keystroke.key.as_str(), "enter" | "space")
                && let Some(bounds) = bounds.get()
            {
                crate::shell::profile_menu::open(
                    &key_target,
                    point(
                        bounds.origin.x + bounds.size.width,
                        bounds.origin.y + bounds.size.height,
                    ),
                    return_focus.clone(),
                    cx,
                );
            }
        });
    crate::ui::components::track_focus_ring(wrapper, focus, window, pal).into_any_element()
}

/// The Subscribe pill's handler: x-web's creator-subscription page opens in
/// the signed-in webview, where the purchase can be completed.
fn subscribe_handler(handle: &str) -> ClickHandler {
    let handle = handle.to_owned();
    Rc::new(move |_, cx| {
        let url = format!("https://x.com/{handle}/creator-subscriptions/subscribe");
        crate::shell::webview::open(&url, "Subscribe page", cx);
    })
}

/// The Unblock pill's handler: x-web asks before unblocking.
fn unblock_handler(user: &User) -> ClickHandler {
    let subject = user.clone();
    let handle = user.screen_name.clone();
    Rc::new(move |_, cx| {
        crate::shell::confirm::ask(
            &format!("Unblock @{handle}?"),
            Some("They will be able to follow you and engage with your public posts."),
            "Unblock",
            false,
            {
                let subject = subject.clone();
                move |cx| service::toggle_block(&subject, false, cx)
            },
            cx,
        );
    })
}

/// The bell x-web shows in place of the message bubble on an account the
/// viewer follows; notification settings are not wired yet.
fn notify_button(handle: &str, pal: Pal) -> AnyElement {
    let handle = handle.to_owned();
    div()
        .id("profile-notify")
        .size(tokens::size::ACTION_TARGET())
        .rounded_full()
        .cursor_pointer()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click(move |_, _, cx| {
            log::debug!("notification settings for {handle} are not available yet");
            crate::shell::toast::show_message(cx, "Not available yet");
        })
        .child(icon_el(
            Icon::Notifications,
            pal.fg_secondary,
            tokens::icon::SM(),
        ))
        .into_any_element()
}

/// The identity block: name and badge, handle, bio, meta, counts and the
/// followed-by note another account may carry.
fn identity(spec: &CardSpec, window: &Window) -> AnyElement {
    let pal = spec.pal;
    div()
        .px(tokens::space::LG())
        // The compact header tucks the name closer under the avatar than the
        // 1280 page does (profile-narrow.png).
        .mt(if spec.compact {
            tokens::space::MD()
        } else {
            tokens::space::XL()
        })
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(tokens::space::XS())
                .min_w_0()
                .child(
                    // A name too long for the column ends in an ellipsis, the
                    // badge still beside it, as x-web's header does.
                    div()
                        .with_text(tokens::type_scale::TITLE())
                        .font_weight(tokens::weight::HEAVY)
                        .truncate()
                        .child(crate::ui::text::display(&spec.user.name)),
                )
                // The check plus the affiliate's badge image, like x-web.
                .child(name_badges(&spec.user, pal))
                // A protected account carries x-web's 20px padlock after its
                // name, in the name's own colour (its live header draws it
                // 20x20 in the primary text colour, 2px past the name).
                .when(spec.user.protected, |el| {
                    el.child(icon_el(Icon::Lock, pal.fg, tokens::icon::SM()))
                }),
        )
        .child(handle_row(spec))
        .when_some(spec.bio.as_deref(), |element, bio| {
            element.child(
                div()
                    .mt(tokens::space::MD())
                    .with_text(tokens::type_scale::BODY())
                    .child(bio_element(spec, bio)),
            )
        })
        .when(spec.user.translatable_bio, |element| {
            element.child(translate_bio(spec))
        })
        .child(meta_row(spec, window))
        .child(counts_row(spec, window))
        .when_some(followed_by_row(spec), ParentElement::child)
        .into_any_element()
}

/// The bio, with @mentions, #hashtags and URLs linkified in accent blue the
/// way x-web draws it.
fn bio_element(spec: &CardSpec, bio: &str) -> AnyElement {
    let id = ElementId::Name(format!("profile-bio-{}", spec.user.id).into());
    rich_text(
        id,
        bio,
        spec.pal,
        crate::ui::components::rich_text::nav_handler(),
        Claim::new(),
    )
    .into_any_element()
}

/// The handle, plus the "Follows you" chip x-web puts beside it when the
/// account follows the signed-in one.
fn handle_row(spec: &CardSpec) -> AnyElement {
    let pal = spec.pal;
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(tokens::space::XS())
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(pal.fg_secondary)
                .with_text(tokens::type_scale::BODY())
                .child(format!(
                    "@{}",
                    crate::ui::text::sanitize(&spec.user.screen_name)
                )),
        )
        .when(!spec.me && spec.user.followed_by, |element| {
            element.child(
                div()
                    .px(tokens::space::XS())
                    .rounded(tokens::radius::SM())
                    .bg(pal.bg_tertiary)
                    .text_color(pal.fg_secondary)
                    .with_text(tokens::type_scale::CAPTION())
                    .child("Follows you"),
            )
        })
        .into_any_element()
}

/// The Translate bio link x-web offers under a bio in another language: the
/// first press fetches x-web's translation, the next two hide and re-show it.
fn translate_bio(spec: &CardSpec) -> AnyElement {
    let pal = spec.pal;
    let translate = Rc::clone(&spec.translate);
    div()
        .id("profile-translate-bio")
        .mt(tokens::space::XS())
        .with_text(tokens::type_scale::CAPTION())
        .text_color(pal.accent)
        .cursor_pointer()
        .hover(move |style| style.text_color(pal.accent_hover))
        .on_click(move |_, window, cx| translate(window, cx))
        .child(spec.translation.label())
        .into_any_element()
}

/// A click handler that steps the page's bio translation.
fn translate_handler(cx: &Context<'_, ProfilePage>) -> ClickHandler {
    let weak = cx.weak_entity();
    Rc::new(move |_, cx| {
        if let Some(page) = weak.upgrade() {
            page.update(cx, ProfilePage::step_translation);
        }
    })
}
/// The location, link and join-date line, shown only for filled-in fields.
fn meta_row(spec: &CardSpec, window: &Window) -> AnyElement {
    let user = &spec.user;
    let pal = spec.pal;
    div()
        // x-web puts 12px between the bio and the meta line (live 1280: on the
        // captured profile the bio's last line ink ends 452 and the meta row's
        // first ink begins 470 for a 20px line box, so the margin is 12 and
        // not the 8 this row used to take).
        .mt(tokens::space::MD())
        // The row takes the column's width, so its entries pack line by line
        // the way x-web's do (a content-sized row broke after the first one).
        .w_full()
        .flex()
        .flex_wrap()
        .gap_x(tokens::space::MD())
        // x-web lists the professional category first, then location, the
        // website, the birth date and the join date (nasa-profile.html).
        .when_some(user.professional_category.as_deref(), |element, category| {
            element.child(category_line(
                category,
                pal,
                spec.category_focus.as_ref(),
                window,
            ))
        })
        .when_some(user.location.as_deref(), |element, location| {
            element.child(meta_line(Icon::LocationPin, location, pal))
        })
        .when_some(website(user), |element, (label, url)| {
            element.child(website_line(&label, &url, pal))
        })
        .when_some(birthday_label(user), |element, born| {
            element.child(birthday_line(&born, pal))
        })
        .when_some(joined_label(user), |element, joined| {
            element.child(joined_line(&joined, pal))
        })
        .into_any_element()
}

/// The website entry as x-web prints it: the shortened label and the target
/// the click opens, when the account has one.
///
/// The line must read like the place the click goes, so the label is only
/// taken from the payload while it names the target's host; one that names
/// another site is replaced with the host itself. A URL that names no plain
/// web host (another scheme, hidden user info) draws no line at all.
fn website(user: &User) -> Option<(String, String)> {
    let url = user.url.as_deref().filter(|url| !url.is_empty())?;
    let host = crate::ui::text::url_host(url)?;
    // x-web prints the payload's display_url, which its own formatter clips at
    // 25 characters; older payloads carry no display form, so derive the same
    // string from the target.
    let label = match user
        .url_display
        .as_deref()
        .filter(|label| !label.is_empty())
    {
        Some(display) if display_names_host(display, &host) => display.to_owned(),
        Some(_) => host.clone(),
        None => crate::ui::components::rich_text::display_url(url),
    };
    Some((label, url.to_owned()))
}

/// Whether a printed label ("example.com/path…") names `host`.
///
/// X's display form drops a leading "www.", so the comparison does too; a
/// label that carries no host at all never matches.
fn display_names_host(label: &str, host: &str) -> bool {
    let end = label.find(['/', '?', '#']).unwrap_or(label.len());
    let Some(shown) = label.get(..end) else {
        return false;
    };
    let shown = shown.trim_end_matches('.').to_ascii_lowercase();
    let bare = |name: &str| name.strip_prefix("www.").unwrap_or(name).to_owned();
    !shown.is_empty() && bare(&shown) == bare(host)
}

/// The website line: accent blue with the chain glyph, opening in the browser.
fn website_line(label: &str, url: &str, pal: Pal) -> AnyElement {
    let target = url.to_owned();
    let entry = meta_entry(
        Icon::Link,
        pal.accent,
        div()
            .text_color(pal.accent)
            .child(crate::ui::text::display(label)),
    );
    div()
        .id("profile-website")
        .min_w_0()
        .cursor_pointer()
        .hover(move |style| style.text_color(pal.accent_hover))
        .on_click(move |_, _, cx| crate::shell::open_external_url(cx, &target))
        .child(entry)
        .into_any_element()
}

/// The join date, which x-web ends with a chevron into the joined-date view.
fn joined_line(joined: &str, pal: Pal) -> AnyElement {
    let entry = meta_entry(
        Icon::Calendar,
        pal.fg_secondary,
        div().child(joined.to_owned()),
    );
    div()
        .flex()
        .items_start()
        .gap(tokens::space::XS())
        .min_w_0()
        .child(entry)
        .child(
            div()
                .h(tokens::type_scale::BODY().line_height)
                .flex()
                .flex_shrink_0()
                .items_center()
                .child(icon_el(
                    Icon::ChevronRight,
                    pal.fg_secondary,
                    tokens::icon::CONTEXT(),
                )),
        )
        .into_any_element()
}

/// The professional category: x-web draws it as a button, so a click opens its
/// "Professional Categories" sheet instead of a page.
fn category_line(
    category: &str,
    pal: Pal,
    focus: Option<&FocusHandle>,
    window: &Window,
) -> AnyElement {
    let entry = meta_entry(
        Icon::Briefcase,
        pal.fg_secondary,
        div().child(crate::ui::text::display(category)),
    );
    let row = div()
        .id("profile-category")
        .min_w_0()
        // The row is x-web's category button: a keyboard stop like the rest of
        // the header, so the sheet it opens can hand the keyboard back.
        .cursor_pointer()
        .rounded(tokens::radius::SM())
        .hover(move |style| style.text_color(pal.fg))
        .on_click(|_, _, cx| crate::shell::category_sheet::open(cx))
        .on_key_down(|event: &gpui::KeyDownEvent, window, cx| {
            match stop_key(event.keystroke.key.as_str()) {
                Some(StopKey::Activate) => crate::shell::category_sheet::open(cx),
                Some(StopKey::Leave) => {
                    stop_leave(event.keystroke.key.as_str(), window, cx);
                }
                None => {}
            }
        })
        .child(entry);
    crate::ui::components::track_focus_ring(row, focus, window, pal).into_any_element()
}

/// One icon-and-text meta entry.
fn meta_line(icon: Icon, text: &str, pal: Pal) -> AnyElement {
    meta_entry(
        icon,
        pal.fg_secondary,
        div().child(crate::ui::text::display(text)),
    )
}

/// An icon-led meta entry that keeps its glyph on the first line while the
/// text wraps.
///
/// x-web's meta row wraps between entries and inside a long one (a long
/// location or website wraps under the row instead of being clipped), so the
/// entry shrinks with its text and the glyph sits in a line-height box.
fn meta_entry(icon: Icon, glyph: Rgba, text: gpui::Div) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(tokens::space::XS())
        .min_w_0()
        .child(
            div()
                .h(tokens::type_scale::BODY().line_height)
                .flex()
                .flex_shrink_0()
                .items_center()
                .child(icon_el(icon, glyph, tokens::icon::META())),
        )
        .child(text.with_text(tokens::type_scale::BODY()).min_w_0())
        .into_any_element()
}
/// The "1,234 Following, 5,678 Followers" line; both counts open their list.
fn counts_row(spec: &CardSpec, window: &Window) -> AnyElement {
    let user = &spec.user;
    let pal = spec.pal;
    div()
        .mt(tokens::space::MD())
        .flex()
        // A 150% text scale on a phone cannot fit three counts on one line;
        // x-web's counts are inline links and wrap, so this row does too
        // instead of clipping the last tally.
        .flex_wrap()
        // x-web puts 20px between the two counts (measured on elon-1280: the
        // grey label ends 307, the next number starts 328) and 4px between a
        // number and its own label.
        .gap(tokens::space::XL())
        .child(count(
            user.following_count,
            "Following",
            Some(connections_click(
                &user.screen_name,
                ConnectionsTab::Following,
            )),
            spec.following_focus.as_ref(),
            window,
            pal,
        ))
        .child(count(
            user.followers_count,
            "Followers",
            Some(connections_click(
                &user.screen_name,
                ConnectionsTab::Followers,
            )),
            spec.followers_focus.as_ref(),
            window,
            pal,
        ))
        // Business accounts list their affiliates after the follower count,
        // and x-web links the tally to /<handle>/affiliates. X's served query
        // table carries no read-only list operation for that page (its only
        // affiliate entry, affiliatesQuery, answers the viewer's own
        // affiliations for every variable shape), so the row keeps its toast.
        .when(user.affiliates_count > 0, |element| {
            element.child(count(
                user.affiliates_count,
                "Affiliates",
                Some(Rc::new(|_, cx| {
                    crate::shell::toast::show_message(cx, "Not available yet");
                })),
                None,
                window,
                pal,
            ))
        })
        .into_any_element()
}

/// A handler that opens one of the profile's connection lists.
fn connections_click(screen_name: &str, tab: ConnectionsTab) -> ClickHandler {
    let screen_name = screen_name.to_owned();
    Rc::new(move |_, cx| {
        nav::navigate(
            cx,
            Route::Connections {
                screen_name: screen_name.clone(),
                tab,
            },
        );
    })
}

/// One bold count with its secondary label; a clickable count opens `route`.
///
/// A clickable count is a keyboard stop too: chrome's outside ring, Enter or
/// Space opening the same list the click does.
fn count(
    value: i64,
    label: &'static str,
    open: Option<ClickHandler>,
    focus: Option<&FocusHandle>,
    window: &Window,
    pal: Pal,
) -> AnyElement {
    let mut row = div()
        .id(label)
        .flex()
        .items_baseline()
        .gap(tokens::space::XS())
        .cursor_pointer()
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .child(abbreviated_count(value)),
        )
        .child(
            div()
                .text_color(pal.fg_secondary)
                .with_text(tokens::type_scale::BODY())
                .child(label.to_owned()),
        );
    if let Some(open) = open {
        let key = Rc::clone(&open);
        row = row.on_click(move |_, window, app| open(window, app));
        row = crate::ui::components::track_focus_ring(
            row.on_key_down(move |event: &gpui::KeyDownEvent, window, app| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    key(window, app);
                }
            }),
            focus,
            window,
            pal,
        );
    }
    row.into_any_element()
}

/// Display label for the join date: fixture users carry a ready
/// "Joined March 2011" string, the API returns the raw `created_at` format.
fn joined_label(user: &User) -> Option<String> {
    let raw = user.joined.as_deref()?;
    if raw.starts_with("Joined") {
        return Some(raw.to_owned());
    }
    DateTime::parse_from_str(raw, "%a %b %d %H:%M:%S %z %Y")
        .ok()
        .map(|date| format!("Joined {}", date.format("%B %Y")))
}

/// Display label for the account's public birthday: x-web prints the month and
/// day, with the year when it is shared too ("Born October 1, 1958"), or just
/// the year when only that is public ("Born in 1958").
fn birthday_label(user: &User) -> Option<String> {
    // The header only prints a birthday the account shares publicly; the edit
    // sheet shows the account its own date whatever its visibility.
    if !user.birthday_public {
        return None;
    }
    let birthday = user.birthday?;
    let month_day = birthday.month_day.and_then(|(month, day)| {
        let name = MONTH_NAMES.get(usize::from(month).checked_sub(1)?)?;
        Some((name, day))
    });
    match (month_day, birthday.year) {
        (Some((name, day)), Some(year)) => Some(format!("Born {name} {day}, {year}")),
        (Some((name, day)), None) => Some(format!("Born {name} {day}")),
        (None, Some(year)) => Some(format!("Born in {year}")),
        (None, None) => None,
    }
}

/// The birthday entry: x-web leads "Born April 2" with the balloon glyph
/// authored from its own profile DOM (`data-testid="UserBirthdate"`).
fn birthday_line(born: &str, pal: Pal) -> AnyElement {
    meta_line(Icon::Balloon, born, pal)
}

/// Month names for the birthday label, matching the join date's spelling.
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// The empty state of a profile tab, in x-web's words: the handle in a heavy
/// 31px line over a secondary sentence, centred in the column.
fn tab_empty(tab: Tab, handle: &str, filter: MediaFilter, pal: Pal) -> EmptyFn {
    let (title, body) = empty_copy(tab, handle, filter);
    Rc::new(move || status::empty_state(pal, &title, &body))
}

/// What x-web writes in an empty profile tab. The media tab names the filter
/// it found nothing for, so the videos and photos views read differently.
fn empty_copy(tab: Tab, handle: &str, filter: MediaFilter) -> (String, String) {
    match tab {
        Tab::Posts => (
            format!("@{handle} hasn’t posted"),
            String::from("When they do, their posts will show up here."),
        ),
        Tab::Replies => (
            format!("@{handle} hasn’t replied"),
            // x-web words each tab a little differently; this one is verbatim
            // from a live replies tab.
            String::from("When they reply, their replies will show up here."),
        ),
        Tab::Reposts => (
            format!("@{handle} hasn’t reposted"),
            String::from("When they repost, those posts will show up here."),
        ),
        // The Highlights timeline's empty sentence, verbatim from the bundle
        // ("There are no highlighted posts available."); the tab is not drawn
        // (see tabs_for), so this copy only shows through the tab's route.
        Tab::Highlights => (
            format!("@{handle} hasn’t highlighted any posts"),
            String::from("There are no highlighted posts available."),
        ),
        // The bundle's Subscription copy, verbatim (curly apostrophe and the
        // full stop the APK's string drops).
        Tab::Subs => (
            format!("@{handle} hasn’t posted any Subscription posts yet"),
            String::from("Subscription posts will appear here when posted."),
        ),
        Tab::Media => match filter {
            MediaFilter::Videos => (
                format!("@{handle} hasn’t posted media"),
                String::from("Once they do, those posts will show up here."),
            ),
            MediaFilter::Photos => (
                format!("@{handle} hasn’t posted photos"),
                String::from("Once they do, their photos will show up here."),
            ),
        },
    }
}

/// The centred block x-web draws inside an empty tab.
/// The line x-web prints instead of the facepile when none of the viewer's
/// follows follow the account.
fn not_followed_by_anyone(pal: Pal) -> AnyElement {
    div()
        // 12px under the counts row, like the meta line above it (live 1280:
        // counts ink ends 495, the note begins 512), and 4px of its own above
        // the tab strip (the note's line box ends 526 and the strip starts
        // 546 there, against 16 for an account with no followed-by row).
        .mt(tokens::space::MD())
        .pb(tokens::space::XS())
        .with_text(tokens::type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .child("Not followed by anyone you're following")
        .into_any_element()
}
/// The tab bar: four equal tabs, the selected one bold with an accent
/// underline sized to its label.
fn tab_bar(
    spec: &CardSpec,
    select: SelectHandler,
    open_posts_menu: Option<MenuHandler>,
    open_media_menu: Option<MenuHandler>,
    window: &Window,
) -> AnyElement {
    let mut bar = div()
        .id("profile-tabs")
        .h(crate::ui::components::header::header_row())
        .w_full()
        // x-web leaves 16px between the counts row and the strip (live 1280:
        // the counts' line box ends 517 and the strip starts 533; 480:
        // profile-narrow.png's counts end 480 and the strip starts 496).
        .mt(tokens::space::LG())
        .flex()
        // x-web's phone strip scrolls sideways when its tabs outgrow the
        // column (a 150% text scale leaves room for three labels), so the
        // last tab stays reachable instead of being clipped.
        .overflow_x_scroll()
        .track_scroll(&spec.strip_scroll)
        .border_b_1()
        // x-web paints the profile strip's hairline in the divider grey
        // (#EFF3F4 in light), like every other tab bar.
        .border_color(spec.pal.divider);
    for (ix, tab) in spec.tabs.iter().enumerate() {
        let selected = ix == spec.tab;
        // The media tab names its active filter once it is open, the way
        // x-web's media route reads "Videos".
        let label = if *tab == Tab::Media && selected {
            spec.filter.label()
        } else {
            tab.label()
        };
        let menu = match tab {
            Tab::Posts => open_posts_menu.clone(),
            Tab::Media => open_media_menu.clone(),
            _ => None,
        };
        let chevron = selected && tab.owns_menu();
        bar = bar.child(profile_tab(
            ix,
            label,
            chevron,
            selected,
            &select,
            menu,
            spec.pal,
            spec.tab_focus.get(ix),
            window,
        ));
    }
    bar.into_any_element()
}

/// The key rule for one tab: Enter or Space switches to it; on the active tab
/// whose click opens a filter menu, Enter opens that menu under the tab's
/// label (x-web's tab is a link with aria-haspopup, which Enter activates;
/// Space does nothing there). Escape lets go and leaves the page's keys alone.
fn tab_key_handler(
    ix: usize,
    selected: bool,
    handler: SelectHandler,
    open_menu: Option<MenuHandler>,
    bounds: Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>,
) -> impl Fn(&gpui::KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        if stop_leave(&event.keystroke.key, window, cx) {
            return;
        }
        if stop_key(&event.keystroke.key) != Some(StopKey::Activate) {
            return;
        }
        if selected
            && event.keystroke.key == "enter"
            && let Some(open) = open_menu.as_ref()
            && let Some(bounds) = bounds.get()
        {
            open(
                point(bounds.origin.x, bounds.origin.y + bounds.size.height),
                window,
                cx,
            );
            return;
        }
        handler(ix, window, cx);
    }
}

/// One tab: the label, the filter chevron on the active menu tab, and the
/// underline of the selected tab, flush with the bar's bottom edge.
///
/// Clicking the active menu tab opens its filter menu instead of selecting it
/// again, matching x-web's dropdown.
#[expect(
    clippy::too_many_arguments,
    reason = "a tab needs its label, chevron, selection, handlers and palette"
)]
fn profile_tab(
    ix: usize,
    label: &str,
    chevron: bool,
    selected: bool,
    on_select: &SelectHandler,
    open_menu: Option<MenuHandler>,
    pal: Pal,
    focus: Option<&FocusHandle>,
    window: &Window,
) -> AnyElement {
    let handler = Rc::clone(on_select);
    // The label block's laid-out box, so a keyboard open can anchor the menu
    // under the tab rather than at a pointer that rested somewhere else.
    let label_bounds: Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>> =
        Rc::new(std::cell::Cell::new(None));
    let recorder = Rc::clone(&label_bounds);
    let tab = div()
        .on_children_prepainted(move |children, _, _| {
            if let Some(bounds) = children.first() {
                recorder.set(Some(*bounds));
            }
        })
        .id(("profile-tab", ix))
        // x-web grows each tab from its own label plus 16px of padding, so the
        // strip's tabs are not equal: the four label centres fall at 69, 217,
        // 372 and 525 into the column (profile-replies.png). An equal split
        // put them at 75/225/375/525.
        .flex_grow(1.0)
        // The strip scrolls rather than squeezing a label when the tabs do
        // not fit (see the bar, above).
        .flex_shrink_0()
        .px(tokens::space::LG())
        .h_full()
        .flex()
        .justify_center()
        .hover(move |style| style.bg(pal.hover))
        .on_click({
            let open_menu = open_menu.clone();
            let handler = Rc::clone(&handler);
            move |event, window, cx| match &open_menu {
                Some(open) if selected => open(event.position(), window, cx),
                _ => handler(ix, window, cx),
            }
        })
        // Keyboard: see `tab_key_handler`.
        .on_key_down(tab_key_handler(
            ix,
            selected,
            Rc::clone(&handler),
            open_menu,
            Rc::clone(&label_bounds),
        ))
        .child(
            div()
                .relative()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                // The label centres in the whole strip; the underline is
                // absolute at the bottom so the cap top sits 21px below the
                // strip's top, like x-web's (profile-narrow.png), rather than
                // 19px when the label centres in the strip minus the underline.
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .px(crate::ui::components::tabs::underline_overhang())
                        .flex()
                        .items_center()
                        .child(tab_label(label, selected, chevron, pal)),
                )
                .when(selected, |element| {
                    element.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(tokens::size::TAB_UNDERLINE())
                            .rounded(tokens::radius::SM())
                            .bg(pal.accent),
                    )
                }),
        );
    // The strip's ring sits inside the tab so the label and underline keep
    // their place (components::track_focus_ring_inset).
    crate::ui::components::track_focus_ring_inset(tab, focus, window, pal).into_any_element()
}

/// The tab's label text plus the filter chevron of the active menu tab.
fn tab_label(label: &str, selected: bool, chevron: bool, pal: Pal) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(tokens::space::XS())
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .font_weight(if selected {
                    tokens::weight::BOLD
                } else {
                    tokens::weight::REGULAR
                })
                .text_color(if selected { pal.fg } else { pal.fg_secondary })
                .child(label.to_owned()),
        )
        .when(chevron, |element| {
            element.child(icon_el(Icon::ChevronDown, pal.fg, tokens::icon::CONTEXT()))
        })
        .into_any_element()
}

/// The posts tab's "Filter Posts" menu: x-web's dropdown on the selected Posts
/// tab, with its heading and the two orders, the active one bold.
#[expect(
    clippy::too_many_arguments,
    reason = "a menu needs its anchor, selection, highlight, focus, keys, palette and handlers"
)]
fn posts_menu(
    position: Point<Pixels>,
    active: PostOrder,
    highlight: Option<usize>,
    focus: &FocusHandle,
    key: MenuKeyHandler,
    pal: Pal,
    choose: OrderHandler,
    close: ClickHandler,
) -> AnyElement {
    let mut panel = menu_panel(pal, close, "profile-posts-menu", focus, key);
    panel = panel.child(
        div()
            .px(tokens::space::LG())
            .pt(tokens::space::MD())
            .pb(tokens::space::XS())
            .with_text(tokens::type_scale::BODY())
            .font_weight(tokens::weight::BOLD)
            .child("Filter Posts"),
    );
    for (ix, order) in order_choices().into_iter().enumerate() {
        let choose = Rc::clone(&choose);
        let id = match order {
            PostOrder::Recent => "profile-posts-recent",
            PostOrder::MostLiked => "profile-posts-most-liked",
        };
        let lit = highlight == Some(ix);
        panel = panel.child(
            div()
                .id(id)
                .h(tokens::size::MENU_ITEM())
                .w_full()
                .flex()
                .items_center()
                .px(tokens::space::LG())
                .cursor_pointer()
                .with_text(tokens::type_scale::BODY())
                .font_weight(if order == active {
                    tokens::weight::BOLD
                } else {
                    tokens::weight::REGULAR
                })
                .when(lit, |el| el.bg(pal.hover))
                .hover(move |style| style.bg(pal.hover))
                .on_click(move |_, window, cx| choose(order, window, cx))
                .child(order.label()),
        );
    }
    deferred(
        anchored()
            .anchor(Anchor::TopLeft)
            .position(position)
            .offset(point(tokens::space::XS(), tokens::space::XS()))
            .snap_to_window_with_margin(tokens::space::SM())
            .child(panel),
    )
    .priority(crate::shell::layer::Layer::Menu.priority())
    .into_any_element()
}

/// The shared dropdown chrome: a bordered, shadowed, rounded column that
/// claims the pointer and closes on a click outside it.
fn menu_panel(
    pal: Pal,
    close: ClickHandler,
    id: &'static str,
    focus: &FocusHandle,
    key: MenuKeyHandler,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .track_focus(focus)
        .on_key_down(move |event, window, cx| key(event, window, cx))
        .min_w(tokens::size::MENU_MIN())
        .flex()
        .flex_col()
        .rounded(tokens::radius::CARD())
        .bg(pal.bg)
        .border_1()
        .border_color(pal.border)
        .shadow(menu_shadow())
        .overflow_hidden()
        .text_color(pal.fg)
        .occlude()
        .on_mouse_down_out(move |_, window, cx| close(window, cx))
}

/// The media tab's filter menu: x-web's "Videos" dropdown with its two
/// choices, the active one bold.
#[expect(
    clippy::too_many_arguments,
    reason = "a menu needs its anchor, selection, highlight, focus, keys, palette and handlers"
)]
fn media_menu(
    position: Point<Pixels>,
    active: MediaFilter,
    highlight: Option<usize>,
    focus: &FocusHandle,
    key: MenuKeyHandler,
    pal: Pal,
    choose: FilterHandler,
    close: ClickHandler,
) -> AnyElement {
    let mut panel = menu_panel(pal, close, "profile-media-menu", focus, key);
    for (ix, filter) in filter_choices().into_iter().enumerate() {
        let choose = Rc::clone(&choose);
        let id = match filter {
            MediaFilter::Videos => "profile-media-videos",
            MediaFilter::Photos => "profile-media-photos",
        };
        let lit = highlight == Some(ix);
        panel = panel.child(
            div()
                .id(id)
                .h(tokens::size::MENU_ITEM())
                .w_full()
                .flex()
                .items_center()
                .px(tokens::space::LG())
                .cursor_pointer()
                .with_text(tokens::type_scale::BODY())
                .font_weight(if filter == active {
                    tokens::weight::BOLD
                } else {
                    tokens::weight::REGULAR
                })
                .when(lit, |el| el.bg(pal.hover))
                .hover(move |style| style.bg(pal.hover))
                .on_click(move |_, window, cx| choose(filter, window, cx))
                .child(filter.label()),
        );
    }
    deferred(
        anchored()
            .anchor(Anchor::TopLeft)
            .position(position)
            .offset(point(tokens::space::XS(), tokens::space::XS()))
            .snap_to_window_with_margin(tokens::space::SM())
            .child(panel),
    )
    .priority(crate::shell::layer::Layer::Menu.priority())
    .into_any_element()
}

/// x-web's two-layer dropdown shadow, shared with the post menu.
fn menu_shadow() -> Vec<gpui::BoxShadow> {
    let color = tokens::shadow::MENU_COLOR.into();
    vec![
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_BLUR()),
        gpui::BoxShadow::new(
            tokens::shadow::MENU_OFFSET(),
            tokens::shadow::MENU_OFFSET(),
            color,
        )
        .blur_radius(tokens::shadow::MENU_CONTACT_BLUR())
        .spread_radius(tokens::shadow::MENU_CONTACT_SPREAD()),
    ]
}

/// The "Followed by ..." row x-web prints under the counts of another account:
/// a small facepile of the viewer's mutual follows and their names.
fn followed_by_row(spec: &CardSpec) -> Option<AnyElement> {
    if spec.me {
        return None;
    }
    if spec.followed_by.is_empty() {
        // x-web still answers, with a line instead of the faces.
        return spec
            .followed_by_loaded
            .then(|| not_followed_by_anyone(spec.pal));
    }
    let pal = spec.pal;
    Some(
        div()
            .mt(tokens::space::SM())
            // x-web keeps the same 4px under the faces before the tab strip.
            .pb(tokens::space::XS())
            .flex()
            .items_center()
            .gap(tokens::space::SM())
            .child(facepile(&spec.followed_by, pal))
            .child(
                div()
                    // A long name list wraps under the faces on a phone at a
                    // large text scale instead of being cut at the column edge.
                    .flex_1()
                    .min_w_0()
                    .with_text(tokens::type_scale::CAPTION())
                    .text_color(pal.fg_secondary)
                    .child(followed_by_sentence(&spec.followed_by)),
            )
            .into_any_element(),
    )
}

/// The overlapping faces of the row: up to three 16px avatars, each with a
/// hairline of page colour so the circles stay distinct.
fn facepile(users: &[User], pal: Pal) -> AnyElement {
    let mut row = div().flex().items_center();
    for (ix, user) in users.iter().take(FACE_COUNT).enumerate() {
        row = row.child(
            div()
                .rounded_full()
                .border_1()
                .border_color(pal.bg)
                .when(ix > 0, |element| element.ml(tokens::space::SM() * -0.5))
                .child(avatar(user, tokens::avatar::XXS(), pal)),
        );
    }
    row.into_any_element()
}

/// How the row names its faces: x-web lists the first two and counts the rest,
/// so a longer list still reads "and 3 others".
fn followed_by_sentence(users: &[User]) -> String {
    let names: Vec<&str> = users
        .iter()
        .map(|user| user.name.as_str())
        .filter(|name| !name.is_empty())
        .collect();
    match names.as_slice() {
        [] => String::from("Followed by people you follow"),
        [one] => format!("Followed by {one}"),
        [first, second] => format!("Followed by {first} and {second}"),
        [first, second, rest @ ..] => {
            let others = rest.len();
            let noun = if others == 1 { "other" } else { "others" };
            format!("Followed by {first}, {second} and {others} {noun}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BioTranslation, CardSpec, MAX_TAB_STOPS, MediaFilter, PROTECTED_HELP_URL, PostOrder,
        STOP_ACTION, STOP_BACK, STOP_CATEGORY, STOP_FOLLOWERS, STOP_FOLLOWING, STOP_MORE,
        STOP_TAB_BASE, StopKey, Tab, birthday_label, cache_key_for, cached_bio_translation,
        clear_bio_translations, compact_bar_title_opacity, filter_choices, header_stops,
        order_choices, protected_copy, remember_bio_translation, shown_bio, stop_key, tabs_for,
        website,
    };
    use crate::data::{Post, User};
    use crate::service::FeedKind;
    use crate::ui::components::menu_step;
    use crate::ui::tokens;
    use gpui::px;

    #[test]
    fn a_website_label_always_names_the_host_the_click_opens() {
        let honest = User {
            url: Some(String::from("https://example.com/abcdefghijklmnop")),
            url_display: Some(String::from("example.com/abcdefghijklm…")),
            ..User::default()
        };
        assert_eq!(
            website(&honest),
            Some((
                String::from("example.com/abcdefghijklm…"),
                String::from("https://example.com/abcdefghijklmnop")
            ))
        );
        // The payload's caption names another site: the line prints the host
        // the click actually opens.
        let spoofed = User {
            url: Some(String::from("https://login.example.net/verify")),
            url_display: Some(String::from("example.com/verify")),
            ..User::default()
        };
        assert_eq!(
            website(&spoofed).map(|(label, _)| label),
            Some(String::from("login.example.net"))
        );
        // Without a payload label the derived one still starts with the host.
        let derived = User {
            url: Some(String::from("https://www.example.com/path/")),
            url_display: None,
            ..User::default()
        };
        assert_eq!(
            website(&derived).map(|(label, _)| label),
            Some(String::from("example.com/path"))
        );
        // "www." is the one spelling difference X itself prints past.
        let www = User {
            url: Some(String::from("https://example.com/x")),
            url_display: Some(String::from("www.example.com/x")),
            ..User::default()
        };
        assert_eq!(
            website(&www).map(|(label, _)| label),
            Some(String::from("www.example.com/x"))
        );
        // No plain web host, no line: a card URI or hidden user info cannot be
        // printed honestly.
        let opaque = User {
            url: Some(String::from("card://1234")),
            url_display: None,
            ..User::default()
        };
        assert_eq!(website(&opaque), None);
        let masked = User {
            url: Some(String::from("https://example.com@evil.example/x")),
            url_display: Some(String::from("example.com/x")),
            ..User::default()
        };
        assert_eq!(website(&masked), None);
    }

    #[test]
    fn translated_bios_are_cached_per_account_and_cleared_on_session_change() {
        clear_bio_translations();
        remember_bio_translation("user-1", "Bonjour".to_owned());
        assert_eq!(cached_bio_translation("user-1").as_deref(), Some("Bonjour"));
        assert_eq!(cached_bio_translation("user-2"), None);
        clear_bio_translations();
        assert_eq!(cached_bio_translation("user-1"), None);
    }

    #[test]
    fn the_header_tabs_in_x_webs_order_inside_its_own_band() {
        // Back, ⋯, the primary action, the category row, then one stop per tab.
        assert_eq!(
            header_stops(5),
            vec![
                STOP_BACK,
                STOP_MORE,
                STOP_ACTION,
                STOP_FOLLOWING,
                STOP_FOLLOWERS,
                STOP_CATEGORY,
                STOP_TAB_BASE,
                STOP_TAB_BASE + 1,
                STOP_TAB_BASE + 2,
                STOP_TAB_BASE + 3,
                STOP_TAB_BASE + 4
            ]
        );
        // The count links slot in after the action row and before the tabs.
        assert!(
            std::hint::black_box(STOP_ACTION) < std::hint::black_box(STOP_FOLLOWING)
                && std::hint::black_box(STOP_FOLLOWING) < std::hint::black_box(STOP_FOLLOWERS)
        );
        assert!(std::hint::black_box(STOP_FOLLOWERS) < std::hint::black_box(STOP_TAB_BASE));
        // Strictly increasing, so Tab walks it in that order.
        let stops = header_stops(5);
        assert!(stops.windows(2).all(|pair| pair[0] < pair[1]));
        // The category row's stop fits after the counts without moving a tab:
        // it is 508, and the tabs still start on 510.
        assert!(std::hint::black_box(STOP_FOLLOWERS) < std::hint::black_box(STOP_CATEGORY));
        assert!(std::hint::black_box(STOP_CATEGORY) < std::hint::black_box(STOP_TAB_BASE));
        // A page with no tabs (the blocked states) keeps the six chrome stops.
        assert_eq!(
            header_stops(0),
            vec![
                STOP_BACK,
                STOP_MORE,
                STOP_ACTION,
                STOP_FOLLOWING,
                STOP_FOLLOWERS,
                STOP_CATEGORY
            ]
        );
        // The band is above every shell chrome stop - the composer modal's run
        // ends at 300 + its tool count - and below the timeline rows.
        assert!(
            std::hint::black_box(STOP_BACK)
                > std::hint::black_box(crate::shell::compose_modal::LAST_STOP)
        );
        assert!(
            std::hint::black_box(STOP_BACK)
                > std::hint::black_box(crate::shell::sidebar::SEARCH_STOP)
        );
        // The post page's composer tools take 400..406, so this band starts
        // above them.
        assert!(std::hint::black_box(STOP_BACK) > std::hint::black_box(410));
        // Six is the strip's ceiling (x-web's widest profile shows five tabs).
        assert_eq!(header_stops(usize::MAX).len(), 6 + MAX_TAB_STOPS);
        // The stops never collide with the rows' band.
        assert!(
            header_stops(MAX_TAB_STOPS)
                .last()
                .is_some_and(|last| *last < crate::ui::focus::ROW_BASE)
        );
    }

    #[test]
    fn tab_and_shift_tab_walk_header_tabs_first_row_and_actions_both_ways() {
        // The whole page's first keyboard run: header controls, tab strip,
        // timeline row, then each action on that row.
        let mut stops = header_stops(MAX_TAB_STOPS);
        let row = (0..=crate::ui::components::ACTION_SLOTS.cast_signed())
            .map(|slot| crate::ui::focus::row_index(0, slot));
        stops.extend(row);

        assert_eq!(stops.first(), Some(&STOP_BACK));
        assert!(stops.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(stops.contains(&STOP_TAB_BASE));
        assert_eq!(stops[6 + MAX_TAB_STOPS], crate::ui::focus::ROW_BASE);

        // Tab visits every stop once; Shift+Tab retraces it in exact reverse,
        // from the last action through the first header stop.
        let mut forward = vec![stops[0]];
        while *forward.last().unwrap() != *stops.last().unwrap() {
            let next = tab_step(&stops, *forward.last().unwrap(), true);
            assert_ne!(next, forward[0], "the walk must not wrap at the end");
            forward.push(next);
        }
        assert_eq!(forward, stops);
        let mut backward = vec![*stops.last().unwrap()];
        while *backward.last().unwrap() != stops[0] {
            backward.push(tab_step(&stops, *backward.last().unwrap(), false));
        }
        assert_eq!(backward, stops.iter().rev().copied().collect::<Vec<_>>());
    }

    fn tab_step(stops: &[isize], current: isize, forward: bool) -> isize {
        let at = stops
            .iter()
            .position(|stop| *stop == current)
            .expect("focus stop");
        if forward {
            stops[at + 1]
        } else {
            stops[at - 1]
        }
    }

    #[test]
    fn the_translate_bio_link_walks_x_webs_states() {
        // x-web's own copy: Translate bio before a read, then the
        // translator's Show original and Show translated bio pair.
        assert_eq!(BioTranslation::None.label(), "Translate bio");
        assert_eq!(BioTranslation::Translating.label(), "Translating...");
        assert_eq!(BioTranslation::Showing.label(), "Show original");
        assert_eq!(BioTranslation::Hidden.label(), "Show translated bio");
        // The translation replaces the bio only while it shows.
        assert_eq!(
            shown_bio(Some("Hallo"), Some("Hello"), BioTranslation::Showing),
            Some(String::from("Hello"))
        );
        assert_eq!(
            shown_bio(Some("Hallo"), Some("Hello"), BioTranslation::Hidden),
            Some(String::from("Hallo"))
        );
        // A failed or absent read leaves the account's own bio.
        assert_eq!(
            shown_bio(Some("Hallo"), None, BioTranslation::Showing),
            Some(String::from("Hallo"))
        );
        assert_eq!(shown_bio(None, Some("Hello"), BioTranslation::None), None);
    }

    #[test]
    fn the_tab_menu_walks_its_rows_and_keeps_its_ends() {
        // The rows are the menus' two choices, in the order they draw.
        assert_eq!(order_choices(), [PostOrder::Recent, PostOrder::MostLiked]);
        assert_eq!(filter_choices(), [MediaFilter::Videos, MediaFilter::Photos]);
        // Down from a fresh open lands on the first row, and the ends hold.
        assert_eq!(menu_step(None, 2, "down"), Some(0));
        assert_eq!(menu_step(Some(0), 2, "down"), Some(1));
        assert_eq!(menu_step(Some(1), 2, "down"), Some(1));
        assert_eq!(menu_step(Some(1), 2, "up"), Some(0));
        assert_eq!(menu_step(Some(0), 2, "up"), Some(0));
        // Home and End jump; any other key leaves the highlight alone.
        assert_eq!(menu_step(Some(0), 2, "end"), Some(1));
        assert_eq!(menu_step(Some(1), 2, "home"), Some(0));
        assert_eq!(menu_step(Some(1), 2, "enter"), Some(1));
        assert_eq!(menu_step(Some(0), 2, "escape"), Some(0));
        // An empty menu has nothing to land on.
        assert_eq!(menu_step(None, 0, "down"), None);
    }

    #[test]
    fn the_header_stop_keys_activate_and_leave() {
        // Enter and Space act, Escape lets go, everything else is the shell's.
        assert_eq!(stop_key("enter"), Some(StopKey::Activate));
        assert_eq!(stop_key("space"), Some(StopKey::Activate));
        assert_eq!(stop_key("escape"), Some(StopKey::Leave));
        for other in ["tab", "a", "shift", "up", "backspace"] {
            assert_eq!(stop_key(other), None, "{other} must fall through");
        }
        // Activate is distinct from Leave, so the tab handler can switch on one
        // and blur on the other.
        assert_ne!(Some(StopKey::Activate), Some(StopKey::Leave));
    }

    #[test]
    fn the_bar_never_lists_highlights_or_articles() {
        let plain = User::default();
        assert_eq!(
            tabs_for(&plain),
            [Tab::Posts, Tab::Replies, Tab::Reposts, Tab::Media]
        );
        // x.com/elonmusk reports 1,132 highlights and still shows no tab.
        let highlighted = User {
            highlights_count: 1_132,
            ..User::default()
        };
        assert_eq!(
            tabs_for(&highlighted),
            [Tab::Posts, Tab::Replies, Tab::Reposts, Tab::Media]
        );
        // Subs follows the subscription count and sits before Media.
        let selling = User {
            has_subscriptions: true,
            ..User::default()
        };
        assert_eq!(
            tabs_for(&selling),
            [
                Tab::Posts,
                Tab::Replies,
                Tab::Reposts,
                Tab::Subs,
                Tab::Media
            ]
        );
    }

    #[test]
    fn a_public_birthday_reads_as_x_web_prints_it() {
        let with = |month_day, year| User {
            birthday: Some(crate::data::models::Birthday {
                month_day,
                year,
                ..crate::data::models::Birthday::default()
            }),
            birthday_public: true,
            ..User::default()
        };
        // A date shared only with followers is not printed on the profile.
        assert_eq!(
            birthday_label(&User {
                birthday: Some(crate::data::models::Birthday {
                    month_day: Some((4, 2)),
                    year: None,
                    ..crate::data::models::Birthday::default()
                }),
                ..User::default()
            }),
            None
        );
        // nasa-profile.html prints "Born October 1, 1958" when the year is
        // shared too.
        assert_eq!(
            birthday_label(&with(Some((4, 2)), Some(1990))).as_deref(),
            Some("Born April 2, 1990")
        );
        // Month and day without a shared year, and the year on its own.
        assert_eq!(
            birthday_label(&with(Some((1, 1)), None)).as_deref(),
            Some("Born January 1")
        );
        assert_eq!(
            birthday_label(&with(None, Some(1958))).as_deref(),
            Some("Born in 1958")
        );
        assert_eq!(birthday_label(&User::default()), None);
    }
    #[test]
    fn the_profile_cache_key_separates_viewers_and_folds_handle_case() {
        // X handles are case-insensitive, so two spellings of one account share
        // a cached profile; two viewers never do.
        assert_eq!(
            cache_key_for("42", "XEng"),
            cache_key_for("42", "xeng"),
            "the handle folds to lower case"
        );
        assert_ne!(
            cache_key_for("42", "xeng"),
            cache_key_for("43", "xeng"),
            "a different signed-in account gets its own entry"
        );
        assert_eq!(cache_key_for("", "Ada"), "/ada", "signed out has no id");
    }

    #[test]
    fn the_compact_bar_title_fades_in_as_the_avatar_scrolls_under() {
        // A 420px phone: a 140px banner (3:1), the 96px compact avatar and the
        // 53px bar. The title is hidden while the avatar is still below the
        // bar, ramps as it slides under, and is opaque once it has passed.
        let opacity =
            |scroll: f32| compact_bar_title_opacity(px(scroll), tokens::size::PROFILE_TITLE_FADE());
        assert_eq!(opacity(0.0), 0.0);
        assert_eq!(opacity(30.0), 0.0);
        let middle = opacity(90.0);
        assert!(
            middle > 0.0 && middle < 1.0,
            "mid-scroll is a fade: {middle}"
        );
        assert_eq!(opacity(200.0), 1.0);
        // Monotonic: scrolling further never dims the title.
        let mut previous = 0.0;
        for step in 0..25 {
            let value = opacity(step as f32 * 10.0);
            assert!(value >= previous);
            previous = value;
        }
    }
    #[test]
    fn the_tab_bar_matches_the_web_profile() {
        // profile.png shows four tabs, and no Highlights tab is drawn even for
        // an account with 1,132 highlighted posts (x.com/elonmusk).
        let labels: Vec<&str> = tabs_for(&User::default())
            .iter()
            .map(|tab| tab.label())
            .collect();
        assert_eq!(labels, ["Posts", "Replies", "Reposts", "Media"]);
        let with_highlights = User {
            highlights_count: 3,
            ..User::default()
        };
        assert_eq!(
            tabs_for(&with_highlights)
                .iter()
                .map(|tab| tab.label())
                .collect::<Vec<_>>(),
            labels,
            "x-web no longer lists Highlights"
        );
        // A subscription-selling account grows the Subs tab before Media
        // (x.com/elonmusk), whatever its pill says.
        let subscribed = User {
            has_subscriptions: true,
            ..User::default()
        };
        assert_eq!(
            tabs_for(&subscribed)
                .iter()
                .map(|tab| tab.label())
                .collect::<Vec<_>>(),
            ["Posts", "Replies", "Reposts", "Subs", "Media"]
        );
        assert_eq!(
            Tab::Subs.kind("42", PostOrder::Recent),
            FeedKind::UserSubs(String::from("42"))
        );
        assert!(Tab::Posts.owns_menu() && Tab::Media.owns_menu());
        assert!(!Tab::Replies.owns_menu() && !Tab::Highlights.owns_menu());
        assert!(!Tab::Subs.owns_menu());
        assert_eq!(
            Tab::Highlights.kind("42", PostOrder::Recent),
            FeedKind::UserHighlights(String::from("42"))
        );
    }

    #[test]
    fn the_posts_tab_hides_reposts_and_the_replies_tab_keeps_replies() {
        let own = Post {
            id: String::from("1"),
            ..Post::default()
        };
        let repost = Post {
            id: String::from("2"),
            reposted_by: Some(User::default()),
            ..Post::default()
        };
        let reply = Post {
            id: String::from("3"),
            replying_to: Some(String::from("ada")),
            ..Post::default()
        };
        let posts = Tab::Posts.filter().expect("the posts tab filters reposts");
        assert!(posts(&own));
        assert!(!posts(&repost));
        let replies = Tab::Replies
            .filter()
            .expect("the replies tab filters replies");
        assert!(replies(&reply));
        assert!(!replies(&own));
    }

    #[test]
    fn every_tab_pages_its_own_timeline() {
        assert_eq!(
            Tab::Posts.kind("42", PostOrder::Recent),
            FeedKind::User(String::from("42"))
        );
        assert_eq!(
            Tab::Replies.kind("42", PostOrder::Recent),
            FeedKind::UserReplies(String::from("42"))
        );
        assert_eq!(
            Tab::Reposts.kind("42", PostOrder::Recent),
            FeedKind::UserReposts(String::from("42"))
        );
        assert_eq!(
            Tab::Media.kind("42", PostOrder::Recent),
            FeedKind::UserMedia(String::from("42"))
        );
    }

    #[test]
    fn the_followed_by_sentence_names_two_faces_and_counts_the_rest() {
        let user = |name: &str| User {
            name: name.to_owned(),
            ..User::default()
        };
        assert_eq!(
            super::followed_by_sentence(&[user("Bitdancer")]),
            "Followed by Bitdancer"
        );
        assert_eq!(
            super::followed_by_sentence(&[user("Bitdancer"), user("Juan Linietsky")]),
            "Followed by Bitdancer and Juan Linietsky"
        );
        assert_eq!(
            super::followed_by_sentence(&[
                user("Bitdancer"),
                user("Juan Linietsky"),
                user("Ada"),
                user("Grace"),
            ]),
            "Followed by Bitdancer, Juan Linietsky and 2 others"
        );
        assert_eq!(
            super::followed_by_sentence(&[user("Ada"), user("Grace"), user("Alan")]),
            "Followed by Ada, Grace and 1 other"
        );
        assert_eq!(
            super::followed_by_sentence(&[user(""), user("")]),
            "Followed by people you follow"
        );
    }

    #[test]
    fn the_followed_by_row_stays_off_the_viewers_own_profile() {
        let spec = |me: bool, faces: usize| CardSpec {
            user: User::default(),
            me,
            pal: crate::ui::theme::Pal::dark(),
            tab: 0,
            tabs: vec![Tab::Posts],
            filter: MediaFilter::Videos,
            followed_by: (0..faces).map(|_| User::default()).collect(),
            followed_by_loaded: true,
            compact: false,
            more_focus: None,
            action_focus: None,
            following_focus: None,
            followers_focus: None,
            category_focus: None,
            banner_photo_focus: None,
            avatar_photo_focus: None,
            strip_scroll: gpui::ScrollHandle::new(),
            tab_focus: Vec::new(),
            bio: None,
            translation: BioTranslation::None,
            translate: std::rc::Rc::new(|_, _| {}),
        };
        assert!(super::followed_by_row(&spec(false, 2)).is_some());
        assert!(super::followed_by_row(&spec(true, 2)).is_none());
        // Nobody in common: x-web still prints its line once the query answered.
        assert!(super::followed_by_row(&spec(false, 0)).is_some());
        let pending = CardSpec {
            followed_by_loaded: false,
            ..spec(false, 0)
        };
        assert!(super::followed_by_row(&pending).is_none());
    }

    #[test]
    fn the_replies_tab_keeps_both_rows_of_a_conversation_module() {
        let filter = Tab::Replies.filter().expect("the replies tab filters");
        let parent = Post {
            id: String::from("p"),
            thread_index: 0,
            thread_len: 2,
            ..Post::default()
        };
        let answer = Post {
            id: String::from("a"),
            thread_index: 1,
            thread_len: 2,
            ..Post::default()
        };
        let plain = Post {
            id: String::from("x"),
            ..Post::default()
        };
        assert!(filter(&parent), "the answered post stays above its reply");
        assert!(filter(&answer), "the module's answer stays under the rail");
        assert!(!filter(&plain), "a post outside a module is not a reply");
    }

    #[test]
    fn view_posts_lifts_the_block_for_this_visit() {
        let blocked = User {
            blocking: true,
            ..User::default()
        };
        let open = User::default();
        assert!(super::blocked_for(&blocked, false), "the block stands");
        // "View posts" sets the flag: the timeline shows in place.
        assert!(!super::blocked_for(&blocked, true), "the visit lifts it");
        assert!(!super::blocked_for(&open, false), "an unblocked account");
    }

    #[test]
    fn a_protected_notice_reads_as_x_web_writes_it() {
        // x-web's message table: "Only approved followers can see @handle's
        // posts. To request access, click Follow." with "Learn more" after it.
        assert_eq!(
            protected_copy("localbuild"),
            "Only approved followers can see @localbuild's posts. To request access, click Follow."
        );
        // The live notice anchors it to support.x.com/articles/14016.
        assert_eq!(PROTECTED_HELP_URL, "https://support.x.com/articles/14016");
    }

    #[test]
    fn every_tab_has_x_webs_empty_copy() {
        let copy = |tab: Tab, filter: MediaFilter| super::empty_copy(tab, "ada", filter);
        assert_eq!(
            copy(Tab::Posts, MediaFilter::Videos),
            (
                String::from("@ada hasn’t posted"),
                String::from("When they do, their posts will show up here.")
            )
        );
        assert_eq!(
            copy(Tab::Reposts, MediaFilter::Videos).1,
            "When they repost, those posts will show up here."
        );
        // x-web's media sentence names no filter (its i18n has one string).
        assert_eq!(
            copy(Tab::Media, MediaFilter::Videos),
            (
                String::from("@ada hasn’t posted media"),
                String::from("Once they do, those posts will show up here.")
            )
        );
        assert_eq!(
            copy(Tab::Media, MediaFilter::Photos).0,
            "@ada hasn’t posted photos"
        );
        assert_eq!(
            copy(Tab::Replies, MediaFilter::Videos),
            (
                String::from("@ada hasn’t replied"),
                String::from("When they reply, their replies will show up here.")
            )
        );
        assert_eq!(
            copy(Tab::Highlights, MediaFilter::Videos).0,
            "@ada hasn’t highlighted any posts"
        );
        // The Subs tab's copy is the APK's own wording.
        assert_eq!(
            copy(Tab::Subs, MediaFilter::Videos),
            (
                String::from("@ada hasn’t posted any Subscription posts yet"),
                String::from("Subscription posts will appear here when posted.")
            )
        );
        assert_eq!(
            copy(Tab::Highlights, MediaFilter::Videos).1,
            "There are no highlighted posts available."
        );
    }

    #[test]
    fn the_posts_tab_labels_the_accounts_pinned_post() {
        let decorate = super::tab_decorator(Tab::Posts, Some("42"), "Ada");
        let mut pinned = Post {
            id: String::from("42"),
            ..Post::default()
        };
        let mut other = Post {
            id: String::from("43"),
            ..Post::default()
        };
        decorate(&mut pinned);
        decorate(&mut other);
        assert!(pinned.is_pinned);
        assert!(!other.is_pinned, "only the account's pinned post is marked");
    }

    #[test]
    fn the_reposts_tab_labels_every_entry_reposted() {
        let decorate = super::tab_decorator(Tab::Reposts, None, "Ada");
        let mut repost = Post {
            id: String::from("44"),
            reposted_by: Some(User::default()),
            ..Post::default()
        };
        decorate(&mut repost);
        // x-web leads the line with the account's own name: "Elon Musk reposted".
        assert_eq!(repost.social_context.as_deref(), Some("Ada reposted"));
        assert!(repost.reposted_by.is_none(), "the tab implies the reposter");
        let mut plain = Post {
            id: String::from("45"),
            ..Post::default()
        };
        decorate(&mut plain);
        assert!(plain.social_context.is_none(), "plain rows stay unlabelled");
    }

    #[test]
    fn the_media_filters_split_photos_from_videos_and_gifs() {
        use crate::data::{Media, MediaKind};
        let photo = Media {
            kind: MediaKind::Photo,
            ..Media::default()
        };
        let video = Media {
            kind: MediaKind::Video,
            ..Media::default()
        };
        let gif = Media {
            kind: MediaKind::Gif,
            ..Media::default()
        };
        let videos = MediaFilter::Videos;
        let photos = MediaFilter::Photos;
        assert_eq!(videos.label(), "Videos");
        assert_eq!(photos.label(), "Photos");
        assert!(videos.matches(&video));
        assert!(videos.matches(&gif), "a GIF plays like a video");
        assert!(!videos.matches(&photo));
        assert!(photos.matches(&photo));
        assert!(!photos.matches(&video));
    }
}
