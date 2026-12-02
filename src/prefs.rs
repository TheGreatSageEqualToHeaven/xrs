//! Persisted local preferences that have no server counterpart.
//!
//! Stored in `settings.json` in the data directory (`%LOCALAPPDATA%\xrs`, or
//! `$XRS_DATA_DIR` for an isolated screenshot run): the file is read once at
//! startup off the UI thread and rewritten off the UI thread after a toggle.
//! The UI reads the in-memory global, so a switch responds immediately even
//! when the write is still in flight.
//!
//! The reduce-motion switch tri-states: unset means "follow Windows", so the
//! value reported by `SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION)` is the
//! default until the person flips the switch. `gpui` applies the resolved value
//! through `App::set_reduce_motion`, which gates `with_animation`, animated
//! images and the SVG viewer.

use std::{fs, path::PathBuf, sync::Arc};

use gpui::{App, AppContext as _, Global, px};

use crate::ui::theme::{self as theme, ThemeChoice};
use log::{debug, warn};
use serde::{Deserialize, Serialize};

/// The settings this app keeps on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Accessibility: suppress non-essential motion. X's Android app stores
    /// the same switch under Settings > Accessibility > Reduce motion.
    /// `None` follows the Windows "Show animations" setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
    /// Video: play a timeline video inline, muted, once its row is mostly on
    /// screen. An unset choice defaults to on; reduce motion pauses autoplay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autoplay_videos: Option<bool>,
    /// Notifications: show the short confirmation toast after copying a post
    /// link or text. X has no equivalent switch; this is local to xrs.
    pub show_toasts: bool,
    /// Notifications: raise a Windows notification when the two-minute badge
    /// poll finds new notifications or messages and xrs is not the window in
    /// front. Local only; X has no desktop client to copy.
    pub notify_desktop: bool,
    /// Display: the palette xrs paints with. Unset means the app's dark
    /// default, so an older settings file keeps working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeChoice>,
    /// Search settings: hide sensitive content. Local only, and only for the
    /// viewer's own media: the account's real search safety switch lives on X
    /// (see the Search settings pane) and xrs never sends this with a query.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_sensitive: Option<bool>,
    /// Searches the person has run, newest first, for the search dropdown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_searches: Vec<String>,
    /// Emoji the person picked in the composer, newest first, for the picker's
    /// Recent tab. x-web keeps the same list in its browser storage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_emojis: Vec<String>,
    /// The emoji picker's locally preferred skin tone; unset means default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_skin_tone: Option<u8>,
    /// The window's last position and size, restored at the next launch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    /// The page zoom from Settings > Display or Ctrl+=, restored at startup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
    /// Isolated settings fixtures simulate the registry without touching it.
    #[serde(skip_serializing_if = "Option::is_none")]
    fixture_links: Option<bool>,
}

/// Where the window sat when the app last closed: screen coordinates, size and
/// whether it was maximized, plus the monitor it was on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// Left edge in screen coordinates.
    pub x: f32,
    /// Top edge in screen coordinates.
    pub y: f32,
    /// Width of the restore bounds.
    pub width: f32,
    /// Height of the restore bounds.
    pub height: f32,
    /// Whether the window was maximized (the bounds above are then the restore
    /// size the OS returns when it is un-maximized).
    #[serde(default)]
    pub maximized: bool,
    /// The monitor's persistent id (`PlatformDisplay::uuid`) as text, so a
    /// restart on a different desk opens where the rect was measured. Unset
    /// in a settings file written before this existed, and used only to pick
    /// the monitor: the rect relocates by overlap as before without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

/// One display as the restore path sees it: the persistent id (when the
/// platform can name it) and the usable rectangle in that display's logical
/// pixels, which is the space `WindowState` is stored in.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplaySlot {
    /// `PlatformDisplay::uuid()` as text; compared, never parsed.
    pub uuid: Option<String>,
    /// The usable area (`PlatformDisplay::visible_bounds`).
    pub bounds: gpui::Bounds<gpui::Pixels>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            reduce_motion: None,
            autoplay_videos: None,
            show_toasts: true,
            notify_desktop: true,
            theme: None,
            hide_sensitive: None,
            recent_searches: Vec::new(),
            recent_emojis: Vec::new(),
            emoji_skin_tone: None,
            window: None,
            zoom: None,
            fixture_links: None,
        }
    }
}

/// What the shell follows from Windows' accessibility settings, read at
/// startup and again whenever Windows reports a setting change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemLook {
    /// "Show animations in Windows" is off.
    pub reduce_motion: bool,
    /// A high-contrast scheme is on.
    pub high_contrast: bool,
    /// The scheme's window, text, highlight, highlight-text and button-face
    /// colours as COLORREF values (0x00BBGGRR), when high contrast is on.
    pub colors: [u32; 5],
    /// "Make text bigger" as a multiplier (1.0 is 100%).
    pub text_scale: f32,
    /// Windows' app theme is the light one (`AppsUseLightTheme`).
    pub apps_light: bool,
}

impl Default for SystemLook {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            high_contrast: false,
            colors: [0; 5],
            text_scale: 1.0,
            apps_light: false,
        }
    }
}

/// Windows' "Make text bigger" percentage as a multiplier. The slider runs
/// from 100% to 225%; anything outside that is clamped to its ends.
pub fn text_scale_from(percent: u32) -> f32 {
    percent.clamp(100, 225) as f32 / 100.0
}

/// App-global copy of the persisted preferences.
pub struct Prefs {
    preferences: Preferences,
    /// Windows' accessibility settings when they were last read; the motion
    /// default comes from here until the person flips the in-app switch.
    system: SystemLook,
    /// Bumped on every window change so a debounced save knows it is stale.
    window_generation: u64,
    /// Whether the settings file has been read; a window change before that
    /// only updates memory, and the load writes the merged result out.
    loaded: bool,
    save_generation: u64,
    written_generation: Arc<parking_lot::Mutex<u64>>,
}

