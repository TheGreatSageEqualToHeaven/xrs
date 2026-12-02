//! The account store: the extra sessions this client keeps beside the live
//! one.
//!
//! The signed-in session stays where `auth` already keeps it (the Windows
//! Credential Manager entry, or its DPAPI fallback file), so every existing
//! read path keeps working unchanged. The other accounts live beside it as
//! DPAPI-sealed files under `accounts/`, with a plain manifest of public
//! profile details: the manifest holds no secrets.
//!
//! Switching promotes one of those files into the live slot; logging out of
//! one account deletes only its own file, so the others survive.

use std::{io, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::data::{Session, User};

/// The manifest's file name, under the app's data directory.
const FILE: &str = "accounts.json";
/// The directory that holds each account's sealed session.
const DIR: &str = "accounts";

/// One account, as the switcher lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// X's user id (`twid`), stable across sessions and the key of its slot.
    pub id: String,
    /// The handle, without the leading `@`.
    pub handle: String,
    /// The display name, for the menu's first line.
    pub name: String,
    /// Public avatar URL; older manifests fall back to the default avatar.
    #[serde(default)]
    pub avatar_url: String,
}

/// The manifest: which accounts exist and which one is signed in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accounts {
    /// The signed-in account's id, when the live session is one of ours.
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub accounts: Vec<Account>,
}

impl Accounts {
    /// Adds an account, replacing the entry with the same id.
    pub fn add(&mut self, account: Account) {
        match self
            .accounts
            .iter_mut()
            .find(|known| known.id == account.id)
        {
            Some(known) => *known = account,
            None => self.accounts.push(account),
        }
    }

    /// Removes an account and returns it; the live slot is cleared when it was
    /// the active one (the caller decides what to sign in instead).
    pub fn remove(&mut self, id: &str) -> Option<Account> {
        let index = self.accounts.iter().position(|known| known.id == id)?;
        if self.active.as_deref() == Some(id) {
            self.active = None;
        }
        Some(self.accounts.remove(index))
    }

    /// Makes `id` the live account when it is one of ours.
    pub fn activate(&mut self, id: &str) -> bool {
        if !self.accounts.iter().any(|known| known.id == id) {
            return false;
        }
        self.active = Some(id.to_owned());
        true
    }

    /// The account with this id, if it is stored.
    pub fn find(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|known| known.id == id)
    }

    fn remember_session(&mut self, id: String) {
        if self.find(&id).is_none() {
            self.add(Account {
                id: id.clone(),
                handle: String::new(),
                name: String::new(),
                avatar_url: String::new(),
            });
        }
        self.active = Some(id);
    }

    fn update_profile(&mut self, user: &User) -> bool {
        let Some(account) = self.accounts.iter_mut().find(|known| known.id == user.id) else {
            return false;
        };
        let handle = user.screen_name.trim_start_matches('@');
        if account.handle == handle
            && account.name == user.name
            && account.avatar_url == user.avatar_url
        {
            return false;
        }
        handle.clone_into(&mut account.handle);
        account.name.clone_from(&user.name);
        account.avatar_url.clone_from(&user.avatar_url);
        true
    }
}

/// A saved sign-in that is missing or whose credentials can no longer be opened.
#[derive(Debug, thiserror::Error)]
#[error("the saved sign-in is unavailable")]
pub(crate) struct Unavailable;

/// The manifest's path.
fn manifest_path() -> PathBuf {
    crate::paths::data_dir().join(FILE)
}

/// One account's sealed session file.
fn slot_path(id: &str) -> Option<PathBuf> {
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| {
        crate::paths::data_dir()
            .join(DIR)
            .join(format!("{id}.json"))
    })
}

/// The manifest on disk; a missing or unreadable file reads as empty rather
/// than failing, so a corrupt manifest can never lock anyone out of the
/// account they are already signed in to.
pub fn load() -> Accounts {
    let Ok(bytes) = crate::paths::read_small(&manifest_path()) else {
        return Accounts::default();
    };
    let Ok(text) = String::from_utf8(bytes) else {
        log::warn!("the account manifest is not UTF-8");
        return Accounts::default();
    };
    match serde_json::from_str(&text) {
        Ok(accounts) => accounts,
        Err(err) => {
            log::warn!("the account manifest could not be read: {err}");
            Accounts::default()
        }
    }
}

