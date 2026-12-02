//! Whether the last network call reached X.
//!
//! Every API call runs through `fetch::call_blocking`, which records whether a
//! failure was a transport failure (no route to X) or an answer (401, 429, WAF,
//! GraphQL): only the former means the client is offline. The shell reads this
//! to show its offline banner, and a change bumps an epoch the shell polls so
//! the banner appears and clears without a manual refresh.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static OFFLINE: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(0);
/// Set by the `XRS_OFFLINE` screenshot aid so a real answer cannot clear it.
static FORCED: AtomicBool = AtomicBool::new(false);

/// Whether the last completed call could not reach X.
pub fn is_offline() -> bool {
    OFFLINE.load(Ordering::Relaxed)
}

/// Bumps whenever the connectivity answer changes, so a poller can repaint.
pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Relaxed)
}

/// Forces the state for a screenshot run and holds it: real answers do not
/// clear it, so the banner can be inspected for a whole session.
pub fn force(offline: bool) {
    record(!offline);
    FORCED.store(true, Ordering::Relaxed);
}

/// Records whether a call reached X.
pub(crate) fn record(reached: bool) {
    if FORCED.load(Ordering::Relaxed) {
        return;
    }
    let offline = !reached;
    if OFFLINE.swap(offline, Ordering::Relaxed) != offline {
        EPOCH.fetch_add(1, Ordering::Relaxed);
        if offline {
            log::warn!("network unreachable; showing the offline banner");
        } else {
            log::info!("network reachable again");
        }
    }
}