impl Global for Prefs {}

/// The file name under the app's data directory.
const FILE_NAME: &str = "settings.json";

/// Installs the defaults, then reads the stored file off the UI thread.
pub fn init(cx: &mut App) {
    let system = aided(system::look());
    cx.set_global(Prefs {
        preferences: Preferences::default(),
        system,
        window_generation: 0,
        loaded: false,
        save_generation: 0,
        written_generation: Arc::default(),
    });
    cx.set_reduce_motion(resolve_reduce_motion(None, system.reduce_motion));
    apply_system(system);
    // Windows broadcasts WM_SETTINGCHANGE when "Show animations", high
    // contrast or "Make text bigger" changes; the window subclass flags it
    // and this slow tick re-reads the three, so no message plumbing reaches
    // the UI thread.
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(SETTINGS_TICK).await;
            if crate::win32::take_settings_changed() {
                cx.update(refresh_system);
            }
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let loaded = cx.background_spawn(async { load() }).await;
        cx.update(|cx| {
            if cx.has_global::<Prefs>() {
                // A bounds event during startup may already have recorded the
                // live window; keep it over the file's copy.
                let merged = {
                    let prefs = cx.global_mut::<Prefs>();
                    let live_window = prefs.preferences.window.clone();
                    prefs.preferences = loaded.clone();
                    prefs.preferences.window = live_window.or(loaded.window);
                    prefs.preferences.zoom = prefs.preferences.zoom.or(loaded.zoom);
                    prefs.loaded = true;
                    prefs.preferences.clone()
                };
                if merged.window.is_some() {
                    persist(cx, merged);
                }
                let resolved = reduce_motion(cx);
                cx.set_reduce_motion(resolved);
                // Restore the stored palette unless a screenshot run pinned
                // one. "Use device setting" resolves against Windows' app
                // theme, which the settings tick keeps current.
                if let Some(choice) = loaded.theme
                    && crate::dev_aid::aid("XRS_THEME").is_none()
                {
                    theme::set_kind(cx, resolve_choice(cx, choice));
                }
            }
        });
    })
    .detach();
}

/// Whether motion effects are turned off.
///
/// The stored switch wins; without one the Windows accessibility setting is
/// the default.
pub fn reduce_motion(cx: &App) -> bool {
    cx.try_global::<Prefs>().map_or_else(
        || cx.reduce_motion(),
        |prefs| resolve_reduce_motion(prefs.preferences.reduce_motion, prefs.system.reduce_motion),
    )
}

/// Screenshot aids, which never touch the machine's own settings.
///
/// `XRS_HIGH_CONTRAST=1` renders the high-contrast mapping from the live
/// scheme colours and `XRS_TEXT_SCALE=<percent>` pins "Make text bigger";
/// the in-app zoom still multiplies on top of the latter.
fn aided(mut look: SystemLook) -> SystemLook {
    if crate::dev_aid::aid("XRS_HIGH_CONTRAST").is_some_and(|value| value != "0") {
        look.high_contrast = true;
    }
    if let Some(percent) =
        crate::dev_aid::value("XRS_TEXT_SCALE").and_then(|value| value.trim().parse().ok())
    {
        look.text_scale = text_scale_from(percent);
    }
    // `XRS_DEVICE_THEME=light|dark` stands in for Windows' app theme, so a
    // "Use device setting" capture needs no change to the machine.
    if let Some(value) = crate::dev_aid::value("XRS_DEVICE_THEME") {
        look.apps_light = value.trim().eq_ignore_ascii_case("light");
    }
    look
}

/// Pushes a system read into the parts that live outside the prefs global.
fn apply_system(system: SystemLook) {
    crate::ui::tokens::set_text_scale(system.text_scale);
    theme::set_high_contrast(system.high_contrast.then_some(system.colors));
    crate::ui::tokens::set_high_contrast_ring(
        system
            .high_contrast
            .then_some(system.colors[2])
            .filter(|colour| *colour != 0),
    );
}

/// Re-reads Windows' accessibility settings after a `WM_SETTINGCHANGE`.
///
/// The stored reduce-motion switch still wins over the system value; a real
/// change elsewhere (high contrast, text scale) repaints every window.
pub fn refresh_system(cx: &mut App) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    // The screenshot aids stand in for the machine's settings, so a
    // WM_SETTINGCHANGE after startup (window creation and theme changes send
    // one) must not clear them: re-read through the same door as `init`.
    let look = aided(system::look());
    let (changed, theme_changed) = {
        let prefs = cx.global_mut::<Prefs>();
        let changed = prefs.system != look;
        let theme_changed = prefs.system.apps_light != look.apps_light;
        prefs.system = look;
        (changed, theme_changed)
    };
    if !changed {
        return;
    }
    apply_system(look);
    let reduced = reduce_motion(cx);
    cx.set_reduce_motion(reduced);
    // A "Use device setting" choice follows the app theme Windows just
    // reported, and the open web window takes the same night_mode through
    // `Request::Theme`; a pinned choice is left alone, and another setting's
    // change does not repaint the web page.
    if theme_changed
        && let Some(choice) = cx.global::<Prefs>().preferences.theme
        && choice.is_system()
    {
        let kind = choice.resolve(look.apps_light);
        theme::set_kind(cx, kind);
        crate::shell::webview::follow_theme(kind);
    }
    cx.refresh_windows();
}

/// How often the settings flag is drained: `WM_SETTINGCHANGE` arrives on the
/// window thread, so a slow tick is enough and costs one atomic swap.
const SETTINGS_TICK: std::time::Duration = std::time::Duration::from_millis(1000);

/// Whether the confirmation toast should appear.
pub fn show_toasts(cx: &App) -> bool {
    cx.try_global::<Prefs>()
        .is_none_or(|prefs| prefs.preferences.show_toasts)
}

/// Whether a background poll may raise a Windows notification (on unless the
/// person turned it off).
pub fn notify_desktop(cx: &App) -> bool {
    cx.try_global::<Prefs>()
        .is_none_or(|prefs| prefs.preferences.notify_desktop)
}

