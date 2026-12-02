//! xrs: a native X client built on GPUI.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Pal is a Copy palette of eighteen colours (288 bytes) threaded by value
// through every UI call. Taking it by reference would touch hundreds of call
// sites for no gain - it is copied anyway - so the size lint is off crate-wide.
#![expect(
    clippy::large_types_passed_by_value,
    reason = "Pal is a small Copy palette passed by value throughout the UI"
)]

mod api;
mod app;
mod app_icon;
mod auth;
#[expect(
    dead_code,
    reason = "models are only partly consumed by the fixture UI so far"
)]
mod data;
mod desktop;
mod dev_aid;
mod images;
mod logging;
mod paths;
mod prefs;
mod protocol;
mod service;
#[expect(
    unsafe_code,
    reason = "the one unsafe module: WinRT share via raw COM pointers"
)]
mod share;
mod shell;
mod single_instance;

/// The shell identity the taskbar groups this process under and the id its
/// toasts are attributed to. Fixed, so the pinned icon, the thumbnail and the
/// notification header all agree.
pub(crate) const APP_USER_MODEL_ID: &str = "xrs.desktop";
mod toast;
mod ui;
mod win32;

use gpui::{
    App, AppContext, Bounds, Context, DisplayId, Entity, IntoElement, Render, SharedString, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Routes panics through the logger and leaves a crash marker the next launch
/// turns into a toast; a release build also shows a native alert, because a
/// window-subsystem process that unwinds out of the event loop otherwise just
/// disappears.
fn install_panic_logging() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}");
        write_crash_marker(info);
        if !cfg!(debug_assertions) {
            win32::message_box(
                "xrs stopped unexpectedly",
                &format!(
                    "xrs hit an unexpected error and has to close.\n\n{info}\n\nThe log is in {}.",
                    paths::data_path("logs").join("xrs.log").display()
                ),
            );
        }
        previous(info);
    }));
}

/// Records the panic for the next launch's toast. The file is one line of
/// timestamp and message; nothing else is stored.
fn write_crash_marker(info: &std::panic::PanicHookInfo<'_>) {
    let message = info.to_string().replace('\n', " ");
    let text = format!("{}\t{message}\n", chrono::Utc::now().to_rfc3339());
    if let Err(err) = std::fs::write(paths::data_path("crash.txt"), text) {
        log::error!("could not write the crash marker: {err}");
    }
}

/// How long a crash marker is worth explaining: an older one names a run the
/// person has long forgotten, and the log keeps the details anyway.
const CRASH_MARKER_TTL: std::time::Duration = std::time::Duration::from_hours(24);

/// The last crash's message, consumed once (the shell shows it as a toast).
pub(crate) fn take_crash_report() -> Option<String> {
    take_crash_marker(&paths::data_path("crash.txt"), std::time::SystemTime::now())
}

/// Reads a crash marker, removes it, and returns its message when it is fresh.
///
/// The marker is removed whether or not it is fresh, so one crash is explained
/// exactly once and never on every launch afterwards.
fn take_crash_marker(path: &Path, now: std::time::SystemTime) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let fresh = now
        .duration_since(modified)
        .is_ok_and(|age| age < CRASH_MARKER_TTL);
    let text = String::from_utf8(paths::read_small(path).ok()?).ok()?;
    if let Err(err) = std::fs::remove_file(path) {
        log::debug!("could not clear the crash marker: {err}");
    }
    fresh.then(|| crash_message(&text))
}

/// The message half of a marker line, which [`write_crash_marker`] writes as
/// an RFC 3339 stamp, a tab and the panic text.
fn crash_message(text: &str) -> String {
    text.split_once('\t').map_or_else(
        || text.trim().to_owned(),
        |(_, message)| message.trim().to_owned(),
    )
}

/// Default initial window size, matching x-web's desktop layout.
const DEFAULT_WINDOW_SIZE: (f32, f32) = (1280.0, 820.0);

/// Screenshot aids, all read once at startup: `XRS_WINDOW_SIZE` picks the
/// initial size (below), `XRS_ROUTE` the page, `XRS_FIXTURES` the data source,
/// `XRS_THEME` the palette, `XRS_DATA_DIR` the state directory,
/// `XRS_SIGNED_OUT` starts on the logged-out landing (or the expired one with
/// `XRS_SIGNED_OUT=expired`), `XRS_OFFLINE` keeps the offline banner up and
/// `XRS_EMPTY_FEEDS` leaves the named fixture timelines (comma-separated feed
/// names such as `bookmarks`) empty so a page's own empty state can be shot.
///
/// `XRS_DATA_DIR` moves every file the client keeps (preferences, session
/// fallback, the query-id cache and the log) under one directory, so a
/// screenshot run never reads or writes the person's real
/// `%LOCALAPPDATA%\xrs` state: the recent searches, stored theme and session it
/// leaves behind are then its own. Unset or empty keeps the normal per-user
/// location; see `paths`.
///
/// Parses an initial window size override of the form `WIDTH`x`HEIGHT`
/// (e.g. `XRS_WINDOW_SIZE=420x860`) for narrow-layout testing; falls back to
/// the default when unset or malformed.
fn window_size() -> (f32, f32) {
    let Some(raw) = dev_aid::aid("XRS_WINDOW_SIZE") else {
        return DEFAULT_WINDOW_SIZE;
    };
    let raw = raw.to_string_lossy();
    let Some((width, height)) = raw.split_once('x') else {
        log::warn!("ignoring malformed XRS_WINDOW_SIZE");
        return DEFAULT_WINDOW_SIZE;
    };
    match (width.trim().parse::<f32>(), height.trim().parse::<f32>()) {
        (Ok(width), Ok(height)) if width > 0.0 && height > 0.0 => (width, height),
        _ => {
            log::warn!("ignoring malformed XRS_WINDOW_SIZE");
            DEFAULT_WINDOW_SIZE
        }
    }
}

