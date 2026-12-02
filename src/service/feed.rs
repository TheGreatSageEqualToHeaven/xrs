//! Paged timelines as a reusable entity.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, Subscription};
use log::debug;

use crate::api::CommunityRanking;
use crate::data::{
    CommunityPeopleTab, ConnectionsTab, List, Media, MediaKind, NotificationItem, NotificationKind,
    NotificationView, Post, RelevancePrompt, SearchProduct, TimelinePage, User, fixtures,
};

use super::events::{MutationAction, MutationOutcome};
use super::{
    AuthState, ServiceEvent, ServiceEventBus, auth_state, bus, client, expire_session, fetch,
    follow_store, store, use_fixtures,
};

/// A community's people list labels roles: the first account administers, the
/// next moderates and the rest are members, as x-web's chips read.
fn label_fixture_roles(users: &mut Vec<User>, offset: usize, tab: CommunityPeopleTab) {
    for (ix, person) in users.iter_mut().enumerate() {
        person.community_role = Some(
            match (offset + ix) % 7 {
                0 => "Admin",
                1 => "Moderator",
                _ => "Member",
            }
            .to_owned(),
        );
    }
    // The Moderators tab lists only the roles that moderate.
    if tab == CommunityPeopleTab::Moderators {
        users.retain(|person| !matches!(person.community_role.as_deref(), None | Some("Member")));
    }
}

/// How long fixture mode pretends to be on the network.
const FIXTURE_DELAY: Duration = Duration::from_millis(120);

/// Posts per fixture page; fixtures repeat their five samples to fill one.
const FIXTURE_PAGE_SIZE: usize = 10;

/// Fixture feeds stop after this many pages so the end of a feed can be exercised.
const FIXTURE_PAGES: usize = 3;

/// Notification kinds the fixture inbox cycles through, so every row style and
/// tab has sample data offline.
const FIXTURE_KINDS: [NotificationKind; 14] = [
    NotificationKind::Like,
    NotificationKind::Follow,
    NotificationKind::Mention,
    NotificationKind::Repost,
    NotificationKind::Reply,
    NotificationKind::Quote,
    NotificationKind::Other,
    NotificationKind::Login,
    NotificationKind::Security,
    NotificationKind::Premium,
    NotificationKind::NewPosts,
    NotificationKind::Spaces,
    NotificationKind::Milestone,
    NotificationKind::ListAdded,
];

/// The sentences of the fixture inbox's system rows: X's own wording for a new
/// sign-in, a security notice, a Premium update and the new-posts bell.
const FIXTURE_SYSTEM_ROWS: [(NotificationKind, &str); 4] = [
    (NotificationKind::Login, "New login to X from a new device"),
    (
        NotificationKind::Security,
        "Your account's security settings changed",
    ),
    (
        NotificationKind::Premium,
        "Your X Premium subscription is active",
    ),
    (
        NotificationKind::NewPosts,
        "New posts from accounts you follow",
    ),
];

/// Further actors attached to fixture aggregated rows ("and 2 others").
const FIXTURE_OTHERS: usize = 2;

/// Which timeline a `Feed` shows and how to page it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedKind {
    /// The signed-in home timeline, "For you" or "Following".
    Home { latest: bool },
    /// A user's posts, by numeric id.
    User(String),
    /// A user's posts ordered by likes (the profile's "Most liked" filter,
    /// x-web's `UserTweets` read with `sortByMostLiked`).
    UserMostLiked(String),
    /// A user's posts and replies (the profile Replies tab).
    UserReplies(String),
    /// The posts a user reposted (the profile Reposts tab).
    UserReposts(String),
    /// A user's photos and videos (the profile Media tab).
    UserMedia(String),
    /// A user's highlighted posts (the profile Highlights tab).
    UserHighlights(String),
    /// Search results for one tab, selected by `product`.
    Search {
        query: String,
        product: SearchProduct,
    },
    /// The account's saved posts.
    Bookmarks,
    /// One bookmark folder's saved posts, by folder id.
    BookmarkFolder(String),
    /// The posts the account liked.
    Likes,
    /// The communities explore timeline.
    Communities,
    /// One community's timeline, by numeric community id, in one of its tabs.
    Community {
        id: String,
        ranking: CommunityRanking,
    },
    /// One List's timeline, by numeric list id.
    List(String),
    /// One List's members, by numeric list id.
    ListMembers(String),
    /// One List's followers (x-web's "List followers" page), by list id.
    ListSubscribers(String),
    /// Mentions, likes and follows, rendered as a post feed.
    Notifications,
    /// The "Liked" page behind a multi-post like notification: the posts its
    /// notification's Urt endpoint lists, by endpoint path.
    NotificationView(String),
    /// One community's people list, by numeric community id.
    CommunityPeople {
        tab: CommunityPeopleTab,
        community_id: String,
    },
    /// An account's subscriber-only posts (x-web's "Subs" tab).
    UserSubs(String),
    /// One of a profile's connection lists, by numeric user id.
    Connections {
        tab: ConnectionsTab,
        user_id: String,
    },
    /// The posts that quote one post (its Quotes engagement list).
    Quotes(String),
    /// The accounts that reposted one post.
    PostReposters(String),
    /// The accounts that liked one post (its Likes engagement list).
    PostLikers(String),
}

impl FeedKind {
    /// Short name used in log lines.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Home { .. } => "home",
            Self::User(_) => "user",
            Self::UserMostLiked(_) => "user most liked",
            Self::UserReplies(_) => "user replies",
            Self::UserReposts(_) => "user reposts",
            Self::UserMedia(_) => "user media",
            Self::UserHighlights(_) => "user highlights",
            Self::UserSubs(_) => "user subs",
            Self::Search { .. } => "search",
            Self::Bookmarks => "bookmarks",
            Self::BookmarkFolder(_) => "bookmark folder",
            Self::Likes => "likes",
            Self::Communities => "communities",
            Self::Community { .. } => "community",
            Self::List(_) => "list",
            Self::ListMembers(_) => "list members",
            Self::ListSubscribers(_) => "list subscribers",
            Self::Notifications => "notifications",
            Self::NotificationView(_) => "notification view",
            Self::CommunityPeople { tab, .. } => tab.label(),
            Self::Connections { tab, .. } => tab.label(),
            Self::Quotes(_) => "quotes",
            Self::PostReposters(_) => "reposters",
            Self::PostLikers(_) => "likers",
        }
    }
}

/// A cursor-paged timeline with generation guards against stale responses.
pub struct Feed {
    kind: FeedKind,
    posts: Vec<Post>,
    notifications: Vec<NotificationItem>,
    /// Accounts of a People search feed; empty for every other feed.
    users: Vec<User>,
    /// Lists of a Lists search feed; empty for every other feed.
    lists: Vec<List>,
    /// The relevance question a Top search page carried, if any.
    relevance: Option<RelevancePrompt>,
    /// How many posts that page listed before the question.
    relevance_after: usize,
    cursor_bottom: Option<String>,
    loading: bool,
    loading_more: bool,
    reached_end: bool,
    error: Option<String>,
    generation: u64,
    /// Whether the current contents came from the live API (`Some(false)`: fixtures).
    /// `None` until a load has started, e.g. while the stored session is still loading.
    source_live: Option<bool>,
    /// Reloads the feed when the session switches between fixtures and live data.
    _auth_subscription: Option<Subscription>,
    /// Conversation modules whose "Show more replies" page is in flight, keyed
    /// by the module's last post.
    thread_more: std::collections::HashSet<String>,
}

impl Feed {
    /// An empty feed; call `refresh` (or use `Feed::open`) to fill it.
    pub fn new(kind: FeedKind) -> Self {
        Self {
            kind,
            posts: Vec::new(),
            notifications: Vec::new(),
            users: Vec::new(),
            lists: Vec::new(),
            relevance: None,
            relevance_after: 0,
            cursor_bottom: None,
            loading: false,
            loading_more: false,
            // Nothing has been fetched yet, so there is no page to load more from.
            reached_end: true,
            error: None,
            generation: 0,
            source_live: None,
            _auth_subscription: None,
            thread_more: std::collections::HashSet::new(),
        }
    }

    /// Creates the feed and starts its first load.
    pub fn open(kind: FeedKind, cx: &mut App) -> Entity<Self> {
        let feed = cx.new(|cx| Self {
            _auth_subscription: bus(cx).map(|bus| cx.subscribe(&bus, Self::on_service_event)),
            ..Self::new(kind)
        });
        feed.update(cx, Feed::refresh);
        feed
    }