/// Stores the desktop-notification switch and persists it.
pub fn set_notify_desktop(cx: &mut App, on: bool) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.notify_desktop = on;
        prefs.preferences.clone()
    };
    persist(cx, preferences);
    cx.refresh_windows();
}

/// Search settings: hide sensitive content (on unless it was turned off).
/// Stored only; xrs never sends it with a query.
pub fn hide_sensitive(cx: &App) -> bool {
    cx.try_global::<Prefs>()
        .is_none_or(|prefs| prefs.preferences.hide_sensitive.unwrap_or(true))
}

/// Whether timeline videos may play themselves: the switch is on and the
/// interface is allowed motion at all.
pub fn autoplay_videos(cx: &App) -> bool {
    autoplay_videos_enabled(cx) && !reduce_motion(cx)
}

/// The saved switch, independent of whether reduced motion suppresses playback.
pub(crate) fn autoplay_videos_enabled(cx: &App) -> bool {
    resolve_autoplay(
        cx.try_global::<Prefs>()
            .and_then(|prefs| prefs.preferences.autoplay_videos),
    )
}

fn resolve_autoplay(stored: Option<bool>) -> bool {
    stored.unwrap_or(true)
}

/// Stores the autoplay switch and persists it.
pub fn set_autoplay_videos(cx: &mut App, on: bool) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.autoplay_videos = Some(on);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
    cx.refresh_windows();
}

/// Stores the reduce-motion switch, applies it at once and persists it.
pub fn set_reduce_motion(cx: &mut App, on: bool) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.reduce_motion = Some(on);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
    cx.set_reduce_motion(on);
    cx.refresh_windows();
}

/// Switches the palette and remembers the choice.
pub fn apply_theme(cx: &mut App, choice: ThemeChoice) {
    let kind = resolve_choice(cx, choice);
    theme::set_kind(cx, kind);
    set_theme(cx, choice);
    // A web window that is already open follows along: it takes the new
    // night_mode cookie and repaints the x.com page it is showing. With no
    // window open this does nothing.
    if !crate::service::fixtures_forced(cx) {
        crate::shell::webview::follow_theme(kind);
    }
}

/// The palette a choice paints with, resolved against Windows' app theme.
pub fn resolve_choice(cx: &App, choice: ThemeChoice) -> theme::ThemeKind {
    choice.resolve(system_light(cx))
}

/// Stores the theme choice without touching the live palette.
pub fn set_theme(cx: &mut App, choice: ThemeChoice) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.theme = Some(choice);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}

/// Stores the toast switch, applies it at once and persists it.
pub fn set_show_toasts(cx: &mut App, on: bool) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.show_toasts = on;
        prefs.preferences.clone()
    };
    persist(cx, preferences);
    cx.refresh_windows();
}

/// The link-handler switch in an isolated fixture, never in the registry.
pub(crate) fn fixture_links(cx: &App) -> bool {
    cx.try_global::<Prefs>()
        .and_then(|prefs| prefs.preferences.fixture_links)
        .unwrap_or_default()
}

/// Persists the simulated link-handler setting in the fixture's own file.
pub(crate) fn set_fixture_links(cx: &mut App, on: bool) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let prefs = cx.global_mut::<Prefs>();
    prefs.preferences.fixture_links = Some(on);
    let preferences = prefs.preferences.clone();
    persist(cx, preferences);
    cx.refresh_windows();
}

/// How many recent searches the dropdown keeps, like x-web requests.
const RECENT_SEARCHES_MAX: usize = 8;

/// The stored recent searches, newest first.
pub fn recent_searches(cx: &App) -> Vec<String> {
    cx.try_global::<Prefs>()
        .map(|prefs| prefs.preferences.recent_searches.clone())
        .unwrap_or_default()
}

/// Records `query` as the newest recent search and persists the list.
///
/// A repeat moves the query to the front instead of duplicating it, and the
/// list is capped so the dropdown stays short.
pub fn record_search(cx: &mut App, query: &str) {
    let query = query.trim();
    if query.is_empty() || !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        let searches = &mut prefs.preferences.recent_searches;
        searches.retain(|seen| !seen.eq_ignore_ascii_case(query));
        searches.insert(0, query.to_owned());
        searches.truncate(RECENT_SEARCHES_MAX);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}

/// Drops one search from the recents and persists the list.
pub fn forget_search(cx: &mut App, query: &str) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs
            .preferences
            .recent_searches
            .retain(|seen| seen != query);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}

/// Empties the recents and persists the list.
pub fn clear_searches(cx: &mut App) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.recent_searches.clear();
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}
/// How many emoji the picker's Recent tab remembers.
const RECENT_EMOJIS_MAX: usize = 24;

/// The stored recent emoji, newest first.
pub fn recent_emojis(cx: &App) -> Vec<String> {
    cx.try_global::<Prefs>()
        .map(|prefs| prefs.preferences.recent_emojis.clone())
        .unwrap_or_default()
}

/// The selected tone, or zero for the default yellow glyph.
pub fn emoji_skin_tone(cx: &App) -> usize {
    cx.try_global::<Prefs>()
        .and_then(|prefs| prefs.preferences.emoji_skin_tone)
        .map_or(0, |tone| usize::from(tone.min(5)))
}

/// Remembers the current tone on this device only.
pub fn set_emoji_skin_tone(tone: usize, cx: &mut App) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        prefs.preferences.emoji_skin_tone =
            u8::try_from(tone.min(5)).ok().filter(|tone| *tone != 0);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}

/// Records a picked emoji as the newest recent and persists the list.
pub fn record_emoji(cx: &mut App, emoji: &str) {
    if emoji.is_empty() || !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        let emoji = emoji.to_owned();
        prefs
            .preferences
            .recent_emojis
            .retain(|seen| *seen != emoji);
        prefs.preferences.recent_emojis.insert(0, emoji);
        prefs.preferences.recent_emojis.truncate(RECENT_EMOJIS_MAX);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}

