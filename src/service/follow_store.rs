//! The single source of truth for follow state across views.
//!
//! The same account shows up in the who-to-follow card, in search's People tab
//! and in the profile header, and each view holds its own copy of the user
//! payload. A follow toggled from one of them would leave every other copy
//! showing a stale pill, so this store keeps one override per account (keyed by
//! the numeric id, else the lowercased handle) that every render applies. A
//! failed request restores the state from before its optimistic step.
//!
//! Records are kept after X confirms a change, so refetching a page does not
//! flip the pill back to a server value older than the tap; they are dropped
//! once a fetched payload already agrees with them, and when the session ends.
//!
//! Only the pill is stored. Follower counts stay what the payload said, so a
//! refetch can never double-count the optimistic step.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::{App, Global};
use log::debug;
use parking_lot::Mutex;

use crate::data::User;

/// Optimistic steps kept per account, so a late failure can restore the state
/// from before it. Only a burst of taps on one account exceeds this.
const MAX_HISTORY: usize = 8;

/// The key an account's follow state is recorded under.
///
/// The numeric id names the account across payload shapes; a payload without
/// one (fixtures, older nodes) falls back to its handle, which is what the
/// friends endpoint would be unable to use anyway.
fn account_key(user_id: &str, handle: &str) -> String {
    if user_id.is_empty() {
        format!("@{}", handle.to_ascii_lowercase())
    } else {
        user_id.to_owned()
    }
}

/// The app-global follow store; installed by `service::init`.
pub struct FollowStore {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The viewer's follow state where a toggle recorded one.
    records: HashMap<String, bool>,
    /// States from before each optimistic step, per account.
    history: HashMap<String, Vec<Option<bool>>>,
}

impl Global for FollowStore {}

impl FollowStore {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Whether the account shows as followed, overrides included.
    pub fn following(&self, user_id: &str, handle: &str, fetched: bool) -> bool {
        self.inner
            .lock()
            .records
            .get(&account_key(user_id, handle))
            .copied()
            .unwrap_or(fetched)
    }

    /// A copy of the user with the stored follow state applied; borrowed when
    /// there is nothing to override.
    pub fn render<'a>(&self, user: &'a User) -> Cow<'a, User> {
        let following = self.following(&user.id, &user.screen_name, user.following);
        if following == user.following {
            return Cow::Borrowed(user);
        }
        let mut copy = user.clone();
        copy.following = following;
        Cow::Owned(copy)
    }

    /// Records the toggle to `on` that is about to be sent; returns whether
    /// the record changed. A toggle the record already shows is ignored, so
    /// two views dispatching the same follow cannot count it twice.
    fn optimistic(&self, key: &str, on: bool) -> bool {
        let mut inner = self.inner.lock();
        let current = inner.records.get(key).copied();
        if current == Some(on) {
            return false;
        }
        {
            let stack = inner.history.entry(key.to_owned()).or_default();
            if stack.len() >= MAX_HISTORY {
                stack.remove(0);
            }
            stack.push(current);
        }
        inner.records.insert(key.to_owned(), on);
        true
    }

    /// Applies a finished toggle: a success keeps the optimistic record, a
    /// failure restores the record from before it. Returns whether the
    /// rendered state changed.
    fn settle(&self, key: &str, applied: bool) -> bool {
        let mut inner = self.inner.lock();
        let Some(mut stack) = inner.history.remove(key) else {
            return false;
        };
        let prior = stack.pop();
        if !stack.is_empty() {
            inner.history.insert(key.to_owned(), stack);
        }
        if applied {
            // The optimistic record is now the confirmed state.
            return false;
        }
        let Some(prior) = prior else {
            return false;
        };
        if let Some(prior) = prior {
            inner.records.insert(key.to_owned(), prior);
        } else {
            inner.records.remove(key);
        }
        true
    }

    /// Drops the overrides a fetched account already agrees with: when the
    /// payload reports the state the record holds, the server value is the
    /// truth and the record is spent.
    ///
    /// An account with an optimistic step in flight is left alone, because its
    /// rollback needs the record it is about to restore.
    fn reconcile<'a>(&self, users: impl IntoIterator<Item = &'a User>) -> bool {
        let mut inner = self.inner.lock();
        let mut changed = false;
        for user in users {
            let key = account_key(&user.id, &user.screen_name);
            if inner.history.contains_key(&key) {
                continue;
            }
            if inner.records.get(&key) == Some(&user.following)
                && inner.records.remove(&key).is_some()
            {
                changed = true;
            }
        }
        changed
    }

    /// Forgets every record; the session changed, so none of them apply.
    fn clear(&self) {
        let mut inner = self.inner.lock();
        inner.records.clear();
        inner.history.clear();
    }
}

/// Installs the store; called once from `service::init`.
pub(super) fn install(cx: &mut App) {
    cx.set_global(FollowStore::new());
}

/// The store, if the service is initialised.
pub fn store(cx: &App) -> Option<&FollowStore> {
    cx.try_global::<FollowStore>()
}

/// A copy of the user with the follow overrides applied, for rendering.
pub fn render<'a>(user: &'a User, cx: &App) -> Cow<'a, User> {
    store(cx).map_or(Cow::Borrowed(user), |store| store.render(user))
}