    /// Refreshes once the data source changes: sign-in, sign-out or the stored
    /// session finishing loading. Profile updates within a session are ignored.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        // A post hidden with "Not interested" leaves the loaded pages too.
        if let ServiceEvent::PostHidden(id) = event {
            let before = self.posts.len();
            self.posts.retain(|post| post.id != *id);
            if self.posts.len() != before {
                cx.notify();
            }
            return;
        }
        // Undo brings the row back; the page reads its first page again, which
        // is where the post was dropped from.
        if let ServiceEvent::PostUnhidden(id) = event {
            debug!("undoing \"not interested\" on {id}");
            self.refresh(cx);
            return;
        }
        // A deleted post leaves every loaded page it appeared on.
        if let ServiceEvent::Mutation {
            action: MutationAction::Delete,
            post_id: Some(id),
            outcome: MutationOutcome::Applied,
        } = event
        {
            let before = self.posts.len();
            self.posts.retain(|post| post.id != *id);
            if self.posts.len() != before {
                cx.notify();
            }
            return;
        }
        // A bookmark toggled anywhere updates the saved-posts timeline in
        // place: an unbookmarked row leaves at once, and a newly saved post
        // the page has never read is fetched back to the top, which is what
        // x-web's cache write does.
        if let ServiceEvent::Mutation {
            action: MutationAction::Bookmark,
            post_id: Some(id),
            outcome: MutationOutcome::Applied,
        } = event
        {
            self.on_bookmark(id, cx);
            return;
        }
        if let ServiceEvent::BookmarkFolderChanged(id) = event {
            // A live put or remove changed this folder's saved posts just as a
            // sample edit changes the local index: either way the page reads
            // the folder again.
            if matches!(&self.kind, FeedKind::BookmarkFolder(folder) if folder == id) {
                self.refresh(cx);
            }
            return;
        }
        // Another account's session is live: whatever this feed holds belongs
        // to the previous one, so it reads again from the top.
        if matches!(event, ServiceEvent::SessionSwitched) {
            self.refresh(cx);
            return;
        }
        let ServiceEvent::Auth(state) = event else {
            return;
        };
        if matches!(**state, AuthState::Unknown | AuthState::LoggingIn) {
            return;
        }
        if self.source_live != Some(!use_fixtures(cx)) {
            self.refresh(cx);
        }
    }

    /// Applies one bookmark toggle to the saved-posts timeline.
    fn on_bookmark(&mut self, id: &str, cx: &mut Context<'_, Self>) {
        match bookmark_step(&self.kind, &self.posts, id, store::bookmarked(id, cx)) {
            BookmarkStep::Removed => {
                if drop_post(&mut self.posts, id) {
                    cx.notify();
                }
            }
            BookmarkStep::Reload => self.refresh(cx),
            BookmarkStep::Nothing => {}
        }
    }

    /// The `XRS_TOGGLE_BOOKMARK` screenshot aid: once, on the saved-posts
    /// timeline and only in fixture mode, takes the bookmark off one post so
    /// the page's in-place update can be captured without driving the window.
    /// The value is a post id, or `first` for the top row.
    fn bookmark_aid(&self, cx: &mut Context<'_, Self>) {
        static DONE: AtomicBool = AtomicBool::new(false);
        if !matches!(self.kind, FeedKind::Bookmarks) || !use_fixtures(cx) {
            return;
        }
        let Some(wanted) = crate::dev_aid::value("XRS_TOGGLE_BOOKMARK") else {
            return;
        };
        let id = if wanted == "first" {
            let Some(post) = self.posts.first() else {
                return;
            };
            post.id.clone()
        } else {
            wanted
        };
        if !self.posts.iter().any(|post| post.id == id) {
            return;
        }
        if DONE.swap(true, Ordering::Relaxed) {
            return;
        }
        cx.spawn(async move |_this, cx| {
            cx.background_executor().timer(FIXTURE_DELAY).await;
            cx.update(|cx| super::toggle_bookmark(&id, false, cx));
        })
        .detach();
    }
    /// The timeline this feed pages through.
    pub fn kind(&self) -> &FeedKind {
        &self.kind
    }

    /// The posts loaded so far, newest first within each page.
    pub fn posts(&self) -> &[Post] {
        &self.posts
    }

    /// The notification items loaded so far, for the notifications feed.
    pub fn notifications(&self) -> &[NotificationItem] {
        &self.notifications
    }

    /// The accounts loaded so far, for the People tab of search.
    pub fn users(&self) -> &[User] {
        &self.users
    }

    /// The lists loaded so far, for the Lists tab of search.
    pub fn lists(&self) -> &[List] {
        &self.lists
    }

    /// The relevance question the first page carried, if any.
    pub fn relevance(&self) -> Option<&RelevancePrompt> {
        self.relevance.as_ref()
    }

    /// How many posts the first page listed before that question.
    pub fn relevance_after(&self) -> usize {
        self.relevance_after
    }

    /// The last load failure, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Whether the first page is in flight.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Whether a follow-up page is in flight.
    pub fn is_loading_more(&self) -> bool {
        self.loading_more
    }

    /// Whether `load_more` can fetch another page.
    pub fn has_more(&self) -> bool {
        !self.reached_end && self.cursor_bottom.is_some()
    }

    /// The cursor for the next page, when there is one.
    #[expect(
        dead_code,
        reason = "cursor is part of the feed paging API for future consumers"
    )]
    pub fn cursor_bottom(&self) -> Option<&str> {
        self.cursor_bottom.as_deref()
    }

    /// The generation of the current load; responses from older ones are dropped.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "generation is part of the feed diagnostics API")
    )]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Empties a saved-posts timeline after "Clear all Bookmarks" was
    /// confirmed: the posts are gone from the page and no page can bring them
    /// back while the page stays open (a live read would answer empty too).
    pub fn clear_saved(&mut self, cx: &mut Context<'_, Self>) {
        if !matches!(self.kind, FeedKind::Bookmarks | FeedKind::BookmarkFolder(_)) {
            return;
        }
        self.posts.clear();
        self.reached_end = true;
        self.cursor_bottom = None;
        self.loading = false;
        self.loading_more = false;
        cx.notify();
    }

    /// Reloads from the newest page, replacing everything already shown.
    pub fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        let request = self.begin_refresh();
        cx.notify();
        if matches!(auth_state(cx), AuthState::Unknown) {
            // The stored session is still being read; the auth event will refresh us.
            self.source_live = None;
            return;
        }
        let kind = self.kind.clone();
        self.source_live = Some(!use_fixtures(cx));
        if use_fixtures(cx) {
            spawn_fixture_page(cx, request, kind, None, true);
            return;
        }
        let Some(api) = client(cx) else {
            self.fail(request, "not signed in".to_owned());
            cx.notify();
            return;
        };
        let request_client = Arc::clone(&api);
        // The request goes out here, before the returned task is first polled:
        // a first page fetched while the window is still being built costs the
        // person nothing, where queueing it behind the frame would.
        let fetch = cx.background_spawn(async move {
            fetch::call_blocking(&api, |api| fetch::request_page(&kind, api, None))
        });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let expired = result.as_ref().err().is_some_and(fetch::is_auth_failure);
            let outcome = result.map_err(|err| err.to_string());
            if let Err(err) = this.update(cx, |feed, cx| {
                if !super::is_current_client(cx, &request_client) {
                    return;
                }
                feed.apply(request, outcome, true, cx);
                if expired {
                    expire_session(cx);
                }
            }) {
                debug!("feed was closed before its timeline arrived: {err}");
            }
        })
        .detach();
    }

    /// Fetches the newest page for a caller that keeps its own copy of the
    /// rows (the search Latest refresh pill). Unlike `refresh` this does not
    /// touch the feed: the caller decides whether to prepend the posts.
    pub(crate) fn newest_page(
        kind: &FeedKind,
        cx: &mut App,
    ) -> gpui::Task<Result<TimelinePage, String>> {
        if use_fixtures(cx) {
            let kind = kind.clone();
            return cx.spawn(async move |cx| {
                cx.background_executor().timer(FIXTURE_DELAY).await;
                Ok(fixture_page(&kind, 0))
            });
        }
        let Some(api) = client(cx) else {
            return gpui::Task::ready(Err(String::from("not signed in")));
        };
        let kind = kind.clone();
        cx.background_spawn(async move {
            let result = fetch::call_blocking(&api, |api| fetch::request_page(&kind, api, None));
            result.map_err(|error| error.to_string())
        })
    }

    /// Appends the next page. No-op while a load is in flight or the feed is complete.
    pub fn load_more(&mut self, cx: &mut Context<'_, Self>) {
        let Some(request) = self.begin_more() else {
            return;
        };
        cx.notify();
        let kind = self.kind.clone();
        let cursor = self.cursor_bottom.clone();
        if use_fixtures(cx) {
            spawn_fixture_page(cx, request, kind, cursor, false);
            return;
        }
        let Some(api) = client(cx) else {
            self.fail(request, "not signed in".to_owned());
            cx.notify();
            return;
        };
        let request_client = Arc::clone(&api);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let cursor = cursor.as_deref();
                    fetch::call_blocking(&api, |api| fetch::request_page(&kind, api, cursor))
                })
                .await;
            let expired = result.as_ref().err().is_some_and(fetch::is_auth_failure);
            let outcome = result.map_err(|err| err.to_string());
            if let Err(err) = this.update(cx, |feed, cx| {
                if !super::is_current_client(cx, &request_client) {
                    return;
                }
                feed.apply(request, outcome, false, cx);
                if expired {
                    expire_session(cx);
                }
            }) {
                debug!("feed was closed before its next page arrived: {err}");
            }
        })
        .detach();
    }

    /// Puts a just-published post at the top, replacing any earlier copy of it.
    pub fn prepend(&mut self, post: Post, cx: &mut Context<'_, Self>) {
        // A post the viewer deleted never comes back, even when another view
        // (the composer's Created event) still holds a copy.
        if store::is_deleted(&post.id, cx) || store::is_hidden(&post.id, cx) {
            return;
        }
        self.front_insert(post);
        cx.notify();
    }

    /// Puts several new posts at the top, keeping their order (newest first).
    pub fn prepend_many(&mut self, posts: Vec<Post>, cx: &mut Context<'_, Self>) {
        for post in posts.into_iter().rev() {
            if store::is_deleted(&post.id, cx) || store::is_hidden(&post.id, cx) {
                continue;
            }
            self.front_insert(post);
        }
        cx.notify();
    }

    /// Marks the start of a refresh and returns its generation.
    fn begin_refresh(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.loading_more = false;
        self.error = None;
        self.generation
    }

    /// Marks the start of a follow-up page, or `None` when one cannot start.
    fn begin_more(&mut self) -> Option<u64> {
        if self.loading || self.loading_more || self.reached_end {
            return None;
        }
        self.loading_more = true;
        Some(self.generation)
    }

    /// Applies a finished page when it still belongs to the current generation.
    fn apply(
        &mut self,
        request: u64,
        outcome: Result<TimelinePage, String>,
        replace: bool,
        cx: &mut Context<'_, Self>,
    ) {
        match outcome {
            Ok(page) => {
                if !self.apply_page(request, page, replace) {
                    return;
                }
                // The page may already carry an engagement or a follow the
                // store was holding optimistically; drop those before drawing.
                store::reconcile(cx, self.posts());
                follow_store::reconcile(cx, self.posts().iter().map(|post| &post.author));
                self.bookmark_aid(cx);
            }
            Err(message) => {
                log::warn!("{:?} failed to load: {message}", self.kind);
                if !self.fail(request, message) {
                    return;
                }
            }
        }
        cx.notify();
    }

    /// Merges a page into the state; returns false when the response is stale.
    fn apply_page(&mut self, request: u64, page: TimelinePage, replace: bool) -> bool {
        if request != self.generation {
            debug!("dropping a stale page from generation {request}");
            return false;
        }
        debug!(
            "{} page: {} posts, cursor top {}, cursor bottom {}",
            self.kind.label(),
            page.posts.len(),
            cursor_state(page.cursor_top.as_deref()),
            cursor_state(page.cursor_bottom.as_deref())
        );
        if replace {
            self.posts = page.posts;
            self.notifications = page.notifications;
            self.users = page.users;
            self.lists = page.lists;
            // The question belongs to the first page; a later page cannot add
            // one, and a reload that carries none clears it.
            self.relevance = page.relevance;
            self.relevance_after = page.relevance_after;
        } else {
            merge_posts(&mut self.posts, page.posts);
            merge_notifications(&mut self.notifications, page.notifications);
            merge_users(&mut self.users, page.users);
            merge_lists(&mut self.lists, page.lists);
        }
        self.reached_end = page.cursor_bottom.is_none();
        self.cursor_bottom = page.cursor_bottom;
        self.loading = false;
        self.loading_more = false;
        self.error = None;
        true
    }

    /// Records a load failure; returns false when the response is stale.
    fn fail(&mut self, request: u64, message: String) -> bool {
        if request != self.generation {
            debug!("dropping a stale error from generation {request}");
            return false;
        }
        self.error = Some(message);
        self.loading = false;
        self.loading_more = false;
        true
    }

    /// Pages a conversation module: fetches the posts behind `cursor` and
    /// splices them straight after `after_post_id`, where the module's
    /// "Show more replies" row stands.
    ///
    /// x-web answers a module cursor with the same timeline query it came
    /// from, so the feed's own kind picks the endpoint. The request is a read
    /// like any page; a failure leaves the feed untouched, which is why rows
    /// keep opening the post as their fallback.
    pub fn load_thread_more(
        &mut self,
        after_post_id: &str,
        cursor: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let key = after_post_id.to_owned();
        if self.thread_more.contains(&key) {
            debug!("a conversation page for post {key} is already in flight");
            return;
        }
        if use_fixtures(cx) {
            // Fixture timelines carry no module cursors to page.
            debug!("conversation paging needs a live session");
            return;
        }
        let Some(api) = client(cx) else {
            log::warn!("a conversation page was requested without a session");
            return;
        };
        self.thread_more.insert(key.clone());
        cx.notify();
        let kind = self.kind.clone();
        let request = self.generation;
        let cursor = cursor.to_owned();
        let request_client = Arc::clone(&api);
        cx.spawn(async move |this, cx| {
            let requested = key.clone();
            let result = cx
                .background_spawn(async move {
                    fetch::call_blocking(&api, |api| {
                        fetch::request_page(&kind, api, Some(cursor.as_str()))
                    })
                })
                .await;
            let expired = result.as_ref().err().is_some_and(fetch::is_auth_failure);
            let outcome = result.map_err(|err| err.to_string());
            if let Err(err) = this.update(cx, |feed, cx| {
                if !super::is_current_client(cx, &request_client) {
                    return;
                }
                feed.apply_thread_page(request, &requested, outcome, cx);
                if expired {
                    expire_session(cx);
                }
            }) {
                debug!("feed was closed before its conversation page arrived: {err}");
            }
        })
        .detach();
    }

    /// Splices a fetched module page into the current run and clears its
    /// in-flight marker; stale answers are dropped.
    fn apply_thread_page(
        &mut self,
        request: u64,
        after_post_id: &str,
        outcome: Result<TimelinePage, String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.thread_more.remove(after_post_id);
        if request != self.generation {
            debug!("dropping a stale conversation page from generation {request}");
            cx.notify();
            return;
        }
        match outcome {
            Ok(page) => {
                let added = splice_thread(
                    &mut self.posts,
                    after_post_id,
                    page.posts,
                    page.cursor_bottom.clone(),
                );
                debug!("conversation page after post {after_post_id}: {added} posts spliced in");
                if added > 0 {
                    store::reconcile(cx, self.posts());
                    follow_store::reconcile(cx, self.posts().iter().map(|post| &post.author));
                }
            }
            Err(message) => log::warn!("a conversation page failed to load: {message}"),
        }
        cx.notify();
    }

    fn front_insert(&mut self, post: Post) {
        self.posts.retain(|existing| existing.id != post.id);
        self.posts.insert(0, post);
    }
}