/// How long after the last window change the state is written, so dragging a
/// window writes once instead of once per resize step.
const WINDOW_SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

/// The window's state right now, read from the live window: its rect, its
/// maximized flag and the monitor it sits on, identified the way a restart
/// can still recognise it (`PlatformDisplay::uuid`).
pub fn window_state(window: &gpui::Window, cx: &App) -> WindowState {
    let bounds = window.window_bounds();
    let rect = bounds.get_bounds();
    WindowState {
        x: f32::from(rect.origin.x),
        y: f32::from(rect.origin.y),
        width: f32::from(rect.size.width),
        height: f32::from(rect.size.height),
        maximized: matches!(bounds, gpui::WindowBounds::Maximized(_)),
        display: window
            .display(cx)
            .and_then(|display| display.uuid().ok())
            .map(|uuid| uuid.to_string()),
    }
}

/// Records the window's new geometry, writing it once it settles.
///
/// A screenshot run that pins the size with `XRS_WINDOW_SIZE` never stores its
/// own geometry, so a capture cannot resize the person's next launch.
pub fn remember_window(cx: &mut App, state: WindowState) {
    if crate::dev_aid::aid("XRS_WINDOW_SIZE").is_some() || !cx.has_global::<Prefs>() {
        return;
    }
    let (generation, loaded) = {
        let prefs = cx.global_mut::<Prefs>();
        if prefs.preferences.window.as_ref() == Some(&state) && prefs.loaded {
            return;
        }
        prefs.preferences.window = Some(state);
        prefs.window_generation = prefs.window_generation.wrapping_add(1);
        (prefs.window_generation, prefs.loaded)
    };
    if !loaded {
        // The load finishes with this value already in memory and writes it.
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(WINDOW_SAVE_DELAY).await;
        cx.update(|cx| {
            let preferences = {
                let prefs = cx.try_global::<Prefs>()?;
                if prefs.window_generation != generation {
                    return None;
                }
                Some(prefs.preferences.clone())
            };
            if let Some(preferences) = preferences {
                persist(cx, preferences);
            }
            Some(())
        });
    })
    .detach();
}

/// The stored window state, read before the window opens.
pub fn saved_window() -> Option<WindowState> {
    load().window
}

/// The stored page zoom, read before the first frame paints.
pub fn saved_zoom() -> Option<f32> {
    load().zoom
}

/// The stored palette, read before the first frame paints.
pub fn saved_theme() -> Option<ThemeChoice> {
    load().theme
}

/// The theme choice in force: the stored one, or Dark for a fresh profile.
pub fn theme_choice(cx: &App) -> ThemeChoice {
    cx.try_global::<Prefs>()
        .and_then(|prefs| prefs.preferences.theme)
        .unwrap_or(ThemeChoice::Dark)
}

/// Whether Windows' app theme is the light one (`AppsUseLightTheme`).
fn system_light(cx: &App) -> bool {
    cx.try_global::<Prefs>()
        .is_some_and(|prefs| prefs.system.apps_light)
}

/// Stores the page zoom and persists it at once (the change is user-driven
/// and rare, so the debounce the window uses would only delay it).
pub fn set_zoom(cx: &mut App, factor: f32) {
    if !cx.has_global::<Prefs>() {
        return;
    }
    let preferences = {
        let prefs = cx.global_mut::<Prefs>();
        if prefs.preferences.zoom == Some(factor) {
            return;
        }
        prefs.preferences.zoom = Some(factor);
        prefs.preferences.clone()
    };
    persist(cx, preferences);
}

/// The bounds to open with, clamped into a visible display.
///
/// `displays` are the displays' usable rectangles; a state saved on a monitor
/// that is gone now is pulled back onto the nearest one, and a size saved on a
/// larger screen shrinks to fit.
pub fn restored_bounds(
    saved: Option<WindowState>,
    displays: &[DisplaySlot],
    min_size: gpui::Size<gpui::Pixels>,
) -> Option<gpui::WindowBounds> {
    let state = saved.filter(|state| state.width > 0.0 && state.height > 0.0)?;
    let display = display_for(&state, displays)?.bounds;
    let width = px(state.width).max(min_size.width).min(display.size.width);
    let height = px(state.height)
        .max(min_size.height)
        .min(display.size.height);
    let size = (width, height);
    let max_x = (display.origin.x + display.size.width - width).max(display.origin.x);
    let max_y = (display.origin.y + display.size.height - height).max(display.origin.y);
    let origin = (
        px(state.x).max(display.origin.x).min(max_x),
        px(state.y).max(display.origin.y).min(max_y),
    );
    let bounds = gpui::Bounds {
        origin: gpui::point(origin.0, origin.1),
        size: gpui::size(size.0, size.1),
    };
    Some(if state.maximized {
        gpui::WindowBounds::Maximized(bounds)
    } else {
        gpui::WindowBounds::Windowed(bounds)
    })
}

