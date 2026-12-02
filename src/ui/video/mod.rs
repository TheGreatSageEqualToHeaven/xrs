//! Video playback support.

#[expect(
    unsafe_code,
    reason = "this isolated module wraps the dynamically loaded libmpv C ABI"
)]
pub mod mpv;
pub mod player;

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::{App, AppContext, Bounds, Entity, Keystroke, Pixels, Window};

use crate::data::Media;

use player::VideoPlayer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoShortcut {
    PlayPause,
    Mute,
    Seek(i64),
    Fullscreen,
}

fn shortcut_for_key(key: &str) -> Option<VideoShortcut> {
    Some(match key {
        "space" | "k" => VideoShortcut::PlayPause,
        "m" => VideoShortcut::Mute,
        "left" => VideoShortcut::Seek(-5_000),
        "right" => VideoShortcut::Seek(5_000),
        "f" => VideoShortcut::Fullscreen,
        _ => return None,
    })
}

/// Route only a focused player's keys before the timeline and viewer bindings.
pub(crate) fn handle_shortcut(key: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    if key.modifiers.alt || key.modifiers.control || key.modifiers.platform {
        return false;
    }
    let Some(action) = shortcut_for_key(&key.key) else {
        return false;
    };
    let player = crate::shell::media_viewer::shortcut_player(window, cx).or_else(|| {
        ACTIVE_PLAYER.with(|active| {
            active.borrow().as_ref().and_then(|(_, player)| {
                player
                    .read(cx)
                    .focus_handle()
                    .is_focused(window)
                    .then(|| player.clone())
            })
        })
    });
    player.is_some_and(|player| player.update(cx, |player, cx| player.shortcut(action, window, cx)))
}

/// How often the watchdog looks at the player's last sighting.
const WATCHDOG_TICK: Duration = Duration::from_millis(250);

/// How long the inline player may go unseen before it counts as off screen.
///
/// A playing cell touches the player on every frame it draws, so a second
/// without a touch means no frame painted it: the row was scrolled out of the
/// list's virtualised window, or the page it belongs to was left.
pub const OFF_SCREEN_AFTER: Duration = Duration::from_millis(1200);

thread_local! {
    static ACTIVE_PLAYER: RefCell<Option<(String, Entity<VideoPlayer>)>> = const { RefCell::new(None) };
    /// When the playing cell last drew itself.
    static LAST_SEEN: Cell<Instant> = Cell::new(Instant::now());
}

/// Whether a player last seen at `seen` has been off screen long enough to stop.
///
/// The player keeps going while the row that owns it is being painted; once a
/// scroll (or a route change) stops painting it for `grace`, it stops.
pub fn is_off_screen(seen: Instant, now: Instant, grace: Duration) -> bool {
    now.saturating_duration_since(seen) >= grace
}

/// Marks the playing cell as drawn this frame.
pub fn touch() {
    LAST_SEEN.with(|seen| seen.set(Instant::now()));
}

/// Whether a row is at least half inside the viewport.
///
/// Autoplay waits for a video's row to be mostly on screen, so a row peeking
/// over the fold does not start playing; the player then lives on the same
/// watchdog every other inline video uses.
pub fn is_mostly_visible(row: Bounds<Pixels>, viewport: Bounds<Pixels>) -> bool {
    let top = row.origin.y.max(viewport.origin.y);
    let bottom = (row.origin.y + row.size.height).min(viewport.origin.y + viewport.size.height);
    let visible = f32::from(bottom - top).max(0.0);
    let height = f32::from(row.size.height);
    height > 0.0 && visible / height >= 0.5
}

/// The playable URL the inline player owns, if one is running.
pub fn playing_url() -> Option<String> {
    ACTIVE_PLAYER.with(|active| active.borrow().as_ref().map(|(url, _)| url.clone()))
}

/// Returns the active inline player when the media URL matches.
pub fn active(url: &str) -> Option<Entity<VideoPlayer>> {
    ACTIVE_PLAYER.with(|active| {
        active
            .borrow()
            .as_ref()
            .and_then(|(active_url, player)| (active_url == url).then(|| player.clone()))
    })
}

/// Starts muted playback, for a row that plays itself.
pub fn start_muted(media: &Media, cx: &mut App) -> Result<Entity<VideoPlayer>> {
    start_with(media, true, cx)
}

