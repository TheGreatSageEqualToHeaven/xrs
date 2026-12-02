//! The single source of truth for post engagement state.
//!
//! Feeds, pages and the detail view each keep their own copy of a post, so a
//! like applied on one page used to leave every other copy stale. The store
//! holds one override record per post id instead: a mutation records the
//! engaged flag it is about to send plus the matching count change, every
//! render applies the record to the copy it is about to draw, and a failed
//! outcome restores the record that was in place before.
//!
//! Records are kept after X confirms a change, so re-fetching a timeline does
//! not visibly flip an engagement the user already made.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use gpui::{App, Global};
use log::debug;
use parking_lot::Mutex;

use super::{MutationAction, MutationOutcome};
use crate::data::Post;

/// Optimistic steps kept per post and action so a late failure can restore the
/// exact earlier state. Only rapid repeated taps on one post exceed this.
const MAX_HISTORY: usize = 8;

/// Engagement state known locally beyond what a fetched post says.
///
/// A `None` flag means "use whatever the post itself carries"; counts are
/// deltas applied on top of the post's own metrics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Engagement {
    liked: Option<bool>,
    reposted: Option<bool>,
    bookmarked: Option<bool>,
    likes_delta: i64,
    reposts_delta: i64,
    bookmarks_delta: i64,
    /// The poll choice this account voted for optimistically.
    vote: Option<usize>,
}

impl Engagement {
    /// Whether nothing was recorded for the post.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The engaged flag for action, when a mutation set one.
    pub fn flag(&self, action: MutationAction) -> Option<bool> {
        match action {
            MutationAction::Like => self.liked,
            MutationAction::Repost => self.reposted,
            MutationAction::Bookmark => self.bookmarked,
            MutationAction::CreatePost | MutationAction::Delete => None,
        }
    }

    /// Records a toggle to `on`, moving the matching count by one.
    fn toggle(&mut self, action: MutationAction, on: bool) {
        let step = if on { 1 } else { -1 };
        match action {
            MutationAction::Like => {
                self.liked = Some(on);
                self.likes_delta += step;
            }
            MutationAction::Repost => {
                self.reposted = Some(on);
                self.reposts_delta += step;
            }
            MutationAction::Bookmark => {
                self.bookmarked = Some(on);
                self.bookmarks_delta += step;
            }
            MutationAction::CreatePost | MutationAction::Delete => {}
        }
    }

    /// Drops what action records, once a fetched post agrees with it.
    fn forget(&mut self, action: MutationAction) {
        match action {
            MutationAction::Like => {
                self.liked = None;
                self.likes_delta = 0;
            }
            MutationAction::Repost => {
                self.reposted = None;
                self.reposts_delta = 0;
            }
            MutationAction::Bookmark => {
                self.bookmarked = None;
                self.bookmarks_delta = 0;
            }
            MutationAction::CreatePost | MutationAction::Delete => {}
        }
    }

    /// Applies the overrides onto a copy of a post for rendering.
    pub fn apply(&self, post: &mut Post) {
        if let Some(on) = self.liked {
            post.liked = on;
        }
        if let Some(on) = self.reposted {
            post.reposted = on;
        }
        if let Some(on) = self.bookmarked {
            post.bookmarked = on;
        }
        if let Some(choice) = self.vote
            && let Some(poll) = post.poll.as_mut()
        {
            poll.selected = Some(choice);
            if let Some(counted) = poll.choices.get_mut(choice) {
                counted.count += 1;
            }
            poll.votes += 1;
        }
        post.metrics.likes = counted(post.metrics.likes, self.likes_delta);
        post.metrics.reposts = counted(post.metrics.reposts, self.reposts_delta);
        post.metrics.bookmarks = counted(post.metrics.bookmarks, self.bookmarks_delta);
    }
}

/// Records an optimistic poll vote in the app-global store.
pub fn vote(cx: &mut App, id: &str, choice: usize) -> bool {
    store(cx).is_some_and(|store| store.vote(id, choice))
}

/// Forgets an optimistic poll vote after a failure.
pub fn revert_vote(cx: &mut App, id: &str) -> bool {
    store(cx).is_some_and(|store| store.revert_vote(id))
}