/// Splices a conversation page's posts into the run that ends at
/// `after_post_id`, renumbering the rail so the module stays one continuous
/// thread, and returns how many posts were added.
///
/// The page repeats the run's last post as its first entry, so posts already
/// shown are skipped. When the page carries a cursor of its own the module
/// keeps its prompt, and the prompt's cursor moves on to the new last post.
fn splice_thread(
    posts: &mut Vec<Post>,
    after_post_id: &str,
    page: Vec<Post>,
    next_cursor: Option<String>,
) -> usize {
    let Some(anchor) = posts.iter().position(|post| post.id == after_post_id) else {
        debug!("a conversation page arrived for a post the feed no longer shows");
        return 0;
    };
    let run_len = posts[anchor].thread_len.max(1);
    let run_start = anchor.saturating_sub(run_len - 1);
    let prompt = posts[anchor].thread_more.clone();
    let mut fresh: Vec<Post> = Vec::new();
    for post in page {
        if post.id == after_post_id || posts.iter().any(|shown| shown.id == post.id) {
            continue;
        }
        fresh.push(post);
    }
    let added = fresh.len();
    if added == 0 {
        return 0;
    }
    let total = run_len + added;
    // The run keeps its order; the new posts continue its numbering, so the
    // rail joins them to the posts that were already there.
    for (index, post) in posts[run_start..=anchor].iter_mut().enumerate() {
        post.thread_index = index;
        post.thread_len = total;
        post.thread_more = None;
        post.thread_cursor = None;
    }
    for (index, mut post) in fresh.into_iter().enumerate() {
        post.thread_index = run_len + index;
        post.thread_len = total;
        post.thread_more = None;
        post.thread_cursor = None;
        posts.insert(anchor + 1 + index, post);
    }
    if let (Some(cursor), Some(last)) = (next_cursor, posts.get_mut(anchor + added)) {
        // The module still has posts behind it: move its prompt down to the
        // new end of the run, with the cursor that continues from there.
        last.thread_more = prompt;
        last.thread_cursor = Some(cursor);
    }
    added
}

