//! The single source of truth for the viewer's mute and block edges.
//!
//! The profile header, its ⋯ menu and the blocked-profile state all read the
//! same account, and each holds its own copy of the payload. A mute or block
//! toggled from the menu would leave the others showing the old label, so this
//! store keeps one override per account (keyed by the numeric id, else the
//! lowercased handle) that every render applies. A failed request restores the
//! state from before its optimistic step.
//!
//! Records are dropped once a fetched payload already agrees with them and
//! when the session ends, like the follow store.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::{App, Global};
use parking_lot::Mutex;

use crate::data::User;

/// Optimistic steps kept per account, so a late failure can restore the state
/// from before it. Only a burst of taps on one account exceeds this.
const MAX_HISTORY: usize = 8;

/// The viewer's moderation edges for one account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub muting: bool,
    pub blocking: bool,
}

/// The key an account's state is recorded under.
pub fn account_key(user_id: &str, handle: &str) -> String {
    if user_id.is_empty() {
        format!("@{}", handle.to_ascii_lowercase())
    } else {
        user_id.to_owned()
    }
}

/// The app-global moderation store; installed by `service::init`.
pub struct ModerationStore {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    records: HashMap<String, Flags>,
    history: HashMap<String, Vec<Option<Flags>>>,
}

impl Global for ModerationStore {}

impl ModerationStore {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
        }
    }

    /// The stored flags for an account, overridden only where a toggle set one.
    fn flags(&self, user_id: &str, handle: &str, fetched: Flags) -> Flags {
        self.inner
            .lock()
            .records
            .get(&account_key(user_id, handle))
            .copied()
            .unwrap_or(fetched)
    }

    /// A copy of the user with the stored flags applied; borrowed when there
    /// is nothing to override.
    pub fn render<'a>(&self, user: &'a User) -> Cow<'a, User> {
        let flags = self.flags(
            &user.id,
            &user.screen_name,
            Flags {
                muting: user.muting,
                blocking: user.blocking,
            },
        );
        if flags.muting == user.muting && flags.blocking == user.blocking {
            return Cow::Borrowed(user);
        }
        let mut copy = user.clone();
        copy.muting = flags.muting;
        copy.blocking = flags.blocking;
        Cow::Owned(copy)
    }

    /// Records the state about to be sent, starting its history from the
    /// payload's value when the account has no record yet.
    pub fn begin(&self, key: &str, fetched: Flags, next: Flags) -> bool {
        let mut inner = self.inner.lock();
        let current = inner.records.get(key).copied().unwrap_or(fetched);
        if current == next {
            return false;
        }
        {
            let stack = inner.history.entry(key.to_owned()).or_default();
            if stack.len() >= MAX_HISTORY {
                stack.remove(0);
            }
            stack.push(Some(current));
        }
        inner.records.insert(key.to_owned(), next);
        true
    }

    /// Applies a finished toggle: success keeps the optimistic record, a
    /// failure restores the state from before it. Returns whether the
    /// rendered state changed.
    pub fn settle(&self, key: &str, applied: bool) -> bool {
        let mut inner = self.inner.lock();
        let Some(mut stack) = inner.history.remove(key) else {
            return false;
        };
        let prior = stack.pop();
        if !stack.is_empty() {
            inner.history.insert(key.to_owned(), stack);
        }
        if applied {
            return false;
        }
        match prior.flatten() {
            Some(prior) => {
                inner.records.insert(key.to_owned(), prior);
                true
            }
            None => inner.records.remove(key).is_some(),
        }
    }

    /// Drops the records a fetched account already agrees with, unless a step
    /// is still in flight (its rollback needs the record).
    fn reconcile<'a>(&self, users: impl IntoIterator<Item = &'a User>) -> bool {
        let mut inner = self.inner.lock();
        let mut changed = false;
        for user in users {
            let key = account_key(&user.id, &user.screen_name);
            if inner.history.contains_key(&key) {
                continue;
            }
            if inner.records.get(&key)
                == Some(&Flags {
                    muting: user.muting,
                    blocking: user.blocking,
                })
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
    cx.set_global(ModerationStore::new());
}

/// The store, if the service is initialised.
pub fn store(cx: &App) -> Option<&ModerationStore> {
    cx.try_global::<ModerationStore>()
}

/// A copy of the user with the moderation overrides applied, for rendering.
pub fn render<'a>(user: &'a User, cx: &App) -> Cow<'a, User> {
    store(cx).map_or(Cow::Borrowed(user), |store| store.render(user))
}

/// Reconciles fetched accounts; a no-op when the service is not initialised.
pub fn reconcile<'a>(cx: &mut App, users: impl IntoIterator<Item = &'a User>) {
    if store(cx).is_some_and(|store| store.reconcile(users)) {
        cx.refresh_windows();
    }
}

/// Forgets every record; the session changed.
pub fn clear(cx: &App) {
    if let Some(store) = store(cx) {
        store.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{Flags, ModerationStore, account_key};
    use crate::data::User;

    #[test]
    fn a_block_is_rendered_over_the_payload() {
        let store = ModerationStore::new();
        let user = User {
            id: String::from("42"),
            screen_name: String::from("ada"),
            ..User::default()
        };
        let key = account_key("42", "ada");
        let fetched = Flags::default();
        let blocked = Flags {
            muting: false,
            blocking: true,
        };
        store.begin(&key, fetched, blocked);
        assert!(store.render(&user).blocking);
        assert!(!user.blocking, "the payload itself is untouched");
        // A refused block restores the payload's state.
        assert!(store.settle(&key, false));
        assert!(!store.render(&user).blocking);
        // A confirmed block keeps the override.
        store.begin(&key, fetched, blocked);
        assert!(!store.settle(&key, true));
        assert!(store.render(&user).blocking);
    }

    #[test]
    fn the_key_prefers_the_id_and_folds_a_handle() {
        assert_eq!(account_key("42", "Ada"), "42");
        assert_eq!(account_key("", "Ada"), "@ada");
    }
}