/// The app-global engagement store; installed by `service::init`.
pub struct PostStore {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    records: HashMap<String, Engagement>,
    versions: HashMap<String, Post>,
    /// Records from before each optimistic step, per post and action.
    history: HashMap<(String, MutationAction), Vec<Engagement>>,
    /// Posts whose long body a reader expanded inside its row.
    expanded: HashSet<String>,
    /// Posts a reader is reading in translation instead of the original.
    translated: HashSet<String>,
    /// Posts the viewer deleted: every feed drops them and never re-adds them.
    deleted: HashSet<String>,
    /// Posts hidden with "Not interested" for this session.
    hidden: HashSet<String>,
    /// Pins applied this session, overriding the fetched `is_pinned`.
    pinned: HashMap<String, bool>,
    /// What the pointer is holding down, if anything.
    press: Press,
}

/// The row or action pill the pointer is currently pressing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Press {
    post: Option<String>,
    action: Option<&'static str>,
}

impl Global for PostStore {}

/// Drops every record: another account sees other likes, reposts, bookmarks,
/// hidden and deleted posts.
pub fn clear_session(cx: &App) {
    if let Some(store) = cx.try_global::<PostStore>() {
        *store.inner.lock() = Inner::default();
    }
}

impl PostStore {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
        }
    }

    /// The override record for a post; the default record when none exists.
    fn record(&self, id: &str) -> Engagement {
        self.inner
            .lock()
            .records
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    /// Whether post shows action engaged, overrides included.
    pub fn engaged(&self, post: &Post, action: MutationAction) -> bool {
        self.record(&post.id)
            .flag(action)
            .unwrap_or_else(|| engaged_flag(post, action))
    }

    /// Whether the reader expanded post's long body inside its row.
    pub fn is_expanded(&self, id: &str) -> bool {
        self.inner.lock().expanded.contains(id)
    }

    /// Flips a long post's inline expansion; returns the new state.
    pub fn toggle_expansion(&self, id: &str) -> bool {
        let mut inner = self.inner.lock();
        if inner.expanded.remove(id) {
            return false;
        }
        inner.expanded.insert(id.to_owned());
        true
    }

    /// Records that the viewer deleted post; every feed drops the row.
    pub fn tombstone(&self, id: &str) {
        self.inner.lock().deleted.insert(id.to_owned());
    }

    /// Hides post with "Not interested" for this session.
    pub fn hide(&self, id: &str) {
        self.inner.lock().hidden.insert(id.to_owned());
    }

    /// Whether post was hidden with "Not interested".
    pub fn is_hidden(&self, id: &str) -> bool {
        self.inner.lock().hidden.contains(id)
    }

    /// Brings a hidden post back after x-web's Undo.
    pub fn unhide(&self, id: &str) {
        self.inner.lock().hidden.remove(id);
    }

    /// Whether post was deleted by the viewer in this session.
    pub fn is_deleted(&self, id: &str) -> bool {
        let inner = self.inner.lock();
        inner.deleted.contains(id)
            || inner
                .versions
                .get(id)
                .is_some_and(|post| inner.deleted.contains(&post.id))
    }

    /// Drops a pin override, so the row falls back to the fetched payload.
    pub fn clear_pinned(&self, id: &str) {
        self.inner.lock().pinned.remove(id);
    }

    /// Records a pin state for post, so its menu and row flip at once.
    pub fn set_pinned(&self, id: &str, on: bool) {
        self.inner.lock().pinned.insert(id.to_owned(), on);
    }

    /// Whether the reader is looking at post's translation.
    pub fn is_translated(&self, id: &str) -> bool {
        self.inner.lock().translated.contains(id)
    }

    /// Flips a post's translated view; returns the new state.
    pub fn toggle_translation(&self, id: &str) -> bool {
        let mut inner = self.inner.lock();
        if inner.translated.remove(id) {
            return false;
        }
        inner.translated.insert(id.to_owned());
        true
    }

    /// What the pointer is pressing, when it is this post.
    ///
    /// The outer option says "this post", the inner one "which pill" (`None`
    /// for the row itself).
    #[expect(
        clippy::option_option,
        reason = "the pair distinguishes this post's row from one of its pills"
    )]
    fn press_of(&self, id: &str) -> Option<Option<&'static str>> {
        let press = &self.inner.lock().press;
        (press.post.as_deref() == Some(id)).then_some(press.action)
    }

    /// Records that the pointer went down on a post (or on one of its action
    /// pills); returns whether the drawn state changed.
    pub fn press(&self, id: &str, action: Option<&'static str>) -> bool {
        let mut inner = self.inner.lock();
        let same_post = inner.press.post.as_deref() == Some(id);
        // A pill's press outranks the row's: the row's listener also fires for
        // a press that started on the pill, and must not flatten it back.
        if action.is_none() && same_post {
            return false;
        }
        let next = Press {
            post: Some(id.to_owned()),
            action,
        };
        if inner.press == next {
            return false;
        }
        inner.press = next;
        true
    }

    /// Clears the press, whatever it was on.
    pub fn release(&self) -> bool {
        let mut inner = self.inner.lock();
        if inner.press.post.is_none() {
            return false;
        }
        inner.press = Press::default();
        true
    }

    /// Records a poll vote before it is sent; returns whether it changed.
    ///
    /// A second vote on the same post is ignored, the way the reducer ignores
    /// a choice the card already shows.
    pub fn vote(&self, id: &str, choice: usize) -> bool {
        let mut inner = self.inner.lock();
        let current = inner.records.get(id).cloned().unwrap_or_default();
        if current.vote.is_some() {
            return false;
        }
        let mut next = current;
        next.vote = Some(choice);
        inner.records.insert(id.to_owned(), next);
        true
    }

    /// Forgets an optimistic vote after a failed send.
    pub fn revert_vote(&self, id: &str) -> bool {
        let mut inner = self.inner.lock();
        let Some(record) = inner.records.get_mut(id) else {
            return false;
        };
        let had = record.vote.take().is_some();
        if record.is_empty() {
            inner.records.remove(id);
        }
        had
    }

    /// A copy of post with the overrides applied, inline expansion and press
    /// included; borrowed when nothing applies.
    pub fn render<'a>(&self, post: &'a Post) -> Cow<'a, Post> {
        let version = self.inner.lock().versions.get(&post.id).cloned();
        let shown = version.map(|mut latest| {
            latest.thread_index = post.thread_index;
            latest.thread_len = post.thread_len;
            latest.thread_more.clone_from(&post.thread_more);
            latest.thread_cursor.clone_from(&post.thread_cursor);
            latest.self_thread = post.self_thread;
            latest.reposted_by.clone_from(&post.reposted_by);
            latest.is_pinned |= post.is_pinned;
            latest
        });
        let mut result = shown.map_or(Cow::Borrowed(post), Cow::Owned);
        let post = result.as_ref();
        let record = self.record(&post.id);
        let expanded = self.is_expanded(&post.id);
        let translated = self.is_translated(&post.id);
        let pinned = self.inner.lock().pinned.get(&post.id).copied();
        let press = self.press_of(&post.id);
        if record.is_empty() && !expanded && !translated && pinned.is_none() && press.is_none() {
            return result;
        }
        let copy = result.to_mut();
        record.apply(copy);
        copy.expanded = expanded;
        copy.translated = translated;
        if let Some(pinned) = pinned {
            copy.is_pinned = pinned;
        }
        copy.pressed = press.is_some();
        copy.pressed_action = press.flatten().map(str::to_owned);
        result
    }

    /// Records the toggle to `on` that is about to be sent; returns whether the
    /// record changed. A toggle the record already shows is ignored, so two
    /// views dispatching the same like cannot count it twice.
    fn optimistic(&self, id: &str, action: MutationAction, on: bool) -> bool {
        if !action.is_engagement() {
            return false;
        }
        let mut inner = self.inner.lock();
        let current = inner.records.get(id).cloned().unwrap_or_default();
        if current.flag(action) == Some(on) {
            return false;
        }
        let mut next = current.clone();
        next.toggle(action, on);
        {
            let stack = inner.history.entry((id.to_owned(), action)).or_default();
            if stack.len() >= MAX_HISTORY {
                stack.remove(0);
            }
            stack.push(current);
        }
        inner.records.insert(id.to_owned(), next);
        true
    }

    /// Applies a finished mutation: a success keeps the optimistic record, a
    /// failure restores the record from before it. Returns whether the
    /// rendered state changed.
    fn replace_version(&self, previous_id: &str, latest: Post) {
        let mut inner = self.inner.lock();
        for current in inner
            .versions
            .values_mut()
            .filter(|post| post.id == previous_id)
        {
            *current = latest.clone();
        }
        inner.versions.insert(previous_id.to_owned(), latest);
    }

    fn settle(&self, id: &str, action: MutationAction, applied: bool) -> bool {
        let mut inner = self.inner.lock();
        let key = (id.to_owned(), action);
        let Some(mut stack) = inner.history.remove(&key) else {
            return false;
        };
        let prior = stack.pop();
        if !stack.is_empty() {
            inner.history.insert(key, stack);
        }
        if applied {
            // The optimistic record is now the confirmed state.
            return false;
        }
        let Some(prior) = prior else {
            return false;
        };
        if prior.is_empty() {
            inner.records.remove(id);
        } else {
            inner.records.insert(id.to_owned(), prior);
        }
        true
    }

    /// Drops the overrides a fetched page already agrees with: when the server
    /// reports the engagement this record holds, its flags and counts are the
    /// truth, so the record (and its count delta) would only double apply.
    ///
    /// An action with an optimistic step in flight is left alone, because its
    /// rollback needs the record it is about to restore.
    fn reconcile(&self, posts: &[Post]) -> bool {
        let mut inner = self.inner.lock();
        let mut changed = false;
        for post in posts {
            let Some(record) = inner.records.get(&post.id).cloned() else {
                continue;
            };
            let mut next = record;
            for (action, fetched) in [
                (MutationAction::Like, post.liked),
                (MutationAction::Repost, post.reposted),
                (MutationAction::Bookmark, post.bookmarked),
            ] {
                if next.flag(action) != Some(fetched) {
                    continue;
                }
                if inner.history.contains_key(&(post.id.clone(), action)) {
                    continue;
                }
                next.forget(action);
                changed = true;
            }
            if next.is_empty() {
                inner.records.remove(&post.id);
            } else {
                inner.records.insert(post.id.clone(), next);
            }
        }
        changed
    }

    /// Forgets every record; the session changed, so none of them apply.
    fn clear(&self) {
        let mut inner = self.inner.lock();
        inner.records.clear();
        inner.versions.clear();
        inner.history.clear();
        inner.expanded.clear();
        inner.press = Press::default();
    }
}