/// The window bounds to open with: a size passed on the command line (a
/// screenshot run) wins; otherwise the window reopens where it was last closed,
/// pulled back onto a visible display if the monitor it was on is gone.
fn startup_bounds(
    cx: &mut App,
    default_size: gpui::Size<gpui::Pixels>,
    min_size: gpui::Size<gpui::Pixels>,
) -> (WindowBounds, Option<DisplayId>) {
    if dev_aid::aid("XRS_WINDOW_SIZE").is_some() {
        return (
            WindowBounds::Windowed(Bounds::centered(None, default_size, cx)),
            None,
        );
    }
    restore_on_its_monitor(cx, min_size).unwrap_or_else(|| {
        let centered = WindowBounds::Windowed(Bounds::centered(None, default_size, cx));
        (centered, None)
    })
}

/// The saved rect, restored onto the monitor it was measured on.
///
/// The rect is in that monitor's logical pixels, so the window is handed the
/// monitor's id and gpui converts it back with the same scale; on a mixed-DPI
/// desk that is what keeps the window where it was. None leaves the caller's
/// centred default, exactly as when nothing was saved.
fn restore_on_its_monitor(
    cx: &App,
    min_size: gpui::Size<gpui::Pixels>,
) -> Option<(WindowBounds, Option<DisplayId>)> {
    let displays = cx.displays();
    let slots: Vec<prefs::DisplaySlot> = displays
        .iter()
        .map(|display| prefs::DisplaySlot {
            uuid: display.uuid().ok().map(|uuid| uuid.to_string()),
            bounds: display.visible_bounds(),
        })
        .collect();
    let saved = prefs::saved_window();
    let chosen = saved
        .as_ref()
        .and_then(|state| prefs::display_for(state, &slots))
        .cloned();
    let bounds = prefs::restored_bounds(saved, &slots, min_size)?;
    let display_id = chosen.and_then(|slot| {
        let wanted = slot.uuid?;
        displays.iter().find_map(|display| {
            let uuid = display.uuid().ok()?.to_string();
            (uuid == wanted).then(|| display.id())
        })
    });
    Some((bounds, display_id))
}

/// `XRS_PROBE=home` makes one read-only `HomeTimeline` call for the
/// rate-limit report; anything else runs the full read probe.
fn run_probe(probe: &str) {
    if probe.trim().eq_ignore_ascii_case("home") {
        run_home_probe();
    } else if probe.trim().eq_ignore_ascii_case("most_liked") {
        run_most_liked_probe();
    } else {
        run_read_probe();
    }
}

/// One read-only `UserTweets` call with `sortByMostLiked` on the signed-in
/// account, the profile's "Most liked" filter as this client sends it: logs the
/// HTTP status, the page size and the like counts in the order X returned them,
/// so the ordering can be read off the log without a single write.
fn run_most_liked_probe() {
    let Some(session) = auth::load_session().ok().flatten() else {
        log::error!("probe most_liked: no stored session");
        return;
    };
    let Some(user_id) = session.user_id().filter(|id| !id.is_empty()) else {
        log::error!("probe most_liked: the session carries no user id");
        return;
    };
    let client = match api::XClient::new(session) {
        Ok(client) => client,
        Err(err) => {
            log::error!("probe most_liked: could not build the client: {err:#}");
            return;
        }
    };
    let result = client.user_posts_most_liked(&user_id, None);
    let last = client.last_response();
    let reset = last.reset.as_deref().unwrap_or("absent");
    let remaining = last.remaining.as_deref().unwrap_or("absent");
    let limit = last.limit.as_deref().unwrap_or("absent");
    match result {
        Ok(page) => {
            let likes: Vec<i64> = page.posts.iter().map(|post| post.metrics.likes).collect();
            let ids: Vec<&str> = page.posts.iter().map(|post| post.id.as_str()).collect();
            let descending = likes.windows(2).all(|pair| pair[0] >= pair[1]);
            log::info!(
                "probe most_liked: HTTP {} reset {reset} remaining {remaining} limit {limit}; parsed {} posts, likes {likes:?}, descending {descending}",
                last.status,
                page.posts.len()
            );
            log::info!("probe most_liked ids: {ids:?}");
        }
        Err(err) => log::error!(
            "probe most_liked: HTTP {} reset {reset} remaining {remaining} limit {limit}; failed: {err:#}",
            last.status
        ),
    }
}

/// Process start, for the first-paint timings.
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn mark_started() {
    STARTED.get_or_init(std::time::Instant::now);
}

/// How long the app has been up; zero before `mark_started`.
pub fn startup_elapsed() -> std::time::Duration {
    STARTED
        .get()
        .map_or(std::time::Duration::ZERO, std::time::Instant::elapsed)
}

/// Process start to the window becoming usable, for the first-post timing.
static WINDOW_READY: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();