/// The display a saved window belongs on.
///
/// The monitor it recorded wins when that monitor is still attached, because
/// the stored rect is in that monitor's logical pixels: converting it back
/// with another monitor's scale is what put a window in the wrong place on a
/// mixed-DPI desk. Without a match the old rules apply: the display holding
/// the window's centre, else the one it overlaps most, else the first.
pub fn display_for<'a>(
    state: &WindowState,
    displays: &'a [DisplaySlot],
) -> Option<&'a DisplaySlot> {
    if let Some(saved) = state.display.as_deref()
        && let Some(slot) = displays
            .iter()
            .find(|slot| slot.uuid.as_deref() == Some(saved))
    {
        return Some(slot);
    }
    let centre = gpui::point(
        px(state.x) + px(state.width) * 0.5,
        px(state.y) + px(state.height) * 0.5,
    );
    let holds = |slot: &&DisplaySlot| {
        let area = slot.bounds;
        centre.x >= area.origin.x
            && centre.x < area.origin.x + area.size.width
            && centre.y >= area.origin.y
            && centre.y < area.origin.y + area.size.height
    };
    if let Some(slot) = displays.iter().find(holds) {
        return Some(slot);
    }
    let window = gpui::Bounds {
        origin: gpui::point(px(state.x), px(state.y)),
        size: gpui::size(px(state.width), px(state.height)),
    };
    let overlap = |slot: &DisplaySlot| {
        let area = slot.bounds;
        let width = (window.origin.x + window.size.width).min(area.origin.x + area.size.width)
            - window.origin.x.max(area.origin.x);
        let height = (window.origin.y + window.size.height).min(area.origin.y + area.size.height)
            - window.origin.y.max(area.origin.y);
        if f32::from(width) > 0.0 && f32::from(height) > 0.0 {
            f32::from(width) * f32::from(height)
        } else {
            0.0
        }
    };
    displays
        .iter()
        .max_by(|left, right| overlap(left).total_cmp(&overlap(right)))
        .or_else(|| displays.first())
}

/// Resolves the effective switch: an explicit choice, else the system default.
fn resolve_reduce_motion(stored: Option<bool>, system_reduce_motion: bool) -> bool {
    stored.unwrap_or(system_reduce_motion)
}

/// Writes the preferences off the UI thread.
fn persist(cx: &mut App, preferences: Preferences) {
    let prefs = cx.global_mut::<Prefs>();
    prefs.save_generation = prefs.save_generation.saturating_add(1);
    let generation = prefs.save_generation;
    let written = Arc::clone(&prefs.written_generation);
    cx.background_spawn(async move {
        // Keyboard edits can enqueue several different snapshots in one frame.
        // A job that starts late must not write over a newer choice.
        let mut written = written.lock();
        if !accept_save(&mut written, generation) {
            return;
        }
        if let Err(error) = save(preferences) {
            warn!("failed to save preferences: {error:#}");
        }
    })
    .detach();
}

fn accept_save(last: &mut u64, generation: u64) -> bool {
    if generation <= *last {
        return false;
    }
    *last = generation;
    true
}

/// The preferences file, next to the session fallback in the data directory
/// (`XRS_DATA_DIR` when a screenshot run isolates its state).
fn settings_path() -> PathBuf {
    crate::paths::data_path(FILE_NAME)
}

/// Reads the stored preferences; a missing or malformed file is the default.
fn load() -> Preferences {
    let path = settings_path();
    match crate::paths::read_small(&path) {
        Ok(bytes) => parse(&bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Preferences::default(),
        Err(error) => {
            warn!("failed to read {}: {error}", path.display());
            Preferences::default()
        }
    }
}

/// Writes the preferences, creating the data directory when needed.
fn save(preferences: Preferences) -> anyhow::Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, encode(preferences))?;
    debug!("preferences saved");
    Ok(())
}

/// The on-disk JSON form, pretty-printed so the file is readable by hand.
fn encode(preferences: Preferences) -> String {
    serde_json::to_string_pretty(&preferences).unwrap_or_default()
}

/// Parses the on-disk JSON, falling back to the defaults when it is not.
fn parse(bytes: &[u8]) -> Preferences {
    serde_json::from_slice(bytes).unwrap_or_else(|error| {
        warn!("ignoring malformed settings file: {error}");
        Preferences::default()
    })
}

#[cfg(test)]
mod native_settings_tests {
    use super::{Preferences, ThemeChoice, accept_save, encode, parse};

    #[test]
    fn local_preference_choices_round_trip_together() {
        let choices = Preferences {
            reduce_motion: Some(true),
            autoplay_videos: Some(false),
            show_toasts: false,
            notify_desktop: false,
            theme: Some(ThemeChoice::Dim),
            zoom: Some(1.25),
            fixture_links: Some(true),
            ..Preferences::default()
        };
        assert_eq!(parse(encode(choices.clone()).as_bytes()), choices);
    }

    #[test]
    fn out_of_order_writes_cannot_revert_the_latest_choice() {
        let mut last = 0;
        assert!(accept_save(&mut last, 3));
        assert!(!accept_save(&mut last, 2));
        assert!(!accept_save(&mut last, 3));
        assert!(accept_save(&mut last, 4));
        assert_eq!(last, 4);
    }
}

#[cfg(test)]
mod window_tests {
    use super::{DisplaySlot, WindowState, display_for, encode, parse, restored_bounds};
    use gpui::{Bounds, WindowBounds, point, px, size};

    /// A display with the given usable rect; `uuid` is the persistent id
    /// the restore path compares.
    fn display(x: f32, y: f32, width: f32, height: f32) -> DisplaySlot {
        DisplaySlot {
            uuid: None,
            bounds: Bounds {
                origin: point(px(x), px(y)),
                size: size(px(width), px(height)),
            },
        }
    }

    /// The same with the platform's persistent id.
    fn named(uuid: &str, x: f32, y: f32, width: f32, height: f32) -> DisplaySlot {
        DisplaySlot {
            uuid: Some(uuid.to_owned()),
            ..display(x, y, width, height)
        }
    }

    fn state(x: f32, y: f32, width: f32, height: f32, maximized: bool) -> WindowState {
        WindowState {
            x,
            y,
            width,
            height,
            maximized,
            display: None,
        }
    }

    #[test]
    fn a_saved_window_reopens_where_it_was() {
        let displays = [display(0.0, 0.0, 1920.0, 1080.0)];
        let restored = restored_bounds(
            Some(state(200.0, 120.0, 1280.0, 900.0, false)),
            &displays,
            size(px(360.0), px(600.0)),
        )
        .expect("restored");
        let WindowBounds::Windowed(bounds) = restored else {
            panic!("expected a windowed restore, got {restored:?}");
        };
        assert_eq!(bounds.origin, point(px(200.0), px(120.0)));
        assert_eq!(bounds.size, size(px(1280.0), px(900.0)));
    }