/// Installs the store; called once from `service::init`.
pub(super) fn install(cx: &mut App) {
    cx.set_global(PostStore::new());
}

/// The store, if the service is initialised.
pub fn store(cx: &App) -> Option<&PostStore> {
    cx.try_global::<PostStore>()
}

/// A copy of post with the engagement overrides and inline expansion applied,
/// for rendering.
pub fn render<'a>(post: &'a Post, cx: &App) -> Cow<'a, Post> {
    store(cx).map_or(Cow::Borrowed(post), |store| store.render(post))
}

/// Replaces previous versions without adding or moving a timeline row.
pub(crate) fn replace_published(previous_id: &str, mut latest: Post, cx: &mut App) {
    if let Some(store) = store(cx) {
        latest.edited = true;
        latest.stale_edit = false;
        latest.latest_version = Some(latest.id.clone());
        store.replace_version(previous_id, latest);
        cx.refresh_windows();
    }
}

/// Resolves a route already displaying an earlier version.
pub(crate) fn current_version(id: &str, cx: &App) -> String {
    store(cx)
        .and_then(|store| {
            store
                .inner
                .lock()
                .versions
                .get(id)
                .map(|post| post.id.clone())
        })
        .unwrap_or_else(|| id.to_owned())
}

/// Records a press on a post or one of its action pills.
pub fn press(post_id: &str, action: Option<&'static str>, cx: &App) {
    if let Some(store) = store(cx) {
        store.press(post_id, action);
    }
}