/// How long it took from process start to a live window; zero before then.
pub fn startup_window_elapsed() -> std::time::Duration {
    WINDOW_READY.get().copied().unwrap_or_default()
}

/// Whether this run asked for the startup phase log with
/// `XRS_STARTUP_TIMINGS=1`.
fn startup_timings() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        dev_aid::value("XRS_STARTUP_TIMINGS").is_some_and(|value| value.trim() == "1")
    })
}

/// Logs one startup phase and where it landed after process start.
///
/// A cold launch is short enough that a phase log attributes the whole budget
/// (window class and graphics device, fonts, the stored look, the first
/// layout) without a profiler. Silent unless `XRS_STARTUP_TIMINGS=1`.
pub(crate) fn mark_phase(phase: &str) {
    if startup_timings() {
        log::info!("startup: {phase} at {:?}", startup_elapsed());
    }
}

/// Counts shell renders, logging the first few while the phase log is on.
pub(crate) fn note_render() {
    static RENDERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if !startup_timings() {
        return;
    }
    let count = RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if count < 8 {
        log::info!("startup: render {count} at {:?}", startup_elapsed());
    }
}

/// Initialises the UI state that must be right before the first frame: nav,
/// preferences, and the stored palette and zoom (so the window opens into them
/// instead of flashing the default theme).
fn bootstrap(cx: &mut App) {
    // No-op under gpui-pre's PerMonitorV2 manifest; covers a build without it.
    win32::ensure_per_monitor_dpi();
    ui::theme::init(cx);
    ui::nav::init(cx);
    prefs::init(cx);
    if dev_aid::aid("XRS_THEME").is_none()
        && let Some(choice) = prefs::saved_theme()
    {
        ui::theme::set_kind(cx, prefs::resolve_choice(cx, choice));
    }
    // XRS_ZOOM pins the page zoom for screenshot runs; otherwise the stored
    // zoom applies.
    let zoom = dev_aid::value("XRS_ZOOM")
        .and_then(|raw| raw.parse::<f32>().ok())
        .or_else(prefs::saved_zoom);
    if let Some(zoom) = zoom {
        ui::tokens::set_zoom(zoom);
    }
    service::init(cx);
    protocol::init(cx);
    shell::init(cx);
    ui::input::bind_keys(cx);
}

/// Applies the startup route that needs a live window, puts the stored zoom on
/// the window and records the ready time.
fn finish_open(cx: &mut App) {
    match dev_aid::value("XRS_ROUTE").unwrap_or_default().as_str() {
        "compose" => {
            ui::nav::navigate(
                cx,
                ui::nav::Route::Compose {
                    reply_to: None,
                    quote: None,
                },
            );
        }
        target => {
            if let Some(id) = target.strip_prefix("post:") {
                ui::nav::navigate(cx, ui::nav::Route::Post(id.to_owned()));
            }
            // `compose:<post id>` opens the reply sheet on that post, which is
            // how the parent preview is captured.
            if let Some(id) = target.strip_prefix("compose:") {
                ui::nav::navigate(
                    cx,
                    ui::nav::Route::Compose {
                        reply_to: Some(id.to_owned()),
                        quote: None,
                    },
                );
            }
            // `engagements:<post id>` opens the post's activity page.
            if let Some(id) = target.strip_prefix("engagements:") {
                ui::nav::navigate(cx, ui::nav::Route::Engagements(id.to_owned()));
            }
            // `edit:<post id>` opens the edit composer on a sample post.
            if let Some(id) = target.strip_prefix("edit:") {
                shell::edit_aid(id, cx);
            }
            // `quote:<post id>` opens the quote composer on that post.
            if let Some(id) = target.strip_prefix("quote:") {
                ui::nav::navigate(
                    cx,
                    ui::nav::Route::Compose {
                        reply_to: None,
                        quote: Some(id.to_owned()),
                    },
                );
            }
        }
    }
    if let Some(handle) = cx.windows().first().copied() {
        let zoom = ui::tokens::user_zoom();
        shell::zoom::restore(cx, handle, zoom);
        let elapsed = WINDOW_READY.get_or_init(startup_elapsed);
        log::info!("first frame: window ready in {elapsed:?}");
    }
    // A deep link (xrs.exe https://x.com/...) opens its page; XRS_ROUTE still
    // wins for screenshot runs.
    if dev_aid::aid("XRS_ROUTE").is_none()
        && let Some(raw) = shell::deep_link::raw_from_args(std::env::args().skip(1))
        && let Some(route) = shell::deep_link::route_from_arg(&raw)
    {
        log::info!("opening deep link: {route:?}");
        // A search link carries x-web's filter flags (pf/lf); they are handed
        // to the search route so entering search does not reset them to the
        // fresh-URL defaults.
        let filters = matches!(route, ui::nav::Route::Search(_))
            .then(|| shell::deep_link::filters_from_arg(&raw))
            .flatten();
        // /search?…&f=live|user|media|list opens that tab.
        let tab = matches!(route, ui::nav::Route::Search(_))
            .then(|| shell::deep_link::search_tab_from_arg(&raw))
            .flatten();
        if let Some(tab) = tab {
            ui::nav::request_tab(cx, tab);
        }
        ui::nav::navigate(cx, route.clone());
        if let Some(filters) = filters {
            ui::pages::search_filters::request_filters(cx, filters);
        }
        // /<handle>/photo and /<handle>/header_photo open the picture over the
        // profile once its account has resolved.
        if let Some((handle, banner)) = shell::deep_link::photo_from_arg(&raw) {
            shell::media_viewer::request_profile_photo(cx, Some(&handle), banner);
        }
    }
}
fn main() {
    mark_started();
    logging::init();
    mark_phase("logging ready");
    install_panic_logging();
    // A stable taskbar identity for the pinned icon and its thumbnail; the
    // AUMID key under HKCU is what makes the shell show our toasts.
    if !win32::set_app_user_model_id(APP_USER_MODEL_ID) {
        log::debug!("could not set the app user model id");
    }
    // Screenshot aid: XRS_DRAWER_OPEN starts the phone drawer open.
    shell::nav_drawer::install();
    // A link this launch was opened with: a fresh start opens it, a second
    // launch forwards it to the running window.
    let fixture_click = dev_aid::value("XRS_TOAST_FIXTURE");
    let Ok(link) = launch_link(fixture_click.as_deref()) else {
        return;
    };
    let instance = match single_instance::claim(link.as_deref(), fixture_click.is_some()) {
        single_instance::Start::Run(instance) => instance,
        single_instance::Start::Focused => {
            log::info!("single-instance forwarding complete; exiting");
            return;
        }
    };
    mark_phase("single instance resolved");
    if instance.is_some() && !single_instance::isolated() {
        register_windows_integrations();
        mark_phase("shell registrations written");
    }
    if let Some(probe) = dev_aid::aid("XRS_PROBE") {
        run_probe(&probe.to_string_lossy());
        return;
    }
    // The stored session and the live client are read on a thread of their
    // own from here, so the keyring round trip and the client's certificate
    // setup overlap the platform boot instead of delaying the first timeline
    // request. See `service::lifecycle::prefetch`.
    if service::wants_stored_session() {
        service::prefetch();
    }
    let http = gpui_reqwest_client::ReqwestClient::user_agent("xrs/0.1").unwrap_or_else(|err| {
        log::error!("failed to configure HTTP client: {err}");
        gpui_reqwest_client::ReqwestClient::new()
    });
    mark_phase("http client ready");
    let app = gpui_platform::application().with_http_client(Arc::new(http));
    app.run(start_ui);
    log::debug!("app loop returned");
}