/// Loads a fixture page after a short simulated delay, then applies it.
fn spawn_fixture_page(
    cx: &mut Context<'_, Feed>,
    request: u64,
    kind: FeedKind,
    cursor: Option<String>,
    replace: bool,
) {
    // The simulated latency starts when the page is asked for, not when the
    // returned task first runs, so a fixture run models a request issued from
    // the constructor rather than one queued behind the first frame.
    let latency = cx.background_executor().timer(FIXTURE_DELAY);
    cx.spawn(async move |this, cx| {
        // `XRS_FIXTURE_STATE` pins the shared error and loading states for
        // screenshots: `error` answers this page with a failure and `loading`
        // never answers at all. `tab-error` and `tab-loading` do the same to
        // this timeline alone, so a page whose own record came from another
        // query (the profile's header) can be captured over a failing tab.
        let state = crate::dev_aid::value("XRS_FIXTURE_STATE");
        let state = state.as_deref().map(str::trim);
        if matches!(state, Some("loading" | "tab-loading")) {
            std::future::pending::<()>().await;
        }
        latency.await;
        // `more-error` fails only a follow-up page, so a capture can show the
        // inline Retry row under rows that were already on screen.
        if state == Some("more-error") && !replace {
            if let Err(err) = this.update(cx, |feed, cx| {
                feed.apply(
                    request,
                    Err(String::from("the next page failed")),
                    replace,
                    cx,
                );
            }) {
                debug!("feed was closed before its failed page: {err}");
            }
            return;
        }
        // `ratelimit` answers with a 429 whose reset second the shared error
        // state counts down to, exactly as a live answer would.
        if state == Some("ratelimit") {
            let reset = super::ratelimit::aid_reset(super::ratelimit::now_secs());
            super::ratelimit::note(reset);
            if let Err(err) = this.update(cx, |feed, cx| {
                feed.apply(request, Err(super::ratelimit::message(reset)), replace, cx);
            }) {
                debug!("feed was closed before its rate limit arrived: {err}");
            }
            return;
        }
        if state == Some("empty") {
            if let Err(err) = this.update(cx, |feed, cx| {
                feed.apply(request, Ok(TimelinePage::default()), replace, cx);
            }) {
                debug!("feed was closed before its empty page arrived: {err}");
            }
            return;
        }
        if matches!(state, Some("error" | "tab-error")) {
            if let Err(err) = this.update(cx, |feed, cx| {
                feed.apply(request, Err(String::from("fixture error")), replace, cx);
            }) {
                debug!("feed was closed before its fixture error arrived: {err}");
            }
            return;
        }
        let mut page = fixture_page(&kind, fixture_page_index(cursor.as_deref()));
        if let Err(err) = this.update(cx, |feed, cx| {
            if let FeedKind::BookmarkFolder(id) = &kind {
                super::bookmark_folders::revise_fixture_page(id, replace, &mut page.posts, cx);
            }
            feed.apply(request, Ok(page), replace, cx);
        }) {
            debug!("feed was closed before its fixture page arrived: {err}");
        }
    })
    .detach();
}

/// Whether a cursor is set, for log lines that must not carry cursor values.
fn cursor_state(cursor: Option<&str>) -> &'static str {
    if cursor.is_some() {
        "present"
    } else {
        "absent"
    }
}

/// What one bookmark toggle does to the saved-posts timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BookmarkStep {
    /// The row leaves the page.
    Removed,
    /// The newly saved post is not in the page yet, so it is read back.
    Reload,
    /// Another timeline, or the page already agrees with the toggle.
    Nothing,
}

/// The step a bookmark toggle takes on a timeline. x-web writes the toggle
/// into its cached saved-posts page, so the page never reloads or navigates:
/// an unsaved row leaves at once, and a post saved elsewhere is read back.
fn bookmark_step(kind: &FeedKind, posts: &[Post], id: &str, saved: Option<bool>) -> BookmarkStep {
    if !matches!(kind, FeedKind::Bookmarks | FeedKind::BookmarkFolder(_)) {
        return BookmarkStep::Nothing;
    }
    let listed = posts.iter().any(|post| post.id == id);
    match saved {
        Some(false) if listed => BookmarkStep::Removed,
        Some(true) if !listed => BookmarkStep::Reload,
        Some(_) | None => BookmarkStep::Nothing,
    }
}

/// Drops one post from a page, reporting whether it was there.
fn drop_post(posts: &mut Vec<Post>, id: &str) -> bool {
    let before = posts.len();
    posts.retain(|post| post.id != id);
    posts.len() != before
}

/// Appends `page` to `posts`, skipping ids that are already shown.
fn merge_posts(posts: &mut Vec<Post>, page: Vec<Post>) {
    posts.reserve(page.len());
    for post in page {
        if posts.iter().any(|existing| existing.id == post.id) {
            debug!("dropping duplicate post {} from a page", post.id);
        } else {
            posts.push(post);
        }
    }
}

/// Appends `page` to the notification items, skipping ids already shown.
fn merge_notifications(items: &mut Vec<NotificationItem>, page: Vec<NotificationItem>) {
    items.reserve(page.len());
    for item in page {
        if items.iter().any(|existing| existing.id == item.id) {
            debug!("dropping duplicate notification {} from a page", item.id);
        } else {
            items.push(item);
        }
    }
}

/// Appends `page` to the accounts, skipping handles already shown so a
/// repeated search hit does not draw the same row twice.
fn merge_users(users: &mut Vec<User>, page: Vec<User>) {
    users.reserve(page.len());
    for user in page {
        let seen = users
            .iter()
            .any(|existing| existing.screen_name.eq_ignore_ascii_case(&user.screen_name));
        if seen {
            debug!(
                "dropping duplicate account {} from a page",
                user.screen_name
            );
        } else {
            users.push(user);
        }
    }
}

/// Appends `page` to the lists, skipping ids already shown.
fn merge_lists(lists: &mut Vec<List>, page: Vec<List>) {
    lists.reserve(page.len());
    for list in page {
        if lists.iter().any(|existing| existing.id == list.id) {
            debug!("dropping duplicate list {} from a page", list.id);
        } else {
            lists.push(list);
        }
    }
}

/// The posts in `fetched` that the timeline does not already show.
///
/// Newest first, deduplicated against both the loaded posts and each other; the
/// loaded order is never touched, which keeps the reader's scroll anchor.
pub fn unseen_posts(existing: &[Post], fetched: &[Post]) -> Vec<Post> {
    let mut seen: std::collections::HashSet<&str> =
        existing.iter().map(|post| post.id.as_str()).collect();
    let mut out = Vec::new();
    for post in fetched {
        if seen.insert(post.id.as_str()) {
            out.push(post.clone());
        }
    }
    out
}

/// Screenshot aids that rewrite the first fixture row of a post feed:
/// `XRS_OWN_POST=1` makes it the viewer's own (so the ⋯ menu's owner-only rows
/// exist) and `XRS_LONG_NAME=1` gives it a long name, handle, check and
/// affiliate badge (so the header's truncation order can be captured).
fn apply_row_aids(posts: &mut [Post]) {
    let Some(first) = posts.first_mut() else {
        return;
    };
    if crate::dev_aid::aid("XRS_OWN_POST").is_some() {
        first.author = fixtures::me();
    }
    // "XRS_EDITABLE_POST=1" also puts the row inside the Premium edit window.
    if crate::dev_aid::aid("XRS_EDITABLE_POST").is_some() {
        fixtures::make_editable_own(first);
    }
    if crate::dev_aid::aid("XRS_LONG_NAME").is_some() {
        first.author.name = String::from("Rust Weekly Community Newsletter Europe");
        first.author.screen_name = String::from("rustweekly_community_newsletter_eur");
        first.author.verified = true;
        first.author.affiliate_badge_url =
            Some(String::from("https://picsum.photos/seed/xrsaff/48/48"));
    }
}

/// The extra shapes a Search Top/Latest row carries: every fifth row is
/// sensitive (the Content-warning overlay's sample), the second quotes another
/// result, and the third is a reply with its "Replying to" line.
fn search_row_aids(post: &mut Post, ix: usize) {
    if ix % 5 == 1 {
        post.sensitive = true;
    }
    if ix == 1
        && let Some(focal) = fixtures::sample_posts().into_iter().next()
    {
        post.quoted = Some(Box::new(focal));
    }
    if ix == 2 {
        post.replying_to = Some(String::from("XEng"));
    }
}