    #[test]
    fn repeated_reopens_keep_the_normal_rect_in_both_window_states() {
        let displays = [named("primary", 0.0, 0.0, 1920.0, 1080.0)];
        let min = size(px(360.0), px(500.0));
        for maximized in [false, true] {
            let mut expected = state(220.0, 120.0, 1036.0, 785.0, maximized);
            expected.display = displays[0].uuid.clone();
            let mut saved = expected.clone();
            for _ in 0..10 {
                let json = encode(super::Preferences {
                    window: Some(saved),
                    ..super::Preferences::default()
                });
                let reloaded = parse(json.as_bytes()).window;
                assert_eq!(reloaded.as_ref(), Some(&expected));
                let restored = restored_bounds(reloaded, &displays, min).expect("restored");
                let rect = restored.get_bounds();
                saved = state(
                    rect.origin.x.into(),
                    rect.origin.y.into(),
                    rect.size.width.into(),
                    rect.size.height.into(),
                    matches!(restored, WindowBounds::Maximized(_)),
                );
                saved.display = displays[0].uuid.clone();
                assert_eq!(saved, expected);
            }
        }
    }

    #[test]
    fn a_window_from_a_vanished_monitor_is_pulled_back_into_view() {
        // Saved on a monitor to the right that is no longer connected.
        let displays = [display(0.0, 0.0, 1920.0, 1080.0)];
        let restored = restored_bounds(
            Some(state(2400.0, 200.0, 1000.0, 800.0, false)),
            &displays,
            size(px(360.0), px(600.0)),
        )
        .expect("restored");
        let WindowBounds::Windowed(bounds) = restored else {
            panic!("expected a windowed restore");
        };
        // Fully visible: right edge inside 1920, bottom edge inside 1080.
        assert_eq!(bounds.origin.x + bounds.size.width, px(1920.0));
        assert_eq!(bounds.origin.y, px(200.0));
    }

    #[test]
    fn a_maximized_window_restores_its_state_and_a_minimum_size_holds() {
        let displays = [display(0.0, 0.0, 1920.0, 1080.0)];
        let restored = restored_bounds(
            Some(state(0.0, 0.0, 120.0, 80.0, true)),
            &displays,
            size(px(360.0), px(600.0)),
        )
        .expect("restored");
        let WindowBounds::Maximized(bounds) = restored else {
            panic!("expected a maximized restore");
        };
        assert_eq!(bounds.size, size(px(360.0), px(600.0)));
        // No saved state at all: the caller keeps its default.
        assert!(restored_bounds(None, &displays, size(px(360.0), px(600.0))).is_none());
    }

    #[test]
    fn a_five_hundred_tall_window_restores_at_five_hundred() {
        // The window floor is the 360x500 token; a rect saved at the floor
        // must come back at 500 rather than being clamped anywhere else.
        let displays = [display(0.0, 0.0, 1920.0, 1080.0)];
        let min = size(px(360.0), px(500.0));
        let restored = restored_bounds(
            Some(state(100.0, 100.0, 900.0, 500.0, false)),
            &displays,
            min,
        )
        .expect("restored");
        let WindowBounds::Windowed(bounds) = restored else {
            panic!("expected a windowed restore");
        };
        assert_eq!(bounds.origin, point(px(100.0), px(100.0)));
        assert_eq!(bounds.size, size(px(900.0), px(500.0)));
        // Below the floor it clamps up to 500; above it, the saved size wins.
        let below = restored_bounds(
            Some(state(100.0, 100.0, 900.0, 400.0, false)),
            &displays,
            min,
        )
        .expect("restored");
        let WindowBounds::Windowed(bounds) = below else {
            panic!("expected a windowed restore");
        };
        assert_eq!(bounds.size.height, px(500.0));
        let above = restored_bounds(
            Some(state(100.0, 100.0, 900.0, 640.0, false)),
            &displays,
            min,
        )
        .expect("restored");
        let WindowBounds::Windowed(bounds) = above else {
            panic!("expected a windowed restore");
        };
        assert_eq!(bounds.size.height, px(640.0));
    }

    #[test]
    fn a_saved_monitor_wins_even_when_the_rect_says_otherwise() {
        // The rect was stored in the second monitor's logical pixels; the
        // centre test alone would put it on the primary, so the uuid decides.
        let displays = [
            named("primary", 0.0, 0.0, 1280.0, 720.0),
            named("side", 1280.0, 0.0, 1920.0, 1080.0),
        ];
        let mut saved = state(1300.0, 40.0, 900.0, 700.0, false);
        saved.display = Some("side".to_owned());
        let chosen = display_for(&saved, &displays).expect("a display");
        assert_eq!(chosen.uuid.as_deref(), Some("side"));
        // With the rect on the primary and the uuid still naming the side
        // monitor, the uuid keeps the window where it was measured.
        let mut moved = state(100.0, 40.0, 900.0, 700.0, false);
        moved.display = Some("side".to_owned());
        let chosen = display_for(&moved, &displays).expect("a display");
        assert_eq!(chosen.uuid.as_deref(), Some("side"));
    }

    #[test]
    fn a_snapped_restore_uses_the_new_monitors_logical_work_area() {
        // A 1920x1080 display at 150% exposes a 1280x720 work area to GPUI.
        // Restore a half-width rect at its right edge without applying DPI a
        // second time. A taskbar also shortened the work area by 32 points.
        let displays = [
            named("normal", 0.0, 0.0, 1920.0, 1080.0),
            named("dense", 1920.0, 0.0, 1280.0, 688.0),
        ];
        let min = size(px(360.0), px(480.0));
        for maximized in [false, true] {
            let mut saved = state(2560.0, 0.0, 640.0, 720.0, maximized);
            saved.display = Some("dense".to_owned());
            let restored = restored_bounds(Some(saved), &displays, min).expect("restorable");
            assert_eq!(matches!(restored, WindowBounds::Maximized(_)), maximized);
            let bounds = restored.get_bounds();
            assert_eq!(bounds.origin, point(px(2560.0), px(0.0)));
            assert_eq!(bounds.size, size(px(640.0), px(688.0)));
        }
    }