/// Opens the main window: bootstraps the UI state, then paints the shell.
///
/// Split out of `main` so the phase marks and the window options stay one
/// screenful each (see `mark_phase`).
fn start_ui(cx: &mut App) {
    mark_phase("app loop running");
    bootstrap(cx);
    mark_phase("bootstrap done");
    let (width, height) = window_size();
    let default_size = size(px(width), px(height));
    let min_size = size(
        ui::tokens::size::WINDOW_MIN_WIDTH(),
        ui::tokens::size::WINDOW_MIN_HEIGHT(),
    );
    let (bounds, display_id) = startup_bounds(cx, default_size, min_size);
    mark_phase("bounds resolved");
    let options = window_options(bounds, display_id, min_size);
    mark_phase("window options ready");
    let opened = match dev_aid::value("XRS_VIDEO_TEST").filter(|url| !url.is_empty()) {
        Some(url) => {
            log::info!("opening video self-test window");
            cx.open_window(options, move |_window, cx| {
                cx.new(|cx| VideoTestView::new(url, cx))
            })
            .map(|_| ())
        }
        None => cx
            .open_window(options, |_window, cx| {
                mark_phase("window closure entered");
                let view = app::AppView::new(cx);
                mark_phase("shell created");
                view
            })
            .map(|_| ()),
    };
    finish_open(cx);
    mark_phase("window open");
    match opened {
        Ok(()) => cx.activate(true),
        Err(err) => {
            log::error!("failed to open main window: {err:#}");
            cx.quit();
        }
    }
}

/// The main window's options, before the first frame paints them.
fn window_options(
    bounds: WindowBounds,
    display_id: Option<DisplayId>,
    min_size: gpui::Size<gpui::Pixels>,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(min_size),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(SharedString::from("X")),
            appears_transparent: true,
            ..Default::default()
        }),
        // The app draws its own titlebar (see `shell::titlebar`), so the
        // caption buttons and drag strip depend on these: gpui only maps
        // those areas to the real OS controls when the window is movable,
        // resizable and minimizable.
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        // Windows paints its own backdrop before the first frame. Opening
        // hidden (`show: false`) and calling `Window::activate_window` after
        // the first render was measured: gpui-pre 0.3.14 has no public show
        // call, the window keeps its default bounds (1874x1059 instead of the
        // restored 1280x820) and the backdrop still frames it first, so the
        // window opens normally and the app paints pal.bg in frame one.
        // Windows draws the embedded icon resource, so no icon is decoded here.
        icon: app_icon::window_icon(),
        ..Default::default()
    }
}

/// The fixture click is forward-only, and must name an isolated offline run.
fn launch_link(fixture_click: Option<&str>) -> Result<Option<String>, ()> {
    let Some(fixture_click) = fixture_click else {
        return Ok(shell::deep_link::raw_from_args(std::env::args().skip(1)));
    };
    let isolated_fixture = single_instance::isolated()
        && dev_aid::value("XRS_FIXTURES").is_some_and(|value| value.trim() == "1")
        && dev_aid::value("XRS_DATA_DIR").is_some_and(|value| !value.trim().is_empty())
        && dev_aid::value("XRS_DESKTOP").is_some_and(|value| value.trim() == "2");
    let Some(link) = toast::fixture_launch(fixture_click).filter(|_| isolated_fixture) else {
        log::warn!(
            "XRS_TOAST_FIXTURE needs a toast kind and an isolated offline Desktop 2 instance"
        );
        return Err(());
    };
    Ok(Some(link.to_owned()))
}