/// Writes the manifest back.
fn store(accounts: &Accounts) -> io::Result<()> {
    let path = manifest_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text =
        serde_json::to_string_pretty(accounts).map_err(|err| io::Error::other(err.to_string()))?;
    std::fs::write(path, text)
}

/// Seals `session` into the account's slot and makes it the active account.
///
/// The live credential is left alone; the caller replaces it when it switches.
pub fn remember(session: &Session) -> anyhow::Result<()> {
    let _guard = super::SESSION_STORAGE.lock();
    let id = session
        .user_id()
        .ok_or_else(|| anyhow::anyhow!("the session names no user id"))?;
    save_slot(&id, session)?;
    let mut accounts = load();
    accounts.remember_session(id);
    store(&accounts)?;
    Ok(())
}

/// Reads an account's session back and makes it the live one, so the next
/// reload signs in as that account.
pub fn activate(id: &str) -> anyhow::Result<Session> {
    let _guard = super::SESSION_STORAGE.lock();
    let mut accounts = load();
    if accounts.find(id).is_none() {
        return Err(Unavailable.into());
    }
    let loaded = slot_path(id).map_or(Ok(None), |path| {
        read_slot(id, std::fs::read(path), |sealed| {
            super::dpapi::unprotect(sealed).ok()
        })
    });
    let Some(session) = prune_unavailable(&mut accounts, id, loaded)? else {
        // Keep the prior live credential. Only the unusable saved row goes.
        store(&accounts)?;
        return Err(Unavailable.into());
    };
    super::store_session(&session)?;
    accounts.activate(id);
    store(&accounts)?;
    Ok(session)
}