/// Clears the press.
pub fn release(cx: &App) {
    if let Some(store) = store(cx) {
        store.release();
    }
}

/// Records that the viewer deleted a post; feeds drop the row.
pub fn tombstone(id: &str, cx: &App) {
    if let Some(store) = store(cx) {
        store.tombstone(id);
    }
}

/// Hides a post the reader marked "Not interested".
pub fn hide(id: &str, cx: &App) {
    if let Some(store) = store(cx) {
        store.hide(id);
    }
}

/// Whether post was hidden with "Not interested" this session.
pub fn is_hidden(id: &str, cx: &App) -> bool {
    store(cx).is_some_and(|store| store.is_hidden(id))
}

/// Brings a hidden post back after x-web's Undo.
pub fn unhide(id: &str, cx: &App) {
    if let Some(store) = store(cx) {
        store.unhide(id);
    }
}

/// Whether post was deleted by the viewer in this session.
pub fn is_deleted(id: &str, cx: &App) -> bool {
    store(cx).is_some_and(|store| store.is_deleted(id))
}

/// Drops a pin override after a refused change, so the row shows the
/// server's own pinned state instead of the attempt.
pub fn clear_pinned(id: &str, cx: &App) {
    if let Some(store) = store(cx) {
        store.clear_pinned(id);
    }
}

/// Records a pin state, so the row's menu flips without a refetch.
pub fn set_pinned(id: &str, on: bool, cx: &App) {
    if let Some(store) = store(cx) {
        store.set_pinned(id, on);
    }
}