/// Whether `exe` is the copy scripts\install.ps1 places: `xrs.exe` directly
/// inside the per-user Programs folder.
fn is_installed_location(exe: &Path, programs: Option<&Path>) -> bool {
    let Some(programs) = programs else {
        return false;
    };
    exe.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("xrs.exe"))
        && exe
            .parent()
            .is_some_and(|dir| same_directory(dir, programs))
}

/// Whether two directory paths name the same folder, ignoring case and a
/// trailing separator; neither has to exist.
fn same_directory(left: &Path, right: &Path) -> bool {
    let trim = |path: &Path| {
        path.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_owned()
    };
    trim(left).eq_ignore_ascii_case(&trim(right))
}

/// `%LOCALAPPDATA%\Programs\xrs`, where scripts\install.ps1 puts the copy
/// the per-user shell registrations may name.
fn programs_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|local| PathBuf::from(local).join("Programs").join("xrs"))
}

/// Whether this launch may write the per-user shell registrations.
///
/// The AUMID, the toast protocol and the xrs: scheme all name an executable
/// path in HKCU, so only the installed copy writes them automatically: a
/// build tree or a downloaded copy would otherwise take over another copy's
/// links. `XRS_REGISTER_INTEGRATIONS=1` is the explicit opt-in for testing a
/// build tree, and the Settings switch for xrs: links is the person's own
/// opt-in for that one key.
fn integrations_allowed() -> bool {
    if dev_aid::value("XRS_REGISTER_INTEGRATIONS").is_some_and(|value| value.trim() == "1") {
        return true;
    }
    std::env::current_exe().is_ok_and(|exe| is_installed_location(&exe, programs_dir().as_deref()))
}

fn register_windows_integrations() {
    if !integrations_allowed() {
        log::debug!("not the installed copy; leaving the shell registrations alone");
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if !win32::register_app_user_model_id(APP_USER_MODEL_ID, &exe) {
        log::debug!("could not register the app user model id");
    }
    if let Err(err) = win32::register_toast_protocol(&exe) {
        log::warn!("could not register toast activation: {err}");
    }
}

struct VideoTestView {
    player: Entity<ui::video::player::VideoPlayer>,
}

impl VideoTestView {
    fn new(url: String, cx: &mut Context<'_, Self>) -> Self {
        let media = data::Media {
            kind: data::MediaKind::Video,
            url: url.clone(),
            variants: vec![data::VideoVariant {
                url,
                content_type: "video/mp4".to_owned(),
                bitrate: None,
            }],
            width: 640,
            height: 360,
            ..data::Media::default()
        };
        let player = cx.new(|cx| ui::video::player::VideoPlayer::new(&media, false, cx));
        Self { player }
    }
}

impl Render for VideoTestView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(ui::tokens::color::VIDEO_SURFACE)
            .child(self.player.clone())
    }
}

/// One read-only `HomeTimeline` call: logs the HTTP status and the rate-limit
/// headers the response carried, and never retries.
fn run_home_probe() {
    let Some(session) = auth::load_session().ok().flatten() else {
        log::error!("probe home: no stored session");
        return;
    };
    let client = match api::XClient::new(session) {
        Ok(client) => client,
        Err(err) => {
            log::error!("probe home: could not build the client: {err:#}");
            return;
        }
    };
    let result = client.home_timeline(true, None);
    let last = client.last_response();
    let reset = last.reset.as_deref().unwrap_or("absent");
    let remaining = last.remaining.as_deref().unwrap_or("absent");
    let limit = last.limit.as_deref().unwrap_or("absent");
    match result {
        Ok(page) => log::info!(
            "probe home: HTTP {} reset {reset} remaining {remaining} limit {limit}; parsed {} posts",
            last.status,
            page.posts.len()
        ),
        Err(err) => log::error!(
            "probe home: HTTP {} reset {reset} remaining {remaining} limit {limit}; failed: {err:#}",
            last.status
        ),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one probe run reports every read the app performs"
)]
fn run_read_probe() {
    let result = (|| -> anyhow::Result<()> {
        let Some(session) = auth::load_session()? else {
            log::error!("probe: no stored session");
            return Ok(());
        };
        let client = api::XClient::new(session.clone())?;
        macro_rules! probe {
            ($name:literal, $call:expr, $count:expr) => {
                match $call {
                    Ok(value) => log::info!("probe {}: HTTP 200, parsed {}", $name, $count(&value)),
                    Err(error) => log::error!("probe {}: failed: {}", $name, error),
                }
            };
        }
        if dev_aid::aid("XRS_PROBE_SETTINGS").is_some() {
            probe_settings(&client);
            return Ok(());
        }
        if dev_aid::aid("XRS_PROBE_SIDEBAR").is_some() {
            probe_sidebar(&client);
            return Ok(());
        }
        probe!("profile", client.viewer(), |u: &data::User| usize::from(
            !u.id.is_empty()
        ));
        let user_id = session.user_id().unwrap_or_default();
        probe!(
            "user_tweets",
            client.user_posts(&user_id, None),
            |p: &data::TimelinePage| p.posts.len()
        );
        probe!(
            "user_replies",
            client.user_replies(&user_id, None),
            |p: &data::TimelinePage| p.posts.len()
        );
        probe!(
            "user_reposts",
            client.user_reposts(&user_id, None),
            |p: &data::TimelinePage| p.posts.len()
        );
        probe!(
            "user_media",
            client.user_media(&user_id, None),
            |p: &data::TimelinePage| p.posts.len()
        );
        probe!(
            "user_highlights",
            client.user_highlights(&user_id, None),
            |p: &data::TimelinePage| p.posts.len()
        );
        probe!("likes", client.likes(None), |p: &data::TimelinePage| p
            .posts
            .len());
        probe_search(&client);
        probe_typeahead(&client);
        probe!(
            "bookmarks",
            client.bookmarks(None),
            |p: &data::TimelinePage| p.posts.len()
        );
        probe!("notifications", client.notifications(None), |p: &(
            Vec<data::NotificationItem>,
            Option<String>
        )| p
            .0
            .len());
        probe!("trends", client.trends(), |p: &Vec<data::Trend>| p.len());
        probe!("who_to_follow", client.suggested_users(3), count_users);
        probe_connections(&client, &user_id);
        probe!(
            "followers_you_know",
            client.followers_you_know(&user_id, 3),
            count_users
        );
        probe_follow_state(&client);
        // Home paging (its first page doubles as the home probe), then a live conversation from the home page.
        let home = probe_home_paging(&client)?;
        probe_conversation(&client, &home)?;
        probe_messages(&client)?;
        probe_explore(&client);
        Ok(())
    })();
    if let Err(error) = result {
        log::error!("probe failed: {error:#}");
    }
}
/// Read-only Explore sidebar probe: one `ExploreSidebar` call and its row
/// count, so the discovery column's source is visible in a live run.
fn probe_sidebar(client: &api::XClient) {
    match client.explore_sidebar() {
        Ok(page) => log::info!("probe explore_sidebar: HTTP 200, {} rows", page.items.len()),
        Err(error) => log::error!("probe explore_sidebar: failed: {error}"),
    }
}