/// One fixture page: the samples repeated with unique ids, so rows stay distinguishable.
fn fixture_page(kind: &FeedKind, index: usize) -> TimelinePage {
    if fixtures_empty(kind) {
        return TimelinePage::default();
    }
    let offset = index.saturating_mul(FIXTURE_PAGE_SIZE);
    let next = index + 1;
    let cursor_bottom = (next < fixture_pages()).then(|| next.to_string());
    // The "Liked" page behind a multi-post like lists the sample posts in the
    // notification fixture row, so the page has rows offline.
    if matches!(kind, FeedKind::NotificationView(_)) {
        let posts = fixtures::sample_posts().iter().take(2).cloned().collect();
        return TimelinePage {
            posts,
            ..TimelinePage::default()
        };
    }
    if matches!(kind, FeedKind::Notifications) {
        let notifications = fixture_notifications(offset, FIXTURE_PAGE_SIZE);
        let posts = notifications
            .iter()
            .filter_map(|item| item.post.clone())
            .collect();
        return TimelinePage {
            posts,
            notifications,
            cursor_top: None,
            cursor_bottom,
            ..TimelinePage::default()
        };
    }
    // A People search page lists accounts and a Lists page lists lists; every
    // other feed pages posts.
    let (posts, users, lists) = match kind {
        FeedKind::Search {
            product: SearchProduct::People,
            ..
        }
        | FeedKind::Connections { .. }
        | FeedKind::CommunityPeople { .. }
        | FeedKind::ListMembers(_)
        | FeedKind::ListSubscribers(_)
        | FeedKind::PostReposters(_)
        | FeedKind::PostLikers(_) => (
            Vec::new(),
            fixture_users(offset, FIXTURE_PAGE_SIZE),
            Vec::new(),
        ),
        FeedKind::Search {
            product: SearchProduct::Lists,
            ..
        } => (
            Vec::new(),
            Vec::new(),
            fixture_lists(offset, FIXTURE_PAGE_SIZE),
        ),
        _ => (
            fixture_posts_for(kind, offset, FIXTURE_PAGE_SIZE),
            Vec::new(),
            Vec::new(),
        ),
    };
    let mut users = users;
    if let FeedKind::CommunityPeople { tab, .. } = kind {
        label_fixture_roles(&mut users, offset, *tab);
    }
    let mut posts = posts;
    if offset == 0 {
        apply_row_aids(&mut posts);
    }
    // Screenshot aid: `XRS_TOMBSTONES=1` puts X's unavailable cells at the
    // head of a post feed's first page, so the rows have offline copy to draw.
    if offset == 0 && !posts.is_empty() && crate::dev_aid::aid("XRS_TOMBSTONES").is_some() {
        let mut rows = fixtures::sample_tombstones();
        rows.append(&mut posts);
        posts = rows;
    }
    let (relevance, relevance_after) = fixture_relevance(kind, offset, posts.len());
    TimelinePage {
        posts,
        users,
        lists,
        relevance,
        relevance_after,
        cursor_top: None,
        cursor_bottom,
        ..TimelinePage::default()
    }
}
/// Whether `XRS_EMPTY_FEEDS` names this feed, a screenshot aid that leaves
/// the named timelines (comma-separated `FeedKind::label` names, e.g.
/// `bookmarks`) empty so their own empty states can be captured.
fn fixtures_empty(kind: &FeedKind) -> bool {
    crate::dev_aid::value("XRS_EMPTY_FEEDS")
        .is_some_and(|names| names.split(',').any(|name| name.trim() == kind.label()))
}

/// How many pages a fixture timeline has.
///
/// `XRS_FIXTURE_PAGES` widens it for a memory run that needs hundreds of rows:
/// the sample posts repeat, so a long timeline is the same data under new ids
/// and cursors.
fn fixture_pages() -> usize {
    crate::dev_aid::value("XRS_FIXTURE_PAGES")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|pages| *pages > 0)
        .unwrap_or(FIXTURE_PAGES)
}

/// Reads the fixture cursor back as a page index; anything unparsable means page zero.
fn fixture_page_index(cursor: Option<&str>) -> usize {
    cursor.and_then(|cursor| cursor.parse().ok()).unwrap_or(0)
}

/// The relevance question a fixture Top search page carries, and the post it
/// sits after: x-web serves the prompt as its own entry a few results down.
fn fixture_relevance(
    kind: &FeedKind,
    offset: usize,
    posts: usize,
) -> (Option<RelevancePrompt>, usize) {
    match kind {
        FeedKind::Search {
            product: SearchProduct::Top,
            ..
        } if offset == 0 && posts > 1 => (Some(fixtures::relevance_prompt()), 1),
        _ => (None, 0),
    }
}

/// One page of a fixture account timeline, shaped like the page it stands in
/// for: replies carry a parent, reposts name the reposter, media tab rows own
/// one photo each and the Likes tab is all liked posts.
/// x-web labels a community-feed post with the community it was written in;
/// the sample rows alternate two communities so the context line (and its Tab
/// stop) has offline data.
fn fixture_community(post: &mut Post, ix: usize) {
    let (name, id) = if ix.is_multiple_of(2) {
        ("Design Community", "2023250483880583549")
    } else {
        ("Rust Community", "2023250483880583550")
    };
    post.community = Some(String::from(name));
    post.community_id = Some(String::from(id));
}

#[expect(
    clippy::too_many_lines,
    reason = "one match arms every fixture feed shape; splitting it would scatter the row aids"
)]
fn fixture_posts_for(kind: &FeedKind, offset: usize, count: usize) -> Vec<Post> {
    let mut posts = fixture_posts(offset, count);
    for (ix, post) in posts.iter_mut().enumerate() {
        match kind {
            FeedKind::UserReplies(_) => post.replying_to = Some(String::from("XEng")),
            // A Quotes row is a post that quotes the one whose activity is
            // open, so its card carries that post the way x-web's list does.
            FeedKind::Quotes(id) => {
                let focal = fixtures::sample_posts()
                    .into_iter()
                    .find(|sample| &sample.id == id)
                    .or_else(|| fixtures::sample_posts().into_iter().next());
                if let Some(focal) = focal {
                    post.quoted = Some(Box::new(focal));
                }
            }
            FeedKind::UserReposts(_) => post.reposted_by = Some(post.author.clone()),
            FeedKind::UserMedia(_) => {
                // The tab opens on x-web's Videos filter, so most rows carry a
                // video; every third is a photo so the Photos view has data too.
                let seed = offset.saturating_add(ix);
                post.media = if ix % 3 == 2 {
                    vec![fixture_media(seed)]
                } else {
                    vec![fixture_video(seed)]
                };
            }
            FeedKind::Likes => post.liked = true,
            FeedKind::Communities => fixture_community(post, ix),
            // Rows on the saved-posts timeline are, by definition, bookmarked,
            // and a folder's timeline is the subset that lives in it.
            FeedKind::Bookmarks | FeedKind::BookmarkFolder(_) => post.bookmarked = true,
            // A Top/Latest search page mixes the row shapes x-web serves:
            // a media post, every fifth row sensitive (so the Content-warning
            // overlay has sample data), the second row a quote of another
            // result and the third a reply with its "Replying to" line.
            FeedKind::Search {
                product: SearchProduct::Top | SearchProduct::Latest,
                ..
            } => search_row_aids(post, ix),
            // The Media search tab shows photos, videos and multi-media posts,
            // so the grid's duration chip and stack badge have offline data.
            FeedKind::Search {
                product: SearchProduct::Media,
                ..
            } => {
                let seed = offset.saturating_add(ix);
                if offset == 0 && ix == 0 {
                    // The first cell is an anonymised GIF post, so the grid's
                    // "GIF" chip has offline data (x-web labels GIF tiles).
                    post.author = fixtures::sample_gif_author();
                    post.media = vec![fixture_gif(seed)];
                    post.sensitive = false;
                } else {
                    post.media = match ix % 3 {
                        1 => vec![fixture_video(seed), fixture_media(seed + 1)],
                        2 => vec![fixture_media(seed), fixture_media(seed + 1)],
                        _ => vec![fixture_media(seed)],
                    };
                    // One cell per page is flagged sensitive, so the hidden
                    // placeholder has offline data too.
                    post.sensitive = ix % 3 == 2;
                }
            }
            _ => {}
        }
    }
    // A folder's timeline keeps only the saved posts assigned to it.
    if let FeedKind::BookmarkFolder(id) = kind {
        let folder = fixtures::bookmark_folder_index(id);
        posts.retain(|post| {
            folder.is_some_and(|at| fixtures::bookmark_folder_of(&post.id) == Some(at))
        });
    }
    // x-web's replies timeline groups the answer with the post it answers in
    // one conversation module (a `profile-conversation-` entry): the parent
    // first, then the answer under the same rail. Offline the first two sample
    // posts stand in for that pair, so the profile's Replies tab draws the
    // module the parser builds from the payload.
    if matches!(kind, FeedKind::UserReplies(_)) && posts.len() >= 2 {
        // The parent is not itself a reply, and neither row prints
        // "Replying to": the rail carries the connection.
        posts[0].replying_to = None;
        posts[0].thread_index = 0;
        posts[0].thread_len = 2;
        posts[1].replying_to = None;
        posts[1].thread_index = 1;
        posts[1].thread_len = 2;
    }
    // The "Most liked" page is ordered by likes: offline the sample posts are
    // reordered the way the server would return them.
    if matches!(kind, FeedKind::UserMostLiked(_)) {
        posts.sort_by_key(|post| std::cmp::Reverse(post.metrics.likes));
    }
    // The first two rows of an account feed form a self-thread, so the profile
    // Posts tab has x-web's connected rows with their rail offline.
    if matches!(kind, FeedKind::User(_)) && posts.len() >= 2 {
        let author = posts[0].author.clone();
        let handle = author.screen_name.clone();
        for (index, post) in posts.iter_mut().take(2).enumerate() {
            post.author = author.clone();
            post.thread_index = index;
            post.thread_len = 2;
            post.self_thread = index == 1;
            if index == 1 {
                post.replying_to = Some(handle.clone());
            }
        }
    }
    posts
}

