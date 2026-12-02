//! The reset instant of the last "too many requests" (429) answer.
//!
//! X answers a rate-limited request with HTTP 429 and an `x-rate-limit-reset`
//! header (an epoch second), which `ApiError::RateLimit` spells out in its
//! message. Every blocking call records it here on the way out of
//! `fetch::call_blocking`, so the shared error state can count down to the
//! moment a Retry may run again and the shell can repaint once per second
//! while it does. Nothing is retried automatically: asking again before the
//! reset only burns another 429.

use std::sync::atomic::{AtomicU64, Ordering};

/// The reset instant of the last 429, in epoch seconds; 0 means none is known.
static RESET: AtomicU64 = AtomicU64::new(0);

/// Seconds since the Unix epoch, the clock the reset header counts in.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The epoch second X said a rate-limited request may be retried after.
///
/// The latest answer wins: a newer 429 carries the reset that matters now,
/// and each page's own countdown is built from its own failure message, so
/// this stored instant only tells the shell that *something* is counting down.
pub fn reset() -> Option<u64> {
    match RESET.load(Ordering::Relaxed) {
        0 => None,
        secs => Some(secs),
    }
}

/// Records the reset instant of a 429.
pub(crate) fn note(reset: u64) {
    if reset > 0 {
        RESET.store(reset, Ordering::Relaxed);
    }
}

/// The reset second a failure message names, if any.
///
/// `ApiError::RateLimit` displays as "X rate limit exceeded; reset at
/// <epoch>", so the status layer can tell a rate limit from any other failure
/// without a typed error reaching every page. A message whose reset is missing
/// or unparsable is a plain failure.
pub fn reset_in(message: &str) -> Option<u64> {
    let (_, rest) = message.rsplit_once("reset at ")?;
    rest.trim().parse().ok()
}

/// How long the stored rate limit still holds, counting a passed reset as
/// zero. `None` when no 429 has been seen this run.
pub fn seconds_left(now: u64) -> Option<u64> {
    reset().map(|reset| reset.saturating_sub(now))
}

/// How long the simulated 429 holds, in seconds: x-web's shortest window.
const AID_SECS: u64 = 90;

/// The reset instant a simulated 429 names, counted from `now`.
///
/// `XRS_RATE_LIMIT_SECS` shortens it so a capture can watch the pill turn
/// live; the default is long enough that a shot shows the countdown.
pub(crate) fn aid_reset(now: u64) -> u64 {
    let secs = crate::dev_aid::value("XRS_RATE_LIMIT_SECS")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(AID_SECS);
    now + secs
}

/// The failure message `ApiError::RateLimit` prints for a reset instant, so a
/// simulated 429 reads exactly like X's own.
pub(crate) fn message(reset: u64) -> String {
    crate::api::ApiError::RateLimit {
        reset: reset.to_string(),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::{message, reset_in, seconds_left};

    #[test]
    fn a_rate_limit_message_carries_its_reset_second() {
        // The shape ApiError::RateLimit displays, with the reset header's epoch.
        assert_eq!(reset_in(&message(1_796_036_036)), Some(1_796_036_036));
        assert_eq!(
            reset_in("X rate limit exceeded; reset at 1796036036"),
            Some(1_796_036_036)
        );
        // Other failures, and a limit whose header was missing, are plain.
        assert_eq!(reset_in("not signed in"), None);
        assert_eq!(reset_in("X rate limit exceeded; reset at unknown"), None);
    }

    #[test]
    fn a_noted_limit_counts_down_to_its_reset() {
        // The store is process-wide; no other test writes it, so this one can
        // pin both ends of the countdown.
        super::note(1_796_036_036);
        assert_eq!(super::reset(), Some(1_796_036_036));
        assert_eq!(seconds_left(1_796_036_000), Some(36));
        assert_eq!(seconds_left(1_796_036_036), Some(0));
        assert_eq!(seconds_left(1_796_036_037), Some(0));
    }
}