/// Replaces any running player and starts the requested media.
pub fn start(media: &Media, cx: &mut App) -> Result<Entity<VideoPlayer>> {
    start_with(media, false, cx)
}

/// Starts playback, muting it when the row plays itself.
fn start_with(media: &Media, muted: bool, cx: &mut App) -> Result<Entity<VideoPlayer>> {
    mpv::Mpv::ensure_available()?;
    let url = media
        .playable_url()
        .ok_or_else(|| anyhow::anyhow!("media has no playable variant"))?
        .to_owned();
    let player = cx.new(|player_cx| VideoPlayer::new(media, muted, player_cx));
    register(url.clone(), player.clone());
    watch_for_scroll_off(cx, url);
    cx.refresh_windows();
    Ok(player)
}

/// Stops the player once nothing paints it any more, which is what scrolling
/// it out of the list's visible rows does.
fn watch_for_scroll_off(cx: &mut App, url: String) {
    touch();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(WATCHDOG_TICK).await;
            let Some(playing) = playing_url() else {
                return;
            };
            if playing != url {
                return;
            }
            let seen = LAST_SEEN.with(Cell::get);
            if is_off_screen(seen, Instant::now(), OFF_SCREEN_AFTER) {
                log::debug!("inline video scrolled off screen, stopping");
                cx.update(stop);
                return;
            }
        }
    })
    .detach();
}

/// Registers a player created by the full-window media viewer.
pub fn register(url: String, player: Entity<VideoPlayer>) {
    ACTIVE_PLAYER.with(|active| *active.borrow_mut() = Some((url, player)));
}

/// Stops the active player and releases its entity handle.
pub fn stop(cx: &mut App) {
    clear();
    cx.refresh_windows();
}

/// Clears active-player ownership without forcing another window refresh.
pub fn clear() {
    ACTIVE_PLAYER.with(|active| *active.borrow_mut() = None);
}

#[cfg(test)]
mod tests {
    use super::{
        OFF_SCREEN_AFTER, VideoShortcut, is_mostly_visible, is_off_screen, shortcut_for_key,
    };
    use gpui::{Bounds, point, px, size};
    use std::time::{Duration, Instant};

    #[test]
    fn the_requested_web_video_keys_map_to_player_actions() {
        for (key, action) in [
            ("space", VideoShortcut::PlayPause),
            ("k", VideoShortcut::PlayPause),
            ("m", VideoShortcut::Mute),
            ("left", VideoShortcut::Seek(-5_000)),
            ("right", VideoShortcut::Seek(5_000)),
            ("f", VideoShortcut::Fullscreen),
        ] {
            assert_eq!(shortcut_for_key(key), Some(action));
        }
        for key in ["j", "enter", "escape", "tab", "up", "down", "c", "p"] {
            assert_eq!(shortcut_for_key(key), None, "{key}");
        }
    }

    #[test]
    fn a_player_painted_this_frame_keeps_playing() {
        let now = Instant::now();
        assert!(!is_off_screen(now, now, OFF_SCREEN_AFTER));
        assert!(!is_off_screen(
            now,
            now + OFF_SCREEN_AFTER / 2,
            OFF_SCREEN_AFTER
        ));
    }

    #[test]
    fn only_a_mostly_visible_row_autoplays() {
        let viewport = Bounds::new(point(px(0.0), px(0.0)), size(px(600.0), px(800.0)));
        let row = |top: f32, height: f32| {
            Bounds::new(point(px(0.0), px(top)), size(px(600.0), px(height)))
        };
        assert!(
            is_mostly_visible(row(100.0, 200.0), viewport),
            "fully inside"
        );
        assert!(
            is_mostly_visible(row(700.0, 200.0), viewport),
            "half below the fold"
        );
        assert!(
            !is_mostly_visible(row(710.0, 200.0), viewport),
            "only 45% inside is not enough"
        );
        assert!(
            !is_mostly_visible(row(900.0, 200.0), viewport),
            "off screen"
        );
        assert!(
            !is_mostly_visible(row(0.0, 0.0), viewport),
            "an unmeasured row"
        );
    }

    #[test]
    fn a_player_left_unpainted_for_the_grace_stops() {
        let now = Instant::now();
        assert!(is_off_screen(now, now + OFF_SCREEN_AFTER, OFF_SCREEN_AFTER));
        assert!(is_off_screen(
            now,
            now + OFF_SCREEN_AFTER + Duration::from_millis(1),
            OFF_SCREEN_AFTER
        ));
    }
}