    #[test]
    fn a_missing_monitor_falls_back_to_the_old_rules() {
        // The uuid names a monitor that is gone: the centre picks the one
        // that holds it, exactly as it did before the id was stored.
        let displays = [
            named("primary", 0.0, 0.0, 1280.0, 720.0),
            named("side", 1280.0, 0.0, 1920.0, 1080.0),
        ];
        let mut saved = state(1400.0, 40.0, 900.0, 700.0, false);
        saved.display = Some("unplugged".to_owned());
        let chosen = display_for(&saved, &displays).expect("a display");
        assert_eq!(chosen.uuid.as_deref(), Some("side"));
        // And a settings file written before the field existed still loads.
        let old = serde_json::json!({
            "window": { "x": 1400.0, "y": 40.0, "width": 900.0, "height": 700.0 }
        });
        let parsed = parse(old.to_string().as_bytes());
        let window = parsed.window.expect("window state");
        assert_eq!(window.display, None);
    }

    #[test]
    fn the_desktop_notification_switch_defaults_on_and_round_trips() {
        // A settings file written before the switch existed reads as on, the
        // same default a fresh install gets.
        let bare = serde_json::json!({ "show_toasts": true });
        assert!(parse(bare.to_string().as_bytes()).notify_desktop);
        let preferences = super::Preferences {
            notify_desktop: false,
            ..super::Preferences::default()
        };
        assert!(!parse(encode(preferences).as_bytes()).notify_desktop);
    }

    #[test]
    fn the_settings_file_round_trips_the_window_state() {
        let preferences = super::Preferences {
            window: Some(state(12.0, 34.0, 1280.0, 900.0, true)),
            ..super::Preferences::default()
        };
        let restored = parse(encode(preferences.clone()).as_bytes());
        assert_eq!(restored.window, preferences.window);
        // Older files without the field still load.
        let mut bare = serde_json::json!({ "show_toasts": true });
        assert_eq!(parse(bare.to_string().as_bytes()).window, None);
        bare["window"] = serde_json::json!({ "x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0 });
        assert_eq!(
            parse(bare.to_string().as_bytes()).window,
            Some(state(0.0, 0.0, 10.0, 10.0, false))
        );
    }
}

/// Reads Windows' accessibility settings; other platforms default to motion.
#[cfg(windows)]
mod system {
    use windows_sys::Win32::Graphics::Gdi::{
        COLOR_BTNFACE, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
        GetSysColor,
    };
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
    };

    /// `HIGHCONTRASTW` as `SPI_GETHIGHCONTRAST` writes it.
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }

    /// The `HCF_HIGHCONTRASTON` bit of `HIGHCONTRASTW.dwFlags`.
    const HIGH_CONTRAST_ON: u32 = 1;

    /// The three accessibility settings the shell follows, in one read.
    #[expect(
        unsafe_code,
        reason = "SystemParametersInfoW, GetSysColor and RegGetValueW have no safe wrappers"
    )]
    pub fn look() -> super::SystemLook {
        let mut high = HighContrast {
            size: u32::try_from(size_of::<HighContrast>()).unwrap_or(0),
            flags: 0,
            scheme: std::ptr::null_mut(),
        };
        // SAFETY: SPI_GETHIGHCONTRAST writes one HIGHCONTRASTW into the live
        // local and keeps no pointer to it.
        let read = unsafe {
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, high.size, (&raw mut high).cast(), 0)
        };
        let high_contrast = read != 0 && high.flags & HIGH_CONTRAST_ON != 0;
        // The scheme colours are always read (they are the classic colours
        // when no scheme is on), so the `XRS_HIGH_CONTRAST` aid can show the
        // mapping without touching the machine's settings.
        let colors = {
            // SAFETY: GetSysColor only reads a system colour by index.
            unsafe {
                [
                    GetSysColor(COLOR_WINDOW),
                    GetSysColor(COLOR_WINDOWTEXT),
                    GetSysColor(COLOR_HIGHLIGHT),
                    GetSysColor(COLOR_HIGHLIGHTTEXT),
                    // Chromium paints a forced-colours scrollbar's track with
                    // the button face, not the window.
                    GetSysColor(COLOR_BTNFACE),
                ]
            }
        };
        super::SystemLook {
            reduce_motion: animations_disabled(),
            high_contrast,
            colors,
            text_scale: text_scale(),
            apps_light: apps_use_light(),
        }
    }

    /// Whether Windows' app theme is the light one
    /// (`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`,
    /// `AppsUseLightTheme`; absent means lights-out).
    #[expect(
        unsafe_code,
        reason = "RegGetValueW has no safe wrapper; it fills one DWORD out-parameter"
    )]
    fn apps_use_light() -> bool {
        let wide =
            |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
        let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let value = wide("AppsUseLightTheme");
        let mut light: u32 = 0;
        let mut size = u32::try_from(size_of::<u32>()).unwrap_or(0);
        // SAFETY: RegGetValueW writes at most `size` bytes into the live local
        // and keeps no pointer to it.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut light).cast(),
                &raw mut size,
            )
        };
        status == 0 && light == 1
    }

    /// Windows' "Make text bigger" percentage as a multiplier.
    #[expect(
        unsafe_code,
        reason = "RegGetValueW has no safe wrapper; it fills one DWORD out-parameter"
    )]
    fn text_scale() -> f32 {
        let wide =
            |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
        let key = wide("Software\\Microsoft\\Accessibility");
        let value = wide("TextScaleFactor");
        let mut percent: u32 = 100;
        let mut size = u32::try_from(size_of::<u32>()).unwrap_or(0);
        // SAFETY: RegGetValueW writes at most `size` bytes into the live local
        // and keeps no pointer to it.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut percent).cast(),
                &raw mut size,
            )
        };
        if status != 0 {
            return 1.0;
        }
        super::text_scale_from(percent)
    }

    /// Whether "Show animations in Windows" is off (Settings > Accessibility >
    /// Visual effects > Animation effects).
    #[expect(
        unsafe_code,
        reason = "SystemParametersInfoW has no safe wrapper; it fills one BOOL out-parameter"
    )]
    pub fn animations_disabled() -> bool {
        // Documentation defaults to animations on when the query fails, which
        // matches Windows' own default.
        let mut animations: i32 = 1;
        // SAFETY: pvparam points at a live, local BOOL that
        // SPI_GETCLIENTAREAANIMATION writes exactly once; no pointers are kept
        // after the call.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&raw mut animations).cast(),
                0,
            )
        };
        ok != 0 && animations == 0
    }
}