/// The settings a live run needs to see: the Explore settings sheet, its
/// location list, and the account's search safety switches. One read each, so
/// a 429 is reached in a handful of calls.
fn probe_settings(client: &api::XClient) {
    for (name, result) in [
        ("explore_settings", client.explore_settings()),
        ("explore_locations", client.explore_locations("")),
        ("search_settings", client.search_settings()),
    ] {
        match result {
            Ok(value) => log::info!("probe {name}: HTTP 200, {}", compact(&value, 600)),
            Err(error) => log::error!("probe {name}: failed: {error}"),
        }
    }
}

/// One line of a JSON value, for the probe log.
fn compact(value: &serde_json::Value, limit: usize) -> String {
    let text = value.to_string();
    text.chars().take(limit).collect()
}

/// The search dropdown's account suggestions, against the live client.
fn probe_typeahead(client: &api::XClient) {
    match client.search_typeahead("rust") {
        Ok(found) => log::info!(
            "probe typeahead: HTTP 200, parsed {} users and {} topics",
            found.users.len(),
            found.topics.len()
        ),
        Err(error) => log::error!("probe typeahead: failed: {error}"),
    }
}

/// Each profile connection list for the signed-in account, one line per tab.
fn probe_connections(client: &api::XClient, user_id: &str) {
    for tab in data::ConnectionsTab::ALL {
        match client.connections(tab, user_id, None) {
            Ok(page) => log::info!(
                "probe connections {}: HTTP 200, {} accounts, cursor {}",
                tab.path(),
                page.users.len(),
                page.cursor_bottom.is_some()
            ),
            Err(error) => log::error!("probe connections {}: failed: {error}", tab.path()),
        }
    }
}

/// Each search tab against the live client, one line per product.
fn probe_search(client: &api::XClient) {
    let tabs = [
        ("search_top", data::SearchProduct::Top),
        ("search_latest", data::SearchProduct::Latest),
        ("search_people", data::SearchProduct::People),
        ("search_media", data::SearchProduct::Media),
        ("search_lists", data::SearchProduct::Lists),
    ];
    for (name, product) in tabs {
        match client.search("rust", product, None) {
            Ok(page) => log::info!(
                "probe {name}: HTTP 200, parsed {} posts, {} users, {} lists",
                page.posts.len(),
                page.users.len(),
                page.lists.len()
            ),
            Err(error) => log::error!("probe {name}: failed: {error}"),
        }
    }
}