/// Flips a post's translated view; rows redraw from `render`.
pub fn toggle_translation(id: &str, cx: &App) {
    log::debug!("translation toggled for post {id}");
    if let Some(store) = store(cx) {
        store.toggle_translation(id);
    }
}

/// Flips a long post's inline expansion; rows redraw from `render`.
pub fn toggle_expansion(id: &str, cx: &App) {
    log::debug!("inline expansion toggled for post {id}");
    if let Some(store) = store(cx) {
        store.toggle_expansion(id);
    }
}

/// Whether post shows action engaged, including optimistic changes.
pub fn engaged(post: &Post, action: MutationAction, cx: &App) -> bool {
    store(cx).map_or_else(
        || engaged_flag(post, action),
        |store| store.engaged(post, action),
    )
}

/// Whether the store knows post was just bookmarked (or unbookmarked):
/// `None` when no toggle recorded a state for it.
pub fn bookmarked(id: &str, cx: &App) -> Option<bool> {
    store(cx)?.record(id).flag(MutationAction::Bookmark)
}

/// Reconciles the store with freshly fetched posts, dropping overrides the
/// server already reflects.
pub fn reconcile(cx: &mut App, posts: &[Post]) {
    if store(cx).is_some_and(|store| store.reconcile(posts)) {
        debug!("store: dropped overrides a fetched page already reflects");
        cx.refresh_windows();
    }
}

/// Records the optimistic toggle a mutation is about to send.
///
/// Callers dispatch the flipped state, so `on` alone decides whether the count
/// moves up or down.
pub(super) fn optimistic(cx: &mut App, id: &str, action: MutationAction, on: bool) {
    if store(cx).is_some_and(|store| store.optimistic(id, action, on)) {
        debug!("store: {action:?} on {id} recorded as {on}");
        cx.refresh_windows();
    }
}

/// Applies a mutation outcome: success confirms the record, failure restores
/// the one from before the optimistic step.
pub(super) fn settle(
    cx: &mut App,
    action: MutationAction,
    post_id: Option<&str>,
    outcome: &MutationOutcome,
) {
    if !matches!(
        outcome,
        MutationOutcome::Applied | MutationOutcome::Failed(_)
    ) {
        return;
    }
    let Some(id) = post_id else {
        return;
    };
    let applied = matches!(outcome, MutationOutcome::Applied);
    if store(cx).is_some_and(|store| store.settle(id, action, applied)) {
        debug!("store: {action:?} on {id} rolled back");
        cx.refresh_windows();
    }
}

/// Forgets every record, e.g. when the session is gone.
pub(super) fn clear(cx: &mut App) {
    if let Some(store) = store(cx) {
        store.clear();
    }
}

/// The engaged flag a post itself carries for action.
fn engaged_flag(post: &Post, action: MutationAction) -> bool {
    match action {
        MutationAction::Like => post.liked,
        MutationAction::Repost => post.reposted,
        MutationAction::Bookmark => post.bookmarked,
        MutationAction::CreatePost | MutationAction::Delete => false,
    }
}