/// Non-Windows builds have no system accessibility switches to consult.
#[cfg(not(windows))]
mod system {
    /// Keeps motion on, so the stored preference is the only switch.
    pub fn animations_disabled() -> bool {
        false
    }

    /// No high-contrast scheme and no text scaling off Windows.
    pub fn look() -> super::SystemLook {
        super::SystemLook::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Preferences, encode, parse, resolve_autoplay, resolve_reduce_motion};
    use crate::ui::theme::ThemeChoice;

    #[test]
    fn a_stored_switch_is_read_back() {
        assert_eq!(
            parse(br#"{"reduce_motion": true}"#).reduce_motion,
            Some(true)
        );
        assert_eq!(
            parse(br#"{"reduce_motion": false}"#).reduce_motion,
            Some(false)
        );
    }

    #[test]
    fn missing_fields_and_broken_files_fall_back_to_the_defaults() {
        assert_eq!(parse(b"{}"), Preferences::default());
        assert_eq!(parse(b"not json"), Preferences::default());
        assert_eq!(parse(br#"{"reduce_motion": true"#), Preferences::default());
        assert!(parse(b"{}").show_toasts, "toasts are on by default");
    }

    #[test]
    fn autoplay_defaults_on_without_replacing_a_stored_choice() {
        assert!(resolve_autoplay(Preferences::default().autoplay_videos));
        assert!(resolve_autoplay(parse(b"{}").autoplay_videos));
        for on in [false, true] {
            let prefs = parse(format!(r#"{{"autoplay_videos":{on}}}"#).as_bytes());
            assert_eq!(prefs.autoplay_videos, Some(on));
            let reloaded = parse(encode(prefs).as_bytes());
            assert_eq!(reloaded.autoplay_videos, Some(on));
            assert_eq!(resolve_autoplay(reloaded.autoplay_videos), on);
        }
    }

    #[test]
    fn a_stored_theme_choice_round_trips() {
        // The file keeps the palette names and gains "System" for the
        // device-following choice.
        for (json, expected) in [
            (&br#"{"theme":"Light"}"#[..], ThemeChoice::Light),
            (&br#"{"theme":"Dim"}"#[..], ThemeChoice::Dim),
            (&br#"{"theme":"Dark"}"#[..], ThemeChoice::Dark),
            (&br#"{"theme":"System"}"#[..], ThemeChoice::System),
        ] {
            assert_eq!(parse(json).theme, Some(expected));
        }
        // No stored choice keeps the old default (Dark) rather than System.
        assert_eq!(parse(b"{}").theme, None);
    }

    #[test]
    fn the_text_scale_slider_maps_to_a_multiplier() {
        // Windows' "Make text bigger" runs 100% to 225%; anything else is
        // clamped to the slider's ends.
        assert_eq!(super::text_scale_from(100), 1.0);
        assert_eq!(super::text_scale_from(150), 1.5);
        assert_eq!(super::text_scale_from(225), 2.25);
        assert_eq!(super::text_scale_from(80), 1.0);
        assert_eq!(super::text_scale_from(400), 2.25);
    }

    #[test]
    fn windows_decides_motion_until_the_person_does() {
        // The value `prefs::init` hands to `App::set_reduce_motion`, which is
        // what gpui's `with_animation` reads: with no stored choice Windows'
        // "Show animations" decides, and either stored value overrides it.
        // `true` means reduce, so motion is off.
        for system in [false, true] {
            assert_eq!(resolve_reduce_motion(None, system), system);
            assert!(!resolve_reduce_motion(Some(false), system));
            assert!(resolve_reduce_motion(Some(true), system));
        }
    }

    #[test]
    fn an_unset_switch_follows_the_system_setting() {
        assert!(resolve_reduce_motion(None, true));
        assert!(!resolve_reduce_motion(None, false));
        assert!(!resolve_reduce_motion(Some(false), true));
        assert!(resolve_reduce_motion(Some(true), false));
    }

    #[test]
    fn encoded_output_parses_back_to_the_same_values() {
        let preferences = Preferences {
            autoplay_videos: None,
            reduce_motion: Some(true),
            show_toasts: false,
            notify_desktop: false,
            theme: Some(ThemeChoice::Dim),
            hide_sensitive: Some(false),
            recent_searches: vec![String::from("rust"), String::from("#gpui")],
            recent_emojis: vec![String::from("\u{1f600}")],
            emoji_skin_tone: Some(3),
            window: None,
            zoom: None,
            fixture_links: None,
        };
        assert_eq!(parse(encode(preferences.clone()).as_bytes()), preferences);
    }

    #[test]
    fn recent_searches_survive_a_round_trip() {
        let preferences = Preferences {
            recent_searches: vec![String::from("gpui")],
            ..Preferences::default()
        };
        assert_eq!(
            parse(encode(preferences).as_bytes()).recent_searches,
            vec![String::from("gpui")]
        );
    }

    #[test]
    fn an_unset_motion_switch_is_left_out_of_the_file() {
        let encoded = encode(Preferences::default());
        assert!(
            !encoded.contains("reduce_motion"),
            "an unset switch must keep following the system setting: {encoded}"
        );
    }
}