/// Read-only Explore probe.
///
/// `XRS_PROBE_EXPLORE` names what to fetch: `foryou` for the Explore page
/// itself, or a tab name (`trending`, `news`, `sports`, `entertainment`). One
/// target per process, because a response dump is named after its operation
/// and the four tabs share `GenericTimelineById`.
fn probe_explore(client: &api::XClient) {
    let Some(which) = dev_aid::value("XRS_PROBE_EXPLORE") else {
        return;
    };
    if which == "paging" {
        probe_explore_paging(client);
        return;
    }
    let fetched = if which == "foryou" {
        client.explore_page(None)
    } else {
        let Some(&tab) = data::ExploreTab::ALL.iter().find(|tab| tab.id() == which) else {
            log::error!("probe explore: no tab named {which}");
            return;
        };
        client.explore_tab(tab, None)
    };
    match fetched {
        Ok(page) => log::info!("probe explore {which}: HTTP 200, {} rows", page.items.len()),
        Err(error) => log::error!("probe explore {which}: failed: {error}"),
    }
}
/// Fetches the first and then the second page of a tab, logging both row
/// counts, so a cursor that X accepts is visible in the log.
fn probe_two_pages(
    name: &str,
    fetch: impl Fn(Option<&str>) -> anyhow::Result<data::ExploreTimeline>,
) {
    let first = match fetch(None) {
        Ok(page) => page,
        Err(error) => {
            log::error!("probe explore_paging {name}: the first page failed: {error}");
            return;
        }
    };
    let cursor = first.cursor_bottom.as_deref();
    log::info!(
        "probe explore_paging {name}: first page parsed {} rows, cursor {}",
        first.items.len(),
        cursor.is_some()
    );
    let Some(cursor) = cursor else {
        return;
    };
    match fetch(Some(cursor)) {
        Ok(page) => log::info!(
            "probe explore_paging {name}: next page parsed {} rows",
            page.items.len()
        ),
        Err(error) => log::error!("probe explore_paging {name}: the next page failed: {error}"),
    }
}

/// Fetches two pages of the For You page and of the Trending tab.
fn probe_explore_paging(client: &api::XClient) {
    probe_two_pages("for_you", |cursor| client.explore_page(cursor));
    probe_two_pages("trending", |cursor| {
        client.explore_tab(data::ExploreTab::Trending, cursor)
    });
}
/// How many inbox threads the probe opens looking for one with older pages.
const PROBE_THREADS: usize = 3;

/// The number of suggested accounts a probe parsed (a count only, no data).
fn count_users(users: &[data::User]) -> usize {
    users.len()
}

/// Probes that user payloads carry the viewer's follow state, which the
/// Follow/Following pill needs; read-only, counts only.
fn probe_follow_state(client: &api::XClient) {
    match client.suggested_users(3) {
        Ok(users) => log::info!(
            "probe follow_state: parsed {}, {} with numeric ids, {} already followed",
            users.len(),
            users.iter().filter(|user| !user.id.is_empty()).count(),
            users.iter().filter(|user| user.following).count()
        ),
        Err(error) => log::error!("probe follow_state: failed: {error}"),
    }
}

/// Probes the read-only direct-message endpoints: inbox conversation, message,
/// attachment, group and unread counts, then one thread's message count and the
/// page the "Load older" affordance fetches. Counts only: no conversation ids,
/// participants or message text reach the log.
fn probe_messages(client: &api::XClient) -> anyhow::Result<()> {
    let inbox = client.dm_inbox()?;
    let messages: usize = inbox
        .iter()
        .map(|conversation| conversation.messages.len())
        .sum();
    let attachments: usize = inbox
        .iter()
        .flat_map(|conversation| conversation.messages.iter())
        .map(|message| message.attachments.len())
        .sum();
    let unread = inbox
        .iter()
        .filter(|conversation| conversation.unread)
        .count();
    let named = inbox
        .iter()
        .filter(|conversation| !conversation.participant.screen_name.is_empty())
        .count();
    let groups = inbox
        .iter()
        .filter(|conversation| conversation.participants.len() > 1)
        .count();
    log::info!(
        "probe dm_inbox: HTTP 200, parsed {} conversations, {messages} messages, \
         {attachments} with attachments, {unread} unread, {named} with a handle, \
         {groups} group threads",
        inbox.len()
    );
    if inbox.is_empty() {
        log::warn!("probe dm_conversation: the inbox carried no conversation");
        return Ok(());
    }
    // x-web pages back through a thread with max_id; probe the first thread
    // that still has older entries, since the newest one may be at the end.
    for conversation in inbox.iter().take(PROBE_THREADS) {
        let Ok((loaded, cursor)) = client.dm_conversation(&conversation.id, None) else {
            log::error!("probe dm_conversation: failed");
            return Ok(());
        };
        log::info!(
            "probe dm_conversation: HTTP 200, parsed {} messages, {} participants, \
             cursor {}",
            loaded.messages.len(),
            loaded.participants.len(),
            usize::from(cursor.is_some())
        );
        // Without a cursor the thread is at its end; paging from the oldest
        // loaded id still proves the max_id path answers, which is what the
        // Load older row sends.
        let max_id = cursor
            .clone()
            .or_else(|| loaded.messages.first().map(|message| message.id.clone()));
        let Some(max_id) = max_id else {
            continue;
        };
        match client.dm_conversation(&conversation.id, Some(&max_id)) {
            Ok((older, next)) => {
                let overlap = older
                    .messages
                    .iter()
                    .filter(|message| loaded.messages.iter().any(|seen| seen.id == message.id))
                    .count();
                log::info!(
                    "probe dm_conversation_older: HTTP 200, parsed {} messages, overlap \
                     {overlap}, next cursor {}",
                    older.messages.len(),
                    usize::from(next.is_some())
                );
            }
            Err(error) => log::error!("probe dm_conversation_older: failed: {error}"),
        }
        return Ok(());
    }
    log::info!("probe dm_conversation_older: no probed thread has an older page");
    Ok(())
}