/// `count + delta`, never below zero (X shows no negative engagement counts).
fn counted(count: i64, delta: i64) -> i64 {
    count.saturating_add(delta).max(0)
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::{MAX_HISTORY, PostStore};
    use crate::data::{Post, PostMetrics};
    use crate::service::MutationAction;

    fn post(id: &str, likes: i64, reposts: i64, bookmarks: i64) -> Post {
        Post {
            id: id.to_owned(),
            metrics: PostMetrics {
                reposts,
                likes,
                bookmarks,
                ..PostMetrics::default()
            },
            ..Post::default()
        }
    }

    fn polled(id: &str) -> Post {
        use crate::data::models::{Poll, PollChoice};
        Post {
            id: id.to_owned(),
            poll: Some(Poll {
                choices: vec![
                    PollChoice {
                        label: String::from("A"),
                        count: 3,
                    },
                    PollChoice {
                        label: String::from("B"),
                        count: 1,
                    },
                ],
                votes: 4,
                card_uri: String::from("card://synthetic"),
                card_name: String::from("poll2choice_text_only"),
                vote_path: String::from("passthrough/1"),
                ..Poll::default()
            }),
            ..Post::default()
        }
    }

    #[test]
    fn undo_brings_a_hidden_post_back() {
        let store = PostStore::new();
        store.hide("7");
        assert!(store.is_hidden("7"));
        store.unhide("7");
        assert!(!store.is_hidden("7"), "the row is no longer hidden");
    }

    #[test]
    fn a_vote_selects_the_choice_and_counts_it_once() {
        let store = PostStore::new();
        let post = polled("7");
        assert!(store.vote("7", 1));
        let shown = store.render(&post);
        let poll = shown.poll.as_ref().expect("the poll survives the render");
        assert_eq!(poll.selected, Some(1));
        assert_eq!(poll.choices[1].count, 2, "the chosen count moves by one");
        assert_eq!(poll.votes, 5);
        assert!(!poll.can_vote(), "the card shows the vote");
        assert!(!store.vote("7", 0), "a second vote is ignored");
    }

    #[test]
    fn a_refused_vote_reverts_to_the_open_poll() {
        let store = PostStore::new();
        let post = polled("8");
        assert!(store.vote("8", 0));
        assert!(store.revert_vote("8"));
        let shown = store.render(&post);
        let poll = shown.poll.as_ref().expect("the poll survives the render");
        assert_eq!(poll.selected, None);
        assert_eq!(poll.choices[0].count, 3);
        assert_eq!(poll.votes, 4);
        assert!(poll.can_vote(), "the poll is open again");
        assert!(!store.revert_vote("8"), "nothing left to revert");
    }

    #[test]
    fn a_like_moves_the_count_and_sets_the_flag() {
        let store = PostStore::new();
        let post = post("1", 10, 0, 0);
        assert!(store.optimistic("1", MutationAction::Like, true));

        let shown = store.render(&post);
        assert!(shown.liked);
        assert_eq!(shown.metrics.likes, 11);
        assert!(store.engaged(&post, MutationAction::Like));
    }

    #[test]
    fn a_hidden_post_is_remembered_for_the_session() {
        let store = PostStore::new();
        assert!(!store.is_hidden("1"));
        store.hide("1");
        assert!(store.is_hidden("1"));
        assert!(!store.is_hidden("2"));
    }

    #[test]
    fn a_tombstone_remembers_the_deleted_post() {
        let store = PostStore::new();
        store.tombstone("1");
        assert!(store.is_deleted("1"));
        assert!(!store.is_deleted("2"), "other posts are untouched");
    }

    #[test]
    fn a_pin_override_flips_the_rendered_flag() {
        let store = PostStore::new();
        let post = post("1", 0, 0, 0);
        assert!(!store.render(&post).is_pinned);
        store.set_pinned("1", true);
        assert!(store.render(&post).is_pinned, "the row shows the new pin");
        store.set_pinned("1", false);
        assert!(!store.render(&post).is_pinned);
    }

    #[test]
    fn clearing_a_pin_override_returns_to_the_payload() {
        let store = PostStore::new();
        let post = post("1", 0, 0, 0);
        store.set_pinned("1", true);
        assert!(store.render(&post).is_pinned);
        store.clear_pinned("1");
        assert!(
            !store.render(&post).is_pinned,
            "a refused unpin leaves the payload's own state"
        );
    }

    #[test]
    fn a_failed_like_restores_the_count_and_the_flag() {
        let store = PostStore::new();
        let post = post("1", 10, 0, 0);
        store.optimistic("1", MutationAction::Like, true);
        assert!(store.settle("1", MutationAction::Like, false));

        let shown = store.render(&post);
        assert!(!shown.liked);
        assert_eq!(shown.metrics.likes, 10);
        assert!(!store.engaged(&post, MutationAction::Like));
    }

    #[test]
    fn a_confirmed_like_keeps_the_optimistic_state() {
        let store = PostStore::new();
        let post = post("1", 10, 0, 0);
        store.optimistic("1", MutationAction::Like, true);
        assert!(!store.settle("1", MutationAction::Like, true));

        let shown = store.render(&post);
        assert!(shown.liked);
        assert_eq!(shown.metrics.likes, 11);
    }

    #[test]
    fn toggling_back_and_forth_returns_to_the_original_count() {
        let store = PostStore::new();
        let post = post("1", 10, 0, 0);
        store.optimistic("1", MutationAction::Like, true);
        store.optimistic("1", MutationAction::Like, false);

        let shown = store.render(&post);
        assert!(!shown.liked);
        assert_eq!(shown.metrics.likes, 10);
    }

    #[test]
    fn dispatching_the_same_toggle_twice_counts_once() {
        let store = PostStore::new();
        let post = post("1", 10, 0, 0);
        assert!(store.optimistic("1", MutationAction::Like, true));
        assert!(!store.optimistic("1", MutationAction::Like, true));

        assert_eq!(store.render(&post).metrics.likes, 11);
    }

    #[test]
    fn reposts_and_bookmarks_track_their_own_counts() {
        let store = PostStore::new();
        let post = post("1", 0, 3, 5);
        store.optimistic("1", MutationAction::Repost, true);
        store.optimistic("1", MutationAction::Bookmark, true);

        let shown = store.render(&post);
        assert!(shown.reposted);
        assert!(shown.bookmarked);
        assert_eq!(shown.metrics.reposts, 4);
        assert_eq!(shown.metrics.bookmarks, 6);
    }

    #[test]
    fn counts_never_go_below_zero() {
        let store = PostStore::new();
        let post = post("1", 0, 0, 0);
        store.optimistic("1", MutationAction::Like, false);
        assert_eq!(store.render(&post).metrics.likes, 0);
    }

    #[test]
    fn posts_are_independent() {
        let store = PostStore::new();
        let first = post("1", 1, 0, 0);
        let second = post("2", 1, 0, 0);
        store.optimistic("1", MutationAction::Like, true);

        assert!(store.render(&first).liked);
        assert!(!store.render(&second).liked);
        assert_eq!(store.render(&second).metrics.likes, 1);
    }

    #[test]
    fn a_press_marks_only_the_pressed_post() {
        let store = PostStore::new();
        let seven = post("7", 0, 0, 0);
        let eight = post("8", 0, 0, 0);
        assert!(store.press("7", None));
        let pressed = store.render(&seven);
        assert!(pressed.pressed);
        assert_eq!(pressed.pressed_action, None, "the row itself was pressed");
        assert!(!store.render(&eight).pressed);
        assert!(!store.press("7", None), "the same press is not a change");
    }

    #[test]
    fn a_pill_press_outranks_the_rows_own_press() {
        let store = PostStore::new();
        let seven = post("7", 0, 0, 0);
        assert!(store.press("7", Some("like")));
        // The row listener fires for the same pointer down; it must not erase
        // which pill started it.
        assert!(!store.press("7", None));
        let pressed = store.render(&seven);
        assert_eq!(pressed.pressed_action.as_deref(), Some("like"));
    }

    #[test]
    fn releasing_clears_the_press() {
        let store = PostStore::new();
        let seven = post("7", 0, 0, 0);
        store.press("7", Some("repost"));
        assert!(store.release());
        let shown = store.render(&seven);
        assert!(!shown.pressed);
        assert_eq!(shown.pressed_action, None);
        assert!(matches!(shown, Cow::Borrowed(_)), "nothing left to apply");
        assert!(!store.release(), "nothing to clear");
    }
    #[test]
    fn an_expanded_post_renders_owned_with_the_flag() {
        let store = PostStore::new();
        let long = post("7", 1, 0, 0);
        assert!(matches!(store.render(&long), Cow::Borrowed(_)));
        assert!(store.toggle_expansion("7"));
        let shown = store.render(&long);
        assert!(shown.expanded, "the row draws the whole body");
        assert!(
            matches!(shown, Cow::Owned(_)),
            "an expanded post is a copy of the fetched one"
        );
        assert!(
            !store.toggle_expansion("7"),
            "the second flip folds it back"
        );
        assert!(matches!(store.render(&long), Cow::Borrowed(_)));
    }

    #[test]
    fn expansion_is_per_post() {
        let store = PostStore::new();
        store.toggle_expansion("7");
        assert!(store.render(&post("7", 0, 0, 0)).expanded);
        assert!(!store.render(&post("8", 0, 0, 0)).expanded);
    }
    #[test]
    fn unrelated_posts_render_borrowed() {
        let store = PostStore::new();
        let post = post("1", 1, 0, 0);
        store.optimistic("2", MutationAction::Like, true);
        assert!(matches!(store.render(&post), Cow::Borrowed(_)));
    }

    #[test]
    fn a_rollback_without_a_pending_step_changes_nothing() {
        let store = PostStore::new();
        let post = post("1", 4, 0, 0);
        assert!(!store.settle("1", MutationAction::Like, false));
        assert_eq!(store.render(&post).metrics.likes, 4);
    }

    #[test]
    fn create_post_has_no_engagement_record() {
        let store = PostStore::new();
        let post = post("1", 0, 0, 0);
        assert!(!store.optimistic("1", MutationAction::CreatePost, true));
        assert!(matches!(store.render(&post), Cow::Borrowed(_)));
    }

    #[test]
    fn the_history_is_bounded_and_still_rolls_back() {
        let store = PostStore::new();
        let post = post("1", 0, 0, 0);
        for _ in 0..(MAX_HISTORY + 4) {
            let on = store.engaged(&post, MutationAction::Like);
            store.optimistic("1", MutationAction::Like, on);
        }
        // The oldest steps were dropped instead of growing the stack, so a
        // burst of failures still restores an earlier record without panicking.
        for _ in 0..MAX_HISTORY {
            store.settle("1", MutationAction::Like, false);
        }
        assert!(!store.engaged(&post, MutationAction::Like));
    }

    #[test]
    fn a_fetched_post_that_agrees_drops_the_override() {
        let store = PostStore::new();
        let stale = post("1", 10, 0, 0);
        store.optimistic("1", MutationAction::Like, true);
        store.settle("1", MutationAction::Like, true);
        assert!(store.render(&stale).liked);

        // The refresh shows the like and its count, so the override is spent.
        let mut fetched = stale.clone();
        fetched.liked = true;
        fetched.metrics.likes = 11;
        assert!(store.reconcile(std::slice::from_ref(&fetched)));

        let shown = store.render(&fetched);
        assert!(matches!(shown, Cow::Borrowed(_)), "no override is left");
        assert!(shown.liked);
        assert_eq!(shown.metrics.likes, 11, "the server count is not doubled");
    }

    #[test]
    fn a_fetched_post_that_disagrees_keeps_the_override() {
        let store = PostStore::new();
        let stale = post("1", 10, 0, 0);
        store.optimistic("1", MutationAction::Like, true);
        store.settle("1", MutationAction::Like, true);
        // A stale page arrives without the like: the local state still wins.
        assert!(!store.reconcile(std::slice::from_ref(&stale)));
        assert!(store.render(&stale).liked);
    }

    #[test]
    fn an_in_flight_toggle_is_never_reconciled_away() {
        let store = PostStore::new();
        let mut fetched = post("1", 11, 0, 0);
        fetched.liked = true;
        store.optimistic("1", MutationAction::Like, true);
        // Its outcome has not arrived, so the rollback record must survive.
        assert!(!store.reconcile(std::slice::from_ref(&fetched)));
        assert!(store.settle("1", MutationAction::Like, false));
        assert!(!store.render(&post("1", 10, 0, 0)).liked);
    }

    #[test]
    fn reconcile_forgets_only_the_actions_the_page_agrees_with() {
        let store = PostStore::new();
        store.optimistic("1", MutationAction::Like, true);
        store.optimistic("1", MutationAction::Repost, true);
        store.settle("1", MutationAction::Like, true);
        store.settle("1", MutationAction::Repost, true);

        let mut fetched = post("1", 10, 4, 0);
        fetched.liked = true;
        assert!(store.reconcile(std::slice::from_ref(&fetched)));

        let shown = store.render(&fetched);
        assert!(shown.liked, "the server reports the like itself");
        assert_eq!(shown.metrics.likes, 10);
        assert!(shown.reposted, "the repost override still applies");
        assert_eq!(shown.metrics.reposts, 5);
    }

    #[test]
    fn reconcile_ignores_posts_without_a_record() {
        let store = PostStore::new();
        assert!(!store.reconcile(&[post("1", 3, 0, 0)]));
    }

    #[test]
    fn edit_replaces_a_row_in_place_across_multiple_versions() {
        let store = PostStore::new();
        let first = Post {
            id: "1".into(),
            text: "one".into(),
            thread_index: 1,
            thread_len: 2,
            ..Post::default()
        };
        let next = Post {
            id: "2".into(),
            text: "two".into(),
            ..Post::default()
        };
        let last = Post {
            id: "3".into(),
            text: "three".into(),
            edited: true,
            ..Post::default()
        };
        store.replace_version(&first.id, next.clone());
        store.replace_version(&next.id, last);
        let shown = store.render(&first);
        assert_eq!(shown.id, "3");
        assert_eq!(shown.text, "three");
        assert!(shown.edited && shown.thread_continues_above());
        assert_eq!(store.render(&next).id, "3");
        store.clear();
        assert_eq!(store.render(&first).id, "1");
    }

    #[test]
    fn clearing_forgets_every_record() {
        let store = PostStore::new();
        let post = post("1", 2, 0, 0);
        store.optimistic("1", MutationAction::Like, true);
        store.clear();
        assert!(!store.render(&post).liked);
        assert_eq!(store.render(&post).metrics.likes, 2);
    }
}