/// Reconciles fetched accounts, dropping overrides the payload already
/// reflects.
pub fn reconcile<'a>(cx: &mut App, users: impl IntoIterator<Item = &'a User>) {
    if store(cx).is_some_and(|store| store.reconcile(users)) {
        debug!("follow store: dropped overrides a fetched page already reflects");
        cx.refresh_windows();
    }
}

/// Records the optimistic toggle a follow request is about to send.
pub(super) fn optimistic(cx: &mut App, user_id: &str, handle: &str, on: bool) {
    let key = account_key(user_id, handle);
    if store(cx).is_some_and(|store| store.optimistic(&key, on)) {
        debug!("follow store: {on} recorded");
        cx.refresh_windows();
    }
}

/// Applies a finished follow: success confirms the record, failure restores the
/// one from before the optimistic step.
pub(super) fn settle(cx: &mut App, user_id: &str, handle: &str, applied: bool) {
    let key = account_key(user_id, handle);
    if store(cx).is_some_and(|store| store.settle(&key, applied)) {
        debug!("follow store: rollback applied");
        cx.refresh_windows();
    }
}

/// Forgets every record, e.g. when the session is gone.
pub(super) fn clear(cx: &mut App) {
    if let Some(store) = store(cx) {
        store.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::{FollowStore, MAX_HISTORY, account_key};
    use crate::data::User;

    fn user(id: &str, handle: &str, following: bool) -> User {
        User {
            id: id.to_owned(),
            screen_name: handle.to_owned(),
            following,
            ..User::default()
        }
    }

    #[test]
    fn an_account_uses_its_id_and_falls_back_to_the_handle() {
        assert_eq!(account_key("42", "ada"), "42");
        assert_eq!(account_key("", "Ada"), "@ada");
    }

    #[test]
    fn a_follow_flips_the_pill() {
        let store = FollowStore::new();
        let user = user("42", "ada", false);
        assert!(store.optimistic("42", true));
        assert!(store.following("42", "ada", false));
        assert!(store.render(&user).following);
    }

    #[test]
    fn a_failed_follow_restores_the_previous_state() {
        let store = FollowStore::new();
        let user = user("42", "ada", false);
        store.optimistic("42", true);
        assert!(store.settle("42", false));
        assert!(!store.following("42", "ada", false));
        assert!(matches!(store.render(&user), Cow::Borrowed(_)));
    }

    #[test]
    fn a_confirmed_follow_keeps_the_optimistic_state() {
        let store = FollowStore::new();
        let user = user("42", "ada", false);
        store.optimistic("42", true);
        assert!(!store.settle("42", true));
        assert!(store.render(&user).following);
    }

    #[test]
    fn unfollowing_a_followed_account_rolls_back_to_followed() {
        let store = FollowStore::new();
        let user = user("42", "ada", true);
        store.optimistic("42", false);
        assert!(!store.render(&user).following);
        assert!(store.settle("42", false));
        assert!(store.render(&user).following);
    }

    #[test]
    fn dispatching_the_same_toggle_twice_records_it_once() {
        let store = FollowStore::new();
        assert!(store.optimistic("42", true));
        assert!(!store.optimistic("42", true));
    }

    #[test]
    fn accounts_are_independent() {
        let store = FollowStore::new();
        store.optimistic("42", true);
        assert!(!store.following("43", "bob", false));
        assert!(!store.render(&user("43", "bob", false)).following);
    }

    #[test]
    fn an_untouched_account_renders_borrowed() {
        let store = FollowStore::new();
        store.optimistic("42", true);
        assert!(matches!(
            store.render(&user("43", "bob", false)),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn a_rollback_without_a_pending_step_changes_nothing() {
        let store = FollowStore::new();
        assert!(!store.settle("42", false));
    }

    #[test]
    fn the_history_is_bounded_and_still_rolls_back() {
        let store = FollowStore::new();
        for step in 0..(MAX_HISTORY + 4) {
            store.optimistic("42", step % 2 == 0);
        }
        for _ in 0..MAX_HISTORY {
            store.settle("42", false);
        }
        // The oldest steps were dropped instead of growing the stack, so a
        // burst of failures still restores an earlier state without panicking.
        assert!(!store.following("42", "ada", true));
    }

    #[test]
    fn a_fetched_account_that_agrees_drops_the_override() {
        let store = FollowStore::new();
        let stale = user("42", "ada", false);
        store.optimistic("42", true);
        store.settle("42", true);
        assert!(store.render(&stale).following);

        let fetched = user("42", "ada", true);
        assert!(store.reconcile(std::iter::once(&fetched)));
        assert!(matches!(store.render(&fetched), Cow::Borrowed(_)));
    }

    #[test]
    fn a_fetched_account_that_disagrees_keeps_the_override() {
        let store = FollowStore::new();
        let stale = user("42", "ada", false);
        store.optimistic("42", true);
        store.settle("42", true);
        assert!(!store.reconcile(std::iter::once(&stale)));
        assert!(store.render(&stale).following);
    }

    #[test]
    fn an_in_flight_toggle_is_never_reconciled_away() {
        let store = FollowStore::new();
        let fetched = user("42", "ada", true);
        store.optimistic("42", true);
        assert!(!store.reconcile(std::iter::once(&fetched)));
        assert!(store.settle("42", false));
        assert!(!store.following("42", "ada", false));
    }

    #[test]
    fn clearing_forgets_every_record() {
        let store = FollowStore::new();
        store.optimistic("42", true);
        store.clear();
        assert!(!store.following("42", "ada", false));
    }
}