/// One sample video for the fixture media grid: a poster frame and a
/// duration, so the cell draws x-web's bottom-left time chip.
fn fixture_video(seed: usize) -> Media {
    Media {
        kind: MediaKind::Video,
        url: format!("https://picsum.photos/seed/xrsvideo{seed}/1280/720"),
        preview_url: Some(format!(
            "https://picsum.photos/seed/xrsvideo{seed}/1280/720"
        )),
        width: 1280,
        height: 720,
        duration_ms: Some(29_000),
        ..Media::default()
    }
}

/// One sample animated GIF for the fixture media grid: no duration, so the
/// cell draws x-web's "GIF" chip.
fn fixture_gif(seed: usize) -> Media {
    Media {
        kind: MediaKind::Gif,
        url: format!("https://picsum.photos/seed/xrsgif{seed}/480/270"),
        preview_url: Some(format!("https://picsum.photos/seed/xrsgif{seed}/480/270")),
        width: 480,
        height: 270,
        ..Media::default()
    }
}

/// One square sample photo for the fixture media grid.
fn fixture_media(seed: usize) -> Media {
    Media {
        kind: MediaKind::Photo,
        url: format!("https://picsum.photos/seed/xrsmedia{seed}/800/800"),
        width: 800,
        height: 800,
        ..Media::default()
    }
}

fn fixture_posts(offset: usize, count: usize) -> Vec<Post> {
    let samples = fixtures::sample_posts();
    if samples.is_empty() {
        return Vec::new();
    }
    let unique_media = crate::dev_aid::aid("XRS_FIXTURE_UNIQUE_MEDIA").is_some();
    (offset..offset.saturating_add(count))
        .filter_map(|n| {
            let sample = samples.get(n % samples.len())?;
            let mut post = sample.clone();
            post.id = format!("{}-{n}", sample.id);
            if unique_media {
                unique_media_urls(&mut post, n);
            }
            Some(post)
        })
        .collect()
}

/// Gives `post` its own image URLs, keyed by the row number.
///
/// The sample timeline repeats a handful of posts, so every row's media would
/// otherwise be the same URL and a decoded-image cache would never grow: this
/// `XRS_FIXTURE_UNIQUE_MEDIA` aid makes a memory run scroll past genuinely
/// distinct photos, which is the case the cache exists for.
fn unique_media_urls(post: &mut Post, seed: usize) {
    let (width, height) = unique_media_size();
    for media in &mut post.media {
        media.url = format!("https://picsum.photos/seed/xrsmem{seed}/{width}/{height}");
        media.width = width;
        media.height = height;
        if media.preview_url.is_some() {
            media.preview_url = Some(media.url.clone());
        }
    }
    if let Some(card) = post.card.as_mut()
        && card.image_url.is_some()
    {
        card.image_url = Some(format!("https://picsum.photos/seed/xrsmem{seed}/600/400"));
    }
}

/// The pixel size `XRS_FIXTURE_UNIQUE_MEDIA` serves, 1200x675 by default.
///
/// A memory run varies it to tell a per-image cost (decoded bytes scale with
/// this) apart from a fixed per-row one.
fn unique_media_size() -> (u32, u32) {
    let wide = crate::dev_aid::value("XRS_FIXTURE_MEDIA_EDGE")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|wide| *wide >= 16)
        .unwrap_or(1200);
    (wide, wide * 9 / 16)
}

/// One page of fixture accounts for a People search: the sample post authors,
/// cycling so the page is full.
fn fixture_users(offset: usize, count: usize) -> Vec<User> {
    let samples = fixtures::sample_users();
    if samples.is_empty() {
        return Vec::new();
    }
    (offset..offset.saturating_add(count))
        .filter_map(|n| samples.get(n % samples.len()).cloned())
        .collect()
}

/// The fixture lists for a Lists search. There are only a handful, so the
/// first page carries them once and later pages are empty rather than
/// repeating the same lists under new ids.
fn fixture_lists(offset: usize, count: usize) -> Vec<List> {
    let samples = fixtures::sample_search_lists();
    let start = offset.min(samples.len());
    samples.into_iter().skip(start).take(count).collect()
}
/// One page of fixture notifications: sample authors acting on sample posts,
/// cycling every kind so each row shape and tab has offline data.
pub(crate) fn fixture_notifications(offset: usize, count: usize) -> Vec<NotificationItem> {
    let samples = fixtures::sample_posts();
    if samples.is_empty() {
        return Vec::new();
    }
    (offset..offset.saturating_add(count))
        .filter_map(|n| {
            let sample = samples.get(n % samples.len())?;
            let kind = *FIXTURE_KINDS.get(n % FIXTURE_KINDS.len())?;
            if let Some((_, message)) = FIXTURE_SYSTEM_ROWS.iter().find(|(k, _)| *k == kind) {
                return Some(fixture_system_row(n, kind, message, sample));
            }
            let actor = sample.author.clone();
            let mut post = sample.clone();
            post.id = format!("{}-{n}", sample.id);
            post.social_context = Some(fetch::notification_context(kind, &actor));
            let others = fixture_others(&samples, &actor, kind);
            // A Space and a List add link to the Space and the List rather
            // than a post, so those rows carry no target post.
            let url = match kind {
                NotificationKind::Spaces => Some(String::from("https://x.com/i/spaces/1")),
                NotificationKind::ListAdded => Some(String::from("https://x.com/i/lists/1")),
                _ => None,
            };
            let post = match kind {
                NotificationKind::Follow
                | NotificationKind::Spaces
                | NotificationKind::ListAdded => None,
                NotificationKind::Reply => {
                    post.replying_to = Some(fixtures::me().screen_name);
                    Some(post)
                }
                _ => {
                    post.replying_to = None;
                    Some(post)
                }
            };
            Some(NotificationItem {
                id: format!("notif-{n}"),
                kind,
                actor,
                others,
                message: None,
                view: fixture_view(kind, n),
                post,
                url,
                created_at: sample.created_at.clone(),
                read: n % 2 == 0,
                // Fixture rows carry a synthetic position so the mark-read
                // path has a cursor to send.
                sort_index: Some(1_700_000_000_000 + i64::try_from(n).unwrap_or_default()),
            })
        })
        .collect()
}

/// One system row: no actor, no avatars and no target post, just the kind
/// glyph and X's sentence, exactly like the inbox's login / security /
/// Premium / new-posts rows.
fn fixture_system_row(
    n: usize,
    kind: NotificationKind,
    message: &str,
    sample: &Post,
) -> NotificationItem {
    NotificationItem {
        id: format!("notif-{n}"),
        kind,
        actor: User::default(),
        others: Vec::new(),
        message: Some(message.to_owned()),
        view: None,
        post: None,
        url: None,
        created_at: sample.created_at.clone(),
        read: n % 2 == 1,
        sort_index: Some(1_700_000_000_000 + i64::try_from(n).unwrap_or_default()),
    }
}

/// The "Liked" page a fixture multi-post like opens: the first like row of
/// each cycle carries the fixture endpoint, so the page is reachable offline
/// without a live multi-post like in the inbox.
fn fixture_view(kind: NotificationKind, n: usize) -> Option<NotificationView> {
    (kind == NotificationKind::Like && n.is_multiple_of(FIXTURE_KINDS.len())).then(|| {
        NotificationView {
            url: String::from("/2/notifications/view/fixture.json"),
            title: String::from("Liked"),
            subtitle: Some(String::from("by Sample Person")),
        }
    })
}