fn read_slot(
    id: &str,
    sealed: io::Result<Vec<u8>>,
    unprotect: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
) -> io::Result<Option<Session>> {
    let sealed = match sealed {
        Ok(sealed) => sealed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let session = unprotect(&sealed)
        .and_then(|plain| serde_json::from_slice::<Session>(&plain).ok())
        .filter(|session| {
            !session.auth_token.is_empty()
                && !session.ct0.is_empty()
                && session.user_id().as_deref() == Some(id)
        });
    Ok(session)
}

fn prune_unavailable(
    accounts: &mut Accounts,
    id: &str,
    loaded: io::Result<Option<Session>>,
) -> io::Result<Option<Session>> {
    let session = loaded?;
    if session.is_none() {
        accounts.remove(id);
    }
    Ok(session)
}

/// Names the active account once its profile is known (the login helper
/// returns credentials, not the handle), so the switcher can draw it.
pub fn rename(user: &User) -> anyhow::Result<()> {
    let _guard = super::SESSION_STORAGE.lock();
    let mut accounts = load();
    // A profile may finish while another account is taking over the live slot.
    // Update its own row, never whichever account was most recently activated.
    if accounts.update_profile(user) {
        store(&accounts)?;
    }
    Ok(())
}

/// Forgets an account: its slot's file and its manifest row. The live
/// credential is the caller's business (it may belong to another account).
pub(crate) fn forget_active() -> anyhow::Result<Option<Account>> {
    let _guard = super::SESSION_STORAGE.lock();
    let mut accounts = load();
    // A manifest that cannot be read loads as empty, and then the live
    // session still names the account whose sealed slot must go: returning
    // early here would leave its cookies on disk after a sign-out.
    let Some(id) = forgotten_id(accounts.active.clone(), live_id()) else {
        return Ok(None);
    };
    // The row is dropped below whether or not the manifest named it, so the
    // forgotten account is the active one even when it was only inferred.
    accounts.active = Some(id.clone());
    if let Some(path) = slot_path(&id) {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }
    let next = after_forgetting_active(&mut accounts);
    store(&accounts)?;
    Ok(next)
}

/// The live credential's account id, which names the slot to remove when the
/// manifest did not.
fn live_id() -> Option<String> {
    super::read_session()
        .ok()
        .flatten()
        .and_then(|session| session.user_id())
}

/// The account a sign-out forgets: the manifest's active row, or the live
/// session's id when the manifest was unreadable.
fn forgotten_id(active: Option<String>, live: Option<String>) -> Option<String> {
    active.or(live)
}

fn after_forgetting_active(accounts: &mut Accounts) -> Option<Account> {
    let id = accounts.active.clone()?;
    accounts.remove(&id);
    accounts.accounts.first().cloned()
}

/// Keeps the updated cookies only while the request's login is still active.
/// A request that finished after a switch cannot overwrite the new login.
pub(crate) fn persist_rotation(session: &Session, before: &str) -> anyhow::Result<bool> {
    let _guard = super::SESSION_STORAGE.lock();
    let current = super::read_session()?;
    if !rotation_applies(current.as_ref(), session, before) {
        return Ok(false);
    }
    super::store_session(session)?;
    if let Some(id) = session.user_id()
        && load().active.as_deref() == Some(id.as_str())
    {
        save_slot(&id, session)?;
    }
    Ok(true)
}

fn rotation_applies(current: Option<&Session>, latest: &Session, before: &str) -> bool {
    current.is_some_and(|current| current.auth_token == latest.auth_token && current.ct0 == before)
}

fn save_slot(id: &str, session: &Session) -> anyhow::Result<()> {
    let plain = serde_json::to_vec(session)?;
    let sealed = super::dpapi::protect(&plain).map_err(|err| anyhow::anyhow!(err.to_string()))?;
    let path = slot_path(id).ok_or_else(|| anyhow::anyhow!("invalid account id"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, sealed)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io;

    use crate::data::{Session, User};

    use super::{
        Account, Accounts, after_forgetting_active, forgotten_id, prune_unavailable, read_slot,
        rotation_applies, slot_path,
    };

    #[test]
    fn a_sign_out_falls_back_to_the_live_session_when_the_manifest_is_lost() {
        assert_eq!(
            forgotten_id(Some(String::from("42")), Some(String::from("7"))),
            Some(String::from("42")),
            "the manifest's active account wins"
        );
        assert_eq!(
            forgotten_id(None, Some(String::from("7"))),
            Some(String::from("7")),
            "an unreadable manifest still names the slot to remove"
        );
        assert_eq!(forgotten_id(None, None), None);
    }

    #[test]
    fn a_cookie_rotation_cannot_replace_a_different_login() {
        let previous = Session {
            auth_token: String::from("fixture-login-a"),
            ct0: String::from("fixture-before"),
            ..Session::default()
        };
        let refreshed = Session {
            ct0: String::from("fixture-after"),
            ..previous.clone()
        };
        assert!(rotation_applies(Some(&previous), &refreshed, &previous.ct0));
        let other = Session {
            auth_token: String::from("fixture-login-b"),
            ..previous.clone()
        };
        assert!(!rotation_applies(Some(&other), &refreshed, &previous.ct0));
        assert!(!rotation_applies(
            Some(&refreshed),
            &refreshed,
            &previous.ct0
        ));
        assert!(!rotation_applies(None, &refreshed, &previous.ct0));
    }

    fn account(id: &str, handle: &str) -> Account {
        Account {
            id: id.to_owned(),
            handle: handle.to_owned(),
            name: handle.to_owned(),
            avatar_url: String::new(),
        }
    }

    #[test]
    fn signing_in_twice_keeps_one_row_and_its_known_profile() {
        let mut accounts = Accounts::default();
        accounts.remember_session("42".to_owned());
        assert!(accounts.update_profile(&User {
            id: "42".to_owned(),
            screen_name: "ada".to_owned(),
            name: "Ada".to_owned(),
            ..User::default()
        }));
        accounts.add(account("7", "grace"));
        accounts.activate("7");
        accounts.remember_session("42".to_owned());
        assert_eq!(accounts.accounts.len(), 2);
        assert_eq!(accounts.active.as_deref(), Some("42"));
        assert_eq!(
            accounts.find("42").map(|known| known.handle.as_str()),
            Some("ada")
        );
    }

    #[test]
    fn the_viewer_rename_updates_the_saved_row_by_session_id_not_handle() {
        let mut accounts = Accounts::default();
        accounts.add(account("42", "old"));
        accounts.add(account("7", "grace"));
        // Even a result arriving from a previous session updates its own id.
        accounts.activate("7");
        let viewer = User {
            id: "42".to_owned(),
            screen_name: "@new".to_owned(),
            ..User::default()
        };
        assert!(accounts.update_profile(&viewer));
        assert!(!accounts.update_profile(&viewer));
        assert_eq!(accounts.find("42").unwrap().handle, "new");
        assert_eq!(accounts.find("7").unwrap().handle, "grace");
        assert_eq!(accounts.active.as_deref(), Some("7"));
    }

    #[test]
    fn a_missing_or_corrupt_saved_sign_in_prunes_only_its_row() {
        let missing = read_slot(
            "42",
            Err(io::ErrorKind::NotFound.into()),
            |_| unreachable!(),
        );
        let failed_dpapi = read_slot("42", Ok(vec![1]), |_| None);
        let bad_json = read_slot("42", Ok(vec![1]), |_| Some(b"not JSON".to_vec()));
        let incomplete = read_slot("42", Ok(vec![1]), |_| Some(b"{}".to_vec()));
        for loaded in [missing, failed_dpapi, bad_json, incomplete] {
            let mut accounts = Accounts::default();
            accounts.add(account("42", "unavailable"));
            accounts.add(account("7", "active"));
            accounts.activate("7");
            assert!(
                prune_unavailable(&mut accounts, "42", loaded)
                    .unwrap()
                    .is_none()
            );
            assert!(accounts.find("42").is_none());
            assert_eq!(accounts.active.as_deref(), Some("7"));
            assert_eq!(accounts.accounts.len(), 1);
        }
        assert!(slot_path("../other").is_none());
    }

    #[test]
    fn logging_out_of_the_last_account_leaves_no_next_session() {
        let mut accounts = Accounts::default();
        accounts.remember_session("42".to_owned());
        assert_eq!(after_forgetting_active(&mut accounts), None);
        assert!(accounts.active.is_none());
        assert_eq!(accounts.accounts, []);
    }

    #[test]
    fn switching_only_lands_on_a_known_account() {
        let mut accounts = Accounts::default();
        accounts.add(account("42", "ada"));
        assert!(accounts.activate("42"));
        assert_eq!(accounts.active.as_deref(), Some("42"));
        assert!(!accounts.activate("7"));
        assert_eq!(accounts.active.as_deref(), Some("42"));
    }

    #[test]
    fn logging_out_of_one_keeps_the_others() {
        let mut accounts = Accounts::default();
        accounts.add(account("42", "ada"));
        accounts.add(account("7", "grace"));
        accounts.activate("7");
        // The signed-in account going away clears the live id but leaves the
        // other account in place.
        let gone = accounts.remove("7");
        assert_eq!(
            gone.as_ref().map(|account| account.handle.as_str()),
            Some("grace")
        );
        assert_eq!(accounts.active, None);
        assert_eq!(accounts.accounts.len(), 1);
        assert_eq!(accounts.accounts[0].handle, "ada");
        // Removing an id that is not stored is a no-op.
        assert!(accounts.remove("7").is_none());
        assert_eq!(accounts.accounts.len(), 1);
    }

    #[test]
    fn the_manifest_round_trips() {
        let mut accounts = Accounts::default();
        accounts.add(account("42", "ada"));
        accounts.add(account("7", "grace"));
        accounts.activate("42");
        let text = serde_json::to_string(&accounts).expect("serializes");
        let read: Accounts = serde_json::from_str(&text).expect("round-trips");
        assert_eq!(read, accounts);
        // A manifest written before this round has no fields at all.
        let empty: Accounts = serde_json::from_str("{}").expect("defaults");
        assert_eq!(empty.accounts.len(), 0);
        assert_eq!(empty.active, None);
    }
}