/// Fetches the first "Following" page, then the page its bottom cursor points
/// at, logging the parsed counts and the id overlap between the two pages.
fn probe_home_paging(client: &api::XClient) -> anyhow::Result<data::TimelinePage> {
    let home = client.home_timeline(true, None)?;
    log::info!("probe home_latest: HTTP 200, parsed {}", home.posts.len());
    match home.cursor_bottom.as_deref() {
        Some(cursor) => {
            let more = client.home_timeline(true, Some(cursor))?;
            let overlap = more
                .posts
                .iter()
                .filter(|post| home.posts.iter().any(|seen| seen.id == post.id))
                .count();
            log::info!(
                "probe home_more: HTTP 200, parsed {}, overlap {}, next cursor {}",
                more.posts.len(),
                overlap,
                usize::from(more.cursor_bottom.is_some())
            );
        }
        None => log::warn!("probe home_more: the first page carried no bottom cursor"),
    }
    Ok(home)
}

/// Probes a live conversation: the detail page of a home post with replies,
/// the next replies page from its cursor, and a reply's page, whose focal
/// post carries ancestors above it. Logs counts only.
fn probe_conversation(client: &api::XClient, home: &data::TimelinePage) -> anyhow::Result<()> {
    let focal = home
        .posts
        .iter()
        .find(|post| post.metrics.replies > 0)
        .or_else(|| home.posts.first())
        .map(|post| post.id.clone())
        .ok_or_else(|| anyhow::anyhow!("the home page parsed no posts"))?;
    let detail = client.post_detail(&focal, None)?;
    let detail_ix = detail.posts.iter().position(|post| post.id == focal);
    log::info!(
        "probe tweet_detail: HTTP 200, parsed {}, focal index {:?}, replies cursor {}",
        detail.posts.len(),
        detail_ix,
        usize::from(detail.cursor_bottom.is_some())
    );
    match detail.cursor_bottom.as_deref() {
        Some(cursor) => {
            let more = client.post_detail(&focal, Some(cursor))?;
            let overlap = more
                .posts
                .iter()
                .filter(|post| detail.posts.iter().any(|seen| seen.id == post.id))
                .count();
            log::info!(
                "probe tweet_detail_more: HTTP 200, parsed {}, overlap {}, next cursor {}",
                more.posts.len(),
                overlap,
                usize::from(more.cursor_bottom.is_some())
            );
        }
        None => log::warn!("probe tweet_detail_more: no replies cursor on the first page"),
    }
    let Some(reply) = detail
        .posts
        .iter()
        .find(|post| post.replying_to.is_some())
        .map(|post| post.id.clone())
    else {
        log::warn!("probe tweet_detail_reply: the conversation carried no reply");
        return Ok(());
    };
    let parent = client.post_detail(&reply, None)?;
    let parent_ix = parent.posts.iter().position(|post| post.id == reply);
    log::info!(
        "probe tweet_detail_reply: HTTP 200, parsed {}, focal index {:?}",
        parent.posts.len(),
        parent_ix
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CRASH_MARKER_TTL, crash_message, is_installed_location, take_crash_marker};
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    /// A marker file only this test uses, removed when the test ends.
    fn marker(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("xrs-crash-{}-{name}.txt", std::process::id()))
    }

    #[test]
    fn a_crash_marker_is_explained_once_and_only_when_fresh() {
        let path = marker("once");
        std::fs::write(
            &path,
            "2026-12-01T10:00:00Z\tpanicked at src/x.rs:1: boom\n",
        )
        .expect("write the marker");
        let now = SystemTime::now();
        // The toast gets the panic text, without the stamp.
        assert_eq!(
            take_crash_marker(&path, now).as_deref(),
            Some("panicked at src/x.rs:1: boom")
        );
        // Consumed: the next launch has nothing to say.
        assert_eq!(take_crash_marker(&path, now), None);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_stale_crash_marker_is_dropped_without_a_word() {
        let path = marker("stale");
        std::fs::write(&path, "old\tboom\n").expect("write the marker");
        let late = SystemTime::now() + CRASH_MARKER_TTL + Duration::from_secs(60);
        assert_eq!(take_crash_marker(&path, late), None);
        // Still cleared, so it cannot come back.
        assert!(!path.exists());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_marker_without_a_stamp_is_its_own_message() {
        assert_eq!(crash_message("  boom \n"), "boom");
        assert_eq!(crash_message("stamp\t  boom \n"), "boom");
    }

    #[test]
    fn only_the_installed_copy_registers_shell_integrations() {
        let programs = Path::new(r"C:\Users\me\AppData\Local\Programs\xrs");
        assert!(is_installed_location(
            &programs.join("xrs.exe"),
            Some(programs)
        ));
        assert!(is_installed_location(
            Path::new(r"c:\users\me\appdata\local\PROGRAMS\xrs\XRS.EXE"),
            Some(programs)
        ));
        assert!(is_installed_location(
            &programs.join("xrs.exe"),
            Some(Path::new(r"C:\Users\me\AppData\Local\Programs\xrs\"))
        ));
        // A build tree, a download folder or a renamed copy is not installed.
        assert!(!is_installed_location(
            Path::new(r"E:\xrs\target\debug\xrs.exe"),
            Some(programs)
        ));
        assert!(!is_installed_location(
            &programs.join("xrs-copy.exe"),
            Some(programs)
        ));
        assert!(!is_installed_location(&programs.join("xrs.exe"), None));
        // The parent folder must be the Programs folder itself, not below it.
        assert!(!is_installed_location(
            Path::new(r"C:\Users\me\AppData\Local\Programs\xrs\bin\xrs.exe"),
            Some(programs)
        ));
    }
}