/// The other actors of a fixture aggregated row: two more sample authors,
/// except for kinds whose rows never aggregate.
fn fixture_others(samples: &[Post], actor: &User, kind: NotificationKind) -> Vec<User> {
    if matches!(
        kind,
        NotificationKind::Follow
            | NotificationKind::Reply
            | NotificationKind::Mention
            | NotificationKind::Spaces
            | NotificationKind::Milestone
            | NotificationKind::ListAdded
    ) {
        return Vec::new();
    }
    samples
        .iter()
        .map(|sample| sample.author.clone())
        .filter(|user| user.screen_name != actor.screen_name)
        .take(FIXTURE_OTHERS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        BookmarkStep, FIXTURE_OTHERS, FIXTURE_PAGE_SIZE, FIXTURE_PAGES, Feed, FeedKind,
        bookmark_step, drop_post, fixture_page, fixture_page_index, merge_notifications,
        merge_posts, unseen_posts,
    };
    use crate::data::{NotificationItem, NotificationKind, Post, TimelinePage, fixtures};

    fn page(ids: &[&str], cursor: Option<&str>) -> TimelinePage {
        TimelinePage {
            posts: ids
                .iter()
                .map(|id| Post {
                    id: (*id).to_owned(),
                    ..Post::default()
                })
                .collect(),
            cursor_bottom: cursor.map(str::to_owned),
            ..TimelinePage::default()
        }
    }

    fn notification_item(id: &str) -> NotificationItem {
        NotificationItem {
            id: id.to_owned(),
            ..NotificationItem::default()
        }
    }

    fn home() -> Feed {
        Feed::new(FeedKind::Home { latest: false })
    }

    /// A two-post conversation module, both posts numbered inside the run.
    fn thread_run(prompt: Option<&str>) -> Vec<Post> {
        let mut posts = vec![
            Post {
                id: String::from("m0"),
                thread_index: 0,
                thread_len: 2,
                ..Post::default()
            },
            Post {
                id: String::from("m1"),
                thread_index: 1,
                thread_len: 2,
                thread_more: prompt.map(str::to_owned),
                thread_cursor: prompt.map(|_| String::from("cursor-1")),
                ..Post::default()
            },
        ];
        posts.push(Post {
            id: String::from("after"),
            ..Post::default()
        });
        posts
    }

    #[test]
    fn a_list_followers_page_is_accounts_not_posts() {
        // The Android client pages a list's followers through
        // ListSubscribersTimelineQuery, which answers with account entries;
        // offline the page holds sample accounts and no posts.
        let kind = FeedKind::ListSubscribers(String::from("list-design"));
        assert_eq!(kind.label(), "list subscribers");
        let page = fixture_page(&kind, 0);
        assert!(page.posts.is_empty());
        assert!(!page.users.is_empty());
    }
    #[test]
    fn a_folder_page_keeps_only_its_own_saved_posts() {
        // "Long reads" is the second folder; its page holds only the saved
        // rows assigned to it, and every row is bookmarked.
        let page = fixture_page(
            &FeedKind::BookmarkFolder(String::from("bookmark-folder-reading")),
            0,
        );
        assert!(!page.posts.is_empty());
        for post in &page.posts {
            assert!(post.bookmarked);
            assert_eq!(fixtures::bookmark_folder_of(&post.id), Some(1));
        }
        // A bookmark toggle on a folder page drops the row like the All
        // Bookmarks page does.
        let posts = page.posts.clone();
        let first = posts[0].id.clone();
        assert_eq!(
            bookmark_step(
                &FeedKind::BookmarkFolder(String::from("bookmark-folder-reading")),
                &posts,
                &first,
                Some(false),
            ),
            BookmarkStep::Removed,
        );
    }
    #[test]
    fn search_timelines_carry_a_sensitive_media_post() {
        let posts = super::fixture_posts_for(
            &FeedKind::Search {
                product: super::SearchProduct::Top,
                query: String::from("rust"),
            },
            0,
            FIXTURE_PAGE_SIZE,
        );
        assert!(
            posts
                .iter()
                .any(|post| post.sensitive && !post.media.is_empty()),
            "one Top row shows the sensitive overlay offline"
        );
    }

    #[test]
    fn a_conversation_page_lands_right_after_the_module() {
        let mut posts = thread_run(Some("Show more replies"));
        let added = super::splice_thread(
            &mut posts,
            "m1",
            page(&["m1", "m2", "m3"], Some("cursor-2")).posts,
            Some(String::from("cursor-2")),
        );
        assert_eq!(added, 2, "the echoed post is not added twice");
        let ids: Vec<&str> = posts.iter().map(|post| post.id.as_str()).collect();
        assert_eq!(ids, ["m0", "m1", "m2", "m3", "after"]);
        assert_eq!(
            (posts[3].thread_index, posts[3].thread_len),
            (3, 4),
            "the rail keeps numbering through the new posts"
        );
        assert!(posts[0].thread_continues_below());
        assert_eq!(posts[1].thread_prompt(), None, "the run grew past it");
        assert_eq!(
            posts[3].thread_prompt(),
            Some("Show more replies"),
            "the prompt moves to the new end of the run"
        );
        assert_eq!(posts[3].thread_cursor.as_deref(), Some("cursor-2"));
    }

    #[test]
    fn a_final_conversation_page_leaves_no_prompt_behind() {
        let mut posts = thread_run(Some("Show more replies"));
        let added = super::splice_thread(&mut posts, "m1", page(&["m1", "m2"], None).posts, None);
        assert_eq!(added, 1);
        assert_eq!(posts[2].thread_prompt(), None);
        assert_eq!(posts[2].thread_len, 3);
    }

    #[test]
    fn a_conversation_page_for_a_missing_post_changes_nothing() {
        let mut posts = thread_run(None);
        let before = posts.len();
        let added = super::splice_thread(&mut posts, "gone", page(&["x"], None).posts, None);
        assert_eq!(added, 0);
        assert_eq!(posts.len(), before);
    }
    #[test]
    fn responses_from_an_older_generation_are_dropped() {
        let mut feed = home();
        let first = feed.begin_refresh();
        assert!(feed.apply_page(first, page(&["a"], Some("c1")), true));

        // A second refresh starts; the first answer arriving late must not win.
        let second = feed.begin_refresh();
        assert!(!feed.apply_page(first, page(&["stale"], None), true));
        assert_eq!(feed.posts().len(), 1);
        assert_eq!(feed.posts()[0].id, "a");
        assert!(feed.is_loading());

        assert!(feed.apply_page(second, page(&["b"], None), true));
        assert_eq!(feed.posts()[0].id, "b");
        assert!(!feed.is_loading());
        assert!(feed.error().is_none());
    }

    #[test]
    fn unseen_posts_dedupe_against_the_timeline_and_themselves() {
        let existing = [Post {
            id: String::from("a"),
            ..Post::default()
        }];
        let fetched = [
            Post {
                id: String::from("b"),
                ..Post::default()
            },
            Post {
                id: String::from("a"),
                ..Post::default()
            },
            Post {
                id: String::from("b"),
                ..Post::default()
            },
            Post {
                id: String::from("c"),
                ..Post::default()
            },
        ];
        let fresh = unseen_posts(&existing, &fetched);
        assert_eq!(
            fresh
                .iter()
                .map(|post| post.id.as_str())
                .collect::<Vec<_>>(),
            ["b", "c"],
            "a is already shown and b only once"
        );
    }

    #[test]
    fn stale_errors_do_not_replace_a_fresher_page() {
        let mut feed = home();
        let first = feed.begin_refresh();
        let second = feed.begin_refresh();
        assert!(feed.apply_page(second, page(&["a"], Some("c1")), true));
        assert!(!feed.fail(first, "old failure".to_owned()));
        assert!(feed.error().is_none());
        assert!(feed.fail(second, "network down".to_owned()));
        assert_eq!(feed.error(), Some("network down"));
    }

    #[test]
    fn load_more_needs_a_cursor_and_no_running_load() {
        let mut feed = home();
        assert!(feed.begin_more().is_none(), "nothing loaded yet");

        let request = feed.begin_refresh();
        assert!(feed.apply_page(request, page(&["a"], Some("c1")), true));
        assert_eq!(feed.begin_more(), Some(feed.generation()));

        // A second request while one is in flight is refused.
        assert!(feed.begin_more().is_none());
        let request = feed.generation();
        assert!(feed.apply_page(request, page(&["b"], None), false));
        assert!(feed.begin_more().is_none(), "the feed is complete now");
        assert!(!feed.has_more());
        assert_eq!(feed.posts().len(), 2);
    }

    #[test]
    fn a_fixture_walk_merges_each_page_once_and_advances_the_cursor() {
        let kind = FeedKind::Search {
            product: super::SearchProduct::Top,
            query: String::from("rust"),
        };
        let mut posts: Vec<Post> = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        // The walk mirrors load_more: merge the page the cursor names, then
        // follow its cursor. Merging the page a second time (a stale answer)
        // must add nothing.
        let mut index = Some(0);
        while let Some(ix) = index {
            let page = fixture_page(&kind, ix);
            merge_posts(&mut posts, page.posts.clone());
            merge_posts(&mut posts, page.posts);
            pages += 1;
            cursor = page.cursor_bottom.clone();
            index = cursor.as_deref().map(|c| fixture_page_index(Some(c)));
            assert!(pages <= FIXTURE_PAGES + 1, "the cursor must reach the end");
        }
        assert_eq!(cursor, None, "the last page carries no cursor");
        assert_eq!(pages, FIXTURE_PAGES);
        assert_eq!(
            posts.len(),
            FIXTURE_PAGES * FIXTURE_PAGE_SIZE,
            "every row arrives exactly once"
        );
        let mut ids: Vec<&str> = posts.iter().map(|post| post.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), posts.len(), "no duplicate rows");
    }

    #[test]
    fn people_pages_merge_without_repeating_an_account() {
        let kind = FeedKind::Search {
            product: super::SearchProduct::People,
            query: String::from("rust"),
        };
        let mut users = Vec::new();
        for index in 0..FIXTURE_PAGES {
            let page = fixture_page(&kind, index);
            super::merge_users(&mut users, page.users);
        }
        let mut handles: Vec<String> = users
            .iter()
            .map(|user| user.screen_name.to_ascii_lowercase())
            .collect();
        let total = handles.len();
        handles.sort_unstable();
        handles.dedup();
        assert_eq!(handles.len(), total, "a repeated handle is dropped");
        assert!(!users.is_empty(), "the walk still shows accounts");
    }

    #[test]
    fn a_failed_next_page_keeps_its_cursor_for_the_retry() {
        let mut feed = home();
        let request = feed.begin_refresh();
        assert!(feed.apply_page(request, page(&["a"], Some("c1")), true));
        let more = feed.begin_more().expect("a next page can start");
        assert!(feed.fail(more, String::from("boom")));
        assert!(feed.error().is_some());
        assert_eq!(feed.posts().len(), 1, "the rows already shown stay");
        assert!(feed.has_more(), "the cursor is kept for the retry");
        // The retry starts the same page again: same generation, same cursor
        // (the feed only advances it when a page lands).
        let retry = feed.begin_more().expect("the retry can start");
        assert_eq!(retry, feed.generation());
        assert!(feed.apply_page(retry, page(&["b"], None), false));
        assert_eq!(feed.posts().len(), 2);
        assert!(feed.error().is_none(), "a landed page clears the error");
    }

    #[test]
    fn merging_pages_skips_posts_already_shown() {
        let mut posts = vec![Post {
            id: "a".to_owned(),
            ..Post::default()
        }];
        merge_posts(&mut posts, page(&["a", "b"], None).posts);
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[1].id, "b");
    }

    #[test]
    fn fixture_pages_repeat_samples_with_unique_ids() {
        let kind = FeedKind::Home { latest: false };
        let first = fixture_page(&kind, 0);
        assert_eq!(first.posts.len(), FIXTURE_PAGE_SIZE);
        assert_eq!(first.cursor_bottom.as_deref(), Some("1"));

        let mut ids: Vec<String> = Vec::new();
        for index in 0..FIXTURE_PAGES {
            let page = fixture_page(&kind, index);
            ids.extend(page.posts.iter().map(|post| post.id.clone()));
        }
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "fixture ids must be unique");
        assert_eq!(ids.len(), FIXTURE_PAGES * FIXTURE_PAGE_SIZE);

        let last = fixture_page(&kind, FIXTURE_PAGES - 1);
        assert_eq!(last.cursor_bottom, None, "the last page ends the feed");
    }

    #[test]
    fn freshly_published_posts_go_first_without_duplicates() {
        let mut feed = home();
        let request = feed.begin_refresh();
        assert!(feed.apply_page(request, page(&["a", "b"], None), true));

        feed.front_insert(Post {
            id: "new".to_owned(),
            ..Post::default()
        });
        feed.front_insert(Post {
            id: "a".to_owned(),
            ..Post::default()
        });

        let ids: Vec<&str> = feed.posts().iter().map(|post| post.id.as_str()).collect();
        assert_eq!(ids, ["a", "new", "b"]);
    }

    #[test]
    fn merging_notification_pages_skips_items_already_shown() {
        let mut items = vec![notification_item("a")];
        merge_notifications(
            &mut items,
            vec![notification_item("a"), notification_item("b")],
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].id, "b");
    }

    #[test]
    fn fixture_notifications_carry_social_context() {
        let page = fixture_page(&FeedKind::Notifications, 0);
        assert!(page.posts.iter().all(|post| post.social_context.is_some()));
    }

    #[test]
    fn fixture_notifications_cover_every_row_shape() {
        let page = fixture_page(&FeedKind::Notifications, 0);
        assert_eq!(page.notifications.len(), FIXTURE_PAGE_SIZE);
        let postable = page
            .notifications
            .iter()
            .filter(|item| item.post.is_some())
            .count();
        assert_eq!(page.posts.len(), postable);
        assert!(
            page.notifications
                .iter()
                .any(|item| item.kind == NotificationKind::Mention)
        );
        assert!(
            page.notifications
                .iter()
                .any(|item| item.kind == NotificationKind::Reply)
        );
        assert!(
            page.notifications
                .iter()
                .any(|item| item.others.len() == FIXTURE_OTHERS)
        );

        let mut ids: Vec<&str> = page
            .notifications
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), page.notifications.len());
    }

    #[test]
    fn the_most_liked_page_orders_the_sample_posts_by_likes() {
        let latest = fixture_page(&FeedKind::User("1".to_owned()), 0);
        let liked = fixture_page(&FeedKind::UserMostLiked("1".to_owned()), 0);
        // The same page of posts, ordered by likes instead of the timeline.
        assert_eq!(liked.posts.len(), latest.posts.len());
        let likes: Vec<i64> = liked.posts.iter().map(|post| post.metrics.likes).collect();
        let mut sorted = likes.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(likes, sorted);
        assert_eq!(
            FeedKind::UserMostLiked("1".to_owned()).label(),
            "user most liked"
        );
    }

    #[test]
    fn fixture_account_timelines_carry_the_page_shape_they_stand_in_for() {
        let replies = fixture_page(&FeedKind::UserReplies("1".to_owned()), 0);
        // The first two rows are x-web's conversation module: the answered
        // post, then the answer under the rail, neither naming "Replying to".
        assert!(replies.posts[0].thread_continues_below());
        assert!(replies.posts[1].thread_continues_above());
        assert!(replies.posts[0].replying_to.is_none());
        assert!(replies.posts[1].replying_to.is_none());
        assert_eq!(replies.posts[1].thread_len, 2);
        // The rows after the module are ordinary replies.
        assert!(
            replies
                .posts
                .iter()
                .skip(2)
                .all(|post| post.replying_to.is_some())
        );

        let reposts = fixture_page(&FeedKind::UserReposts("1".to_owned()), 0);
        assert!(reposts.posts.iter().all(|post| post.reposted_by.is_some()));

        let media = fixture_page(&FeedKind::UserMedia("1".to_owned()), 0);
        assert!(media.posts.iter().all(|post| !post.media.is_empty()));
        // The tab's default Videos filter has rows: two of every three carry a
        // video, and the third a square photo.
        let videos = media
            .posts
            .iter()
            .filter(|post| {
                post.media
                    .iter()
                    .any(|media| media.kind != crate::data::models::MediaKind::Photo)
            })
            .count();
        assert!(videos >= 2, "{videos} videos in the fixture media page");

        let likes = fixture_page(&FeedKind::Likes, 0);
        assert!(likes.posts.iter().all(|post| post.liked));

        // The plain posts tab gets the samples unshaped: the first sample's
        // only media is the autoplay fixture video and it has no reply target.
        let posts = fixture_page(&FeedKind::User("1".to_owned()), 0);
        let first = posts.posts.first().expect("a sample post");
        assert_eq!(first.media.len(), 1);
        assert_eq!(first.media[0].kind, crate::data::MediaKind::Video);
        assert!(first.replying_to.is_none());
    }

    #[test]
    fn fixture_media_seeds_stay_unique_across_pages() {
        let first = fixture_page(&FeedKind::UserMedia("1".to_owned()), 0);
        let second = fixture_page(&FeedKind::UserMedia("1".to_owned()), 1);
        let url = |page: &TimelinePage| {
            page.posts
                .first()
                .and_then(|post| post.media.first())
                .map(|media| media.url.clone())
                .unwrap_or_default()
        };
        assert_ne!(url(&first), url(&second));
    }

    #[test]
    fn fixture_cursors_round_trip_to_page_indices() {
        assert_eq!(fixture_page_index(Some("2")), 2);
        assert_eq!(fixture_page_index(Some("junk")), 0);
        assert_eq!(fixture_page_index(None), 0);
    }

    #[test]
    fn an_unbookmarked_post_leaves_the_page_without_a_reload() {
        let mut posts = page(&["a", "b", "c"], None).posts;
        assert!(drop_post(&mut posts, "b"));
        assert_eq!(
            posts
                .iter()
                .map(|post| post.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "c"],
            "the row is gone and the others keep their order"
        );
        assert!(!drop_post(&mut posts, "b"), "a second drop finds nothing");
    }

    #[test]
    fn a_bookmark_toggle_steps_the_saved_posts_page() {
        let posts = page(&["a", "b"], None).posts;
        let saved = FeedKind::Bookmarks;
        assert_eq!(
            bookmark_step(&saved, &posts, "a", Some(false)),
            BookmarkStep::Removed,
            "an unsaved row leaves the page"
        );
        assert_eq!(
            bookmark_step(&saved, &posts, "gone", Some(false)),
            BookmarkStep::Nothing,
            "a row the page does not hold has nothing to drop"
        );
        assert_eq!(
            bookmark_step(&saved, &posts, "fresh", Some(true)),
            BookmarkStep::Reload,
            "a post saved elsewhere is read back into the page"
        );
        assert_eq!(
            bookmark_step(&saved, &posts, "a", Some(true)),
            BookmarkStep::Nothing,
            "a row already listed needs no read"
        );
        assert_eq!(
            bookmark_step(&FeedKind::Likes, &posts, "a", Some(false)),
            BookmarkStep::Nothing,
            "other timelines ignore the toggle"
        );
        assert_eq!(
            bookmark_step(&saved, &posts, "a", None),
            BookmarkStep::Nothing
        );
    }
}
