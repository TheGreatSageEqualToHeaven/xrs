//! Full-window viewer for post photos, GIFs, videos and profile pictures.
//!
//! Mirrors the x-web viewer: a ~90% black backdrop over the whole window, the
//! media centered at its own aspect ratio (contain) above the counts band, a
//! close button 12px in from the top-left corner and prev/next arrows at the
//! sides, shown only where a slide exists. Videos play inline through the
//! shared `VideoPlayer`; clicking the backdrop closes the viewer, clicking the
//! media itself keeps it open. A profile avatar opens as a circle and a banner
//! at its 3:1, both filling the window.

use crate::{
    data::{Media, MediaKind, Post, TimelinePage},
    service,
    ui::{
        components::{
            avatar::avatar,
            format::compact_count,
            media::overlay_surface,
            post::{PostActionHandler, focal_post, post_row},
        },
        icons::{Icon, icon_el},
        theme,
        tokens::{self, WithTextStyle},
        video::player::VideoPlayer,
    },
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, Entity, FocusHandle, Global,
    IntoElement, KeyBinding, ObjectFit, Render, Styled, Window, actions, deferred, div,
    ease_out_quint, img, prelude::*,
};
use std::time::Duration;

actions!(
    media_viewer,
    [
        CloseMedia,
        PreviousMedia,
        NextMedia,
        /// Tab and Shift-Tab are consumed here so focus stays in the lightbox
        /// (x-web mounts its dialogs with a focus trap).
        TrapTabFocus
    ]
);

/// What a key does in the lightbox itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewerKey {
    /// Escape closes it and hands the keyboard back to its opener.
    Close,
    /// Tab stays inside the modal, as x-web's dialogs trap focus; the page
    /// behind never takes it.
    Trap,
}

/// The lightbox's own two keys; the arrows stay on the viewer's key bindings.
fn viewer_key(key: &str) -> Option<ViewerKey> {
    match key {
        "escape" => Some(ViewerKey::Close),
        _ if crate::ui::components::traps_tab(key) => Some(ViewerKey::Trap),
        _ => None,
    }
}

/// The backdrop and media fade in when the viewer opens or steps to another
/// item. `with_animation` skips the frames and paints the end state when
/// reduce motion is on.
fn entrance() -> Animation {
    Animation::new(Duration::from_millis(tokens::motion::FAST_MS)).with_easing(ease_out_quint())
}

#[derive(Clone)]
pub(crate) struct ViewerHandle(pub(crate) Entity<MediaViewer>);
impl Global for ViewerHandle {}

/// How the viewer frames a profile picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoFrame {
    /// A post's photo or video: contained in the stage.
    Media,
    /// The profile avatar's photo: a circle in the middle of the window
    /// (x.com's `/<handle>/photo`).
    Avatar,
    /// The profile banner: the photo across the window at its 3:1
    /// (x.com's `/<handle>/header_photo`).
    Banner,
}

/// A profile photo a link or an aid asked for, opened once the profile has
/// resolved (the page takes it on the frame whose account matches).
#[derive(Debug, Clone)]
pub struct PendingProfilePhoto {
    /// The account the photo belongs to, or None for the page on screen.
    pub handle: Option<String>,
    /// The banner rather than the avatar.
    pub banner: bool,
}

impl Global for PendingProfilePhoto {}

/// Asks the next profile render for one of its pictures.
pub fn request_profile_photo(cx: &mut App, handle: Option<&str>, banner: bool) {
    cx.set_global(PendingProfilePhoto {
        handle: handle.map(str::to_owned),
        banner,
    });
}

pub(crate) struct MediaViewer {
    media: Vec<Media>,
    /// How the picture is framed (a post's media, an avatar or a banner).
    frame: PhotoFrame,
    index: usize,
    player: Option<Entity<VideoPlayer>>,
    /// The post the media belongs to, for the reply pane and counts row.
    post_id: Option<String>,
    /// The post's thread, once fetched.
    thread: Option<TimelinePage>,
    /// Focus for the viewer's key bindings: x-web closes the photo view with
    /// Escape and steps through it with the arrow keys, which only reach the
    /// viewer while it holds focus.
    focus_handle: FocusHandle,
    /// The close button's own stop: the viewer focuses it on open, so Enter
    /// reaches it and Escape has a target to leave from.
    close_focus: FocusHandle,
    alt_focus: FocusHandle,
    /// The page stop the picture was opened from (the profile's avatar or
    /// banner); closing hands the keyboard back to it.
    return_focus: Option<FocusHandle>,
    /// Set when the viewer opens: its first frame hands focus to the close
    /// button (x-web focuses the lightbox on open, so Escape works at once).
    wants_close_focus: bool,
}

impl MediaViewer {
    pub(crate) fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            media: Vec::new(),
            frame: PhotoFrame::Media,
            index: 0,
            player: None,
            post_id: None,
            thread: None,
            focus_handle: cx.focus_handle(),
            close_focus: cx.focus_handle(),
            alt_focus: cx.focus_handle(),
            return_focus: None,
            wants_close_focus: false,
        }
    }

    /// Hands keyboard focus to the close button, so Enter reaches it and
    /// Escape and the arrows still reach the viewer through its ancestors.
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.close_focus.focus(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.media.clear();
        self.player = None;
        // The reply pane's conversation belongs to the closed picture: keeping
        // it would hold a page of posts for as long as the window lives.
        self.thread = None;
        self.post_id = None;
        crate::ui::video::clear();
        // Back to the picture's stop on the page (the avatar or banner), or
        // nowhere when the viewer was opened from a post's media.
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        } else if self.focus_handle.is_focused(window)
            || self.close_focus.is_focused(window)
            || self.alt_focus.is_focused(window)
        {
            window.blur(cx);
        }
        cx.notify();
    }

    fn tab(&self, window: &mut Window, cx: &mut App) {
        let described = self
            .media
            .get(self.index)
            .and_then(super::media_description::photo_description)
            .is_some();
        if described && !self.alt_focus.is_focused(window) {
            self.alt_focus.focus(window, cx);
        } else {
            self.focus(window, cx);
        }
    }
    fn step(&mut self, by: isize, cx: &mut Context<'_, Self>) {
        self.index = stepped(self.index, self.media.len(), by);
        self.player = self
            .media
            .get(self.index)
            .filter(|media| media.kind != MediaKind::Photo)
            .map(|media| cx.new(|player_cx| VideoPlayer::new(media, false, player_cx)));
        if let (Some(media), Some(player)) = (self.media.get(self.index), self.player.clone()) {
            if let Some(url) = media.playable_url() {
                crate::ui::video::register(url.to_owned(), player);
            }
        } else {
            crate::ui::video::clear();
        }
        cx.notify();
    }
}

thread_local! {
    /// The post whose media is about to open; the cell that fires
    /// `OpenMedia` remembers it just before the action.
    static PENDING_POST: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

// Screenshot aid: `XRS_MEDIA_VIEWER=<index>` opens a post's media in the
// lightbox on startup (a capture cannot click a photo).
thread_local! {
    static AID_SPENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn aid_index() -> Option<usize> {
    if AID_SPENT.with(std::cell::Cell::get) {
        return None;
    }
    crate::dev_aid::value("XRS_MEDIA_VIEWER").and_then(|value| value.trim().parse().ok())
}

/// Marks the lightbox aid as used; the page calls this only once it has a
/// post with media, since the thread is still loading on the first frames.
pub(crate) fn spend_aid() {
    AID_SPENT.with(|spent| spent.set(true));
}

/// Records the post a media click belongs to, for the viewer's reply pane.
pub(crate) fn remember_post(post_id: &str) {
    PENDING_POST.with(|slot| *slot.borrow_mut() = Some(post_id.to_owned()));
}

/// Takes the remembered post, if any.
fn take_post() -> Option<String> {
    PENDING_POST.with(|slot| slot.borrow_mut().take())
}

/// Opens one profile picture: the avatar as a circle, the banner across the
/// window (x.com's `/<handle>/photo` and `/header_photo` views).
pub(crate) fn open_profile_photo(
    cx: &mut App,
    url: &str,
    frame: PhotoFrame,
    return_focus: Option<FocusHandle>,
) {
    let media = Media {
        kind: MediaKind::Photo,
        url: String::from(url),
        preview_url: Some(String::from(url)),
        ..Media::default()
    };
    // A screenshot run opens the picture for the capture, so the ring the
    // keyboard would have painted on Tab should show.
    if crate::dev_aid::aid("XRS_PROFILE_AVATAR").is_some()
        || crate::dev_aid::aid("XRS_PROFILE_BANNER").is_some()
    {
        crate::ui::focus_visible::note_keyboard();
    }
    open(cx, vec![media], 0);
    if let Some(viewer) = cx
        .try_global::<ViewerHandle>()
        .map(|handle| handle.0.clone())
    {
        viewer.update(cx, |viewer, cx| {
            viewer.frame = frame;
            viewer.return_focus = return_focus;
            cx.notify();
        });
    }
}

pub(crate) fn open(cx: &mut App, media: Vec<Media>, index: usize) {
    log::debug!(
        "opening the media viewer on item {index} of {}",
        media.len()
    );
    let post_id = take_post();
    if let Some(viewer) = cx
        .try_global::<ViewerHandle>()
        .map(|handle| handle.0.clone())
    {
        viewer.update(cx, |viewer, cx| {
            viewer.media = media;
            viewer.frame = PhotoFrame::Media;
            viewer.index = index.min(viewer.media.len().saturating_sub(1));
            viewer.player = None;
            viewer.thread = None;
            viewer.return_focus = None;
            viewer.wants_close_focus = true;
            viewer.post_id.clone_from(&post_id);
            if let Some(current) = viewer.media.get(viewer.index)
                && current.kind != MediaKind::Photo
            {
                match crate::ui::video::mpv::Mpv::ensure_available() {
                    Ok(()) => {
                        let player =
                            cx.new(|player_cx| VideoPlayer::new(current, false, player_cx));
                        if let Some(url) = current.playable_url() {
                            crate::ui::video::register(url.to_owned(), player.clone());
                        }
                        viewer.player = Some(player);
                    }
                    Err(error) => {
                        crate::ui::video::clear();
                        let url = current.playable_url().unwrap_or(&current.url);
                        log::warn!("video player unavailable, opening media URL: {error:#}");
                        // The player is gone, but the URL still comes from the
                        // payload: only X's own media hosts leave the app.
                        if crate::data::models::media_url_allowed(url) {
                            crate::shell::open_external_url(cx, url);
                        } else {
                            log::warn!("not opening a media URL that is not on X's hosts");
                        }
                    }
                }
            }
            cx.notify();
        });
        // The reply pane and counts row come from the post itself.
        if let Some(id) = post_id {
            let task = service::fetch_post_thread(&id, None, cx);
            let viewer = viewer.clone();
            cx.spawn(async move |cx| {
                let Ok(page) = task.await else {
                    return;
                };
                viewer.update(cx, |viewer, cx| {
                    if viewer.post_id.as_deref() == Some(id.as_str()) {
                        viewer.thread = Some(page);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        // The key bindings live on the viewer's own context, so it has to hold
        // focus from the moment it opens (x-web focuses the lightbox the same
        // way, which is why Escape closes it without a click first).
        if let Some(window) = cx.active_window() {
            drop(window.update(cx, |_, window, cx| {
                viewer.update(cx, |viewer, cx| {
                    viewer.focus(window, cx);
                    cx.notify();
                });
            }));
        }
    }
}

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseMedia, Some("media_viewer")),
        KeyBinding::new("left", PreviousMedia, Some("media_viewer")),
        KeyBinding::new("right", NextMedia, Some("media_viewer")),
        // Tab and Shift-Tab are the lightbox's own while it is open: the
        // binding alone keeps them from the page behind.
        KeyBinding::new("tab", TrapTabFocus, Some("media_viewer")),
        KeyBinding::new("shift-tab", TrapTabFocus, Some("media_viewer")),
    ]);
    cx.on_action(|_: &CloseMedia, cx| {
        // Actions carry no window, so find the one the viewer is focused in.
        let Some(window) = cx.active_window() else {
            return;
        };
        drop(window.update(cx, |_, window, cx| {
            with_viewer(cx, |viewer, cx| viewer.close(window, cx));
        }));
    })
    .on_action(|_: &PreviousMedia, cx| with_viewer(cx, |viewer, cx| viewer.step(-1, cx)))
    .on_action(|_: &NextMedia, cx| with_viewer(cx, |viewer, cx| viewer.step(1, cx)));
}

/// Escape from the shell's dismiss chain: closes the viewer when one is open.
///
/// Returns whether it closed one. The viewer's own `media_viewer` key context
/// usually takes Escape first; the chain catches it when focus has slipped.
pub fn dismiss(window: &mut Window, cx: &mut App) -> bool {
    let Some(viewer) = cx
        .try_global::<ViewerHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    let open = {
        let viewer = viewer.read(cx);
        viewer.media.get(viewer.index).is_some()
    };
    if !open {
        return false;
    }
    viewer.update(cx, |viewer, cx| viewer.close(window, cx));
    true
}

fn with_viewer(cx: &mut App, update: impl FnOnce(&mut MediaViewer, &mut Context<'_, MediaViewer>)) {
    if let Some(viewer) = cx
        .try_global::<ViewerHandle>()
        .map(|handle| handle.0.clone())
    {
        viewer.update(cx, update);
    }
}

/// When the lightbox itself holds focus, arrows seek a video instead of
/// stepping the carousel. Photo slides and the reply pane keep their bindings.
pub(crate) fn shortcut_player(window: &Window, cx: &App) -> Option<Entity<VideoPlayer>> {
    let viewer = cx.try_global::<ViewerHandle>()?.0.read(cx);
    if viewer.focus_handle.is_focused(window) || viewer.close_focus.is_focused(window) {
        viewer.player.clone()
    } else {
        None
    }
}

impl Render for MediaViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(media) = self.media.get(self.index).cloned() else {
            return div().into_any_element();
        };
        // The first frame after opening hands focus to the close button; the
        // window may not have been active yet when the open was requested.
        if self.wants_close_focus {
            self.wants_close_focus = false;
            self.close_focus.focus(window, cx);
        }
        let pal = theme::pal(cx);
        let alt_badge = super::media_description::badge(
            &media,
            self.post_id.as_deref().unwrap_or_default(),
            self.index,
            pal,
            Some((&self.alt_focus, window)),
        );
        if alt_badge.is_none() && self.alt_focus.is_focused(window) {
            self.focus(window, cx);
        }
        let url = media
            .preview_url
            .as_deref()
            .unwrap_or(&media.url)
            .to_owned();
        let browser_url = media.url.clone();
        let is_external = media.kind != MediaKind::Photo;
        let count = self.media.len();
        let viewport = window.viewport_size();
        // Only a post's media splits the window (x-web keeps the reply pane
        // beside it); a profile picture fills the window.
        let wide = pane_visible(viewport.width) && self.frame == PhotoFrame::Media;
        let focal = self
            .post_id
            .as_deref()
            .and_then(|id| {
                self.thread
                    .as_ref()
                    .and_then(|thread| thread.posts.iter().find(|post| post.id == id))
            })
            .cloned();
        let replies: Vec<Post> = match (self.post_id.as_deref(), self.thread.as_ref()) {
            (Some(id), Some(thread)) => {
                let after = thread
                    .posts
                    .iter()
                    .position(|post| post.id == id)
                    .map_or(thread.posts.len(), |ix| ix + 1);
                thread.posts[after..].to_vec()
            }
            _ => Vec::new(),
        };
        viewer_overlay(
            url,
            browser_url,
            is_external,
            count,
            self.index,
            self.frame,
            self.player.clone(),
            alt_badge,
            focal.as_ref(),
            &replies,
            wide,
            viewport,
            &self.focus_handle,
            &self.close_focus,
            pal,
            window,
            cx,
        )
        .into_any_element()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the lightbox threads media, post context, position, player, width and focus"
)]
fn viewer_overlay(
    url: String,
    browser_url: String,
    is_external: bool,
    count: usize,
    index: usize,
    frame: PhotoFrame,
    player: Option<Entity<VideoPlayer>>,
    alt_badge: Option<AnyElement>,
    focal: Option<&Post>,
    replies: &[Post],
    wide: bool,
    viewport: gpui::Size<gpui::Pixels>,
    focus_handle: &FocusHandle,
    close_focus: &FocusHandle,
    pal: theme::Pal,
    window: &mut Window,
    cx: &mut Context<'_, MediaViewer>,
) -> AnyElement {
    let mut stage = div()
        .id("media-viewer-stage")
        .relative()
        .h_full()
        .bg(backdrop(pal, tokens::color::VIEWER_STAGE))
        .flex()
        .flex_col()
        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
        .child(media_frame(
            url,
            player.clone(),
            frame,
            window.viewport_size(),
            alt_badge,
            pal,
        ));
    stage = if wide {
        stage.w(viewport.width - tokens::size::VIEWER_PANE())
    } else {
        stage.w_full()
    };
    if let Some(post) = focal {
        stage = stage.child(counts_row(post, pal, wide));
    }
    stage = stage
        .child(close_control(close_focus, window, pal, cx))
        // x-web shows a side arrow only where a slide exists: no previous on
        // the first photo, no next on the last (the SR text says "Slide 2 of
        // 2 - Carousel", and the buttons do not wrap).
        .when(count > 1 && index > 0, |el| el.child(arrow_control(false, pal, cx)))
        .when(count > 1 && index + 1 < count, |el| {
            el.child(arrow_control(true, pal, cx))
        })
        .when(is_external && player.is_none(), |el| {
            el.child(play_button(pal))
        })
        .when(is_external && player.is_none(), |el| {
            el.child(open_in_browser(browser_url, pal))
        });
    let mut overlay = div()
        .id("media-viewer-backdrop")
        .key_context("media_viewer")
        .track_focus(focus_handle)
        // Documented here as the menus do: the binding is what keeps Tab in.
        .on_action(cx.listener(|viewer, _: &TrapTabFocus, window, cx| {
            viewer.tab(window, cx);
            cx.stop_propagation();
        }))
        .on_key_down(cx.listener(
            |viewer: &mut MediaViewer, event: &gpui::KeyDownEvent, window, cx| match viewer_key(
                event.keystroke.key.as_str(),
            ) {
                Some(ViewerKey::Close) => {
                    viewer.close(window, cx);
                    cx.stop_propagation();
                }
                Some(ViewerKey::Trap) => cx.stop_propagation(),
                None => {}
            },
        ))
        .flex()
        .flex_row()
        .w(viewport.width)
        .h(viewport.height);
    // x-web has no visible slide counter; it announces the position to screen
    // readers ("Slide 2 of 2 - Carousel") and that text only.
    if count > 1 {
        overlay = overlay.aria_label(format!("Slide {} of {} - Carousel", index + 1, count));
    }
    let overlay = overlay
        .child(stage)
        // At desktop widths x-web keeps the post's reply pane beside the
        // photo; below 1000px the photo is the whole screen.
        .when(wide && focal.is_some(), |el| {
            el.child(post_pane(focal, replies, pal, window, cx))
        });
    // The counter's index keys the animation, so stepping to the next item
    // fades the new media in while the open viewer stays put. The anchored
    // layer escapes the page column: x-web's lightbox covers the whole window
    // (reply pane included) on every route.
    deferred(
        gpui::anchored()
            .anchor(gpui::Anchor::TopLeft)
            .position(gpui::point(gpui::px(0.0), gpui::px(0.0)))
            .child(overlay.with_animation(
                ("media-viewer-fade", index),
                entrance(),
                Styled::opacity,
            )),
    )
    .priority(crate::shell::layer::Layer::MediaViewer.priority())
    .into_any_element()
}

/// The next index after stepping `by`, stopping at both ends the way x-web's
/// side arrows do (they disappear rather than wrap); an empty set stays at zero.
fn stepped(index: usize, count: usize, by: isize) -> usize {
    if count == 0 {
        return 0;
    }
    (index.cast_signed() + by)
        .clamp(0, count.cast_signed() - 1)
        .cast_unsigned()
}

/// Whether the desktop reply pane is drawn at this viewport width.
fn pane_visible(viewport_width: gpui::Pixels) -> bool {
    viewport_width >= tokens::size::VIEWER_PANE_MIN_WIDTH()
}

fn backdrop(pal: theme::Pal, normal: gpui::Rgba) -> gpui::Rgba {
    if theme::high_contrast() {
        pal.bg
    } else {
        normal
    }
}

/// The counts row under the photo: reply, repost, like, views and share in
/// the stage's ink, evenly spread like x-web's lightbox.
fn counts_row(post: &Post, pal: theme::Pal, wide: bool) -> impl IntoElement {
    let ink = if theme::high_contrast() {
        pal.fg
    } else {
        tokens::color::ON_ACCENT
    };
    let item = |icon: Icon, count: i64| {
        div()
            .flex()
            .items_center()
            .gap(tokens::space::XXS())
            .text_color(ink)
            .with_text(tokens::type_scale::CAPTION())
            .child(icon_el(icon, ink, tokens::icon::SM()))
            .child(compact_count(count))
    };
    // x-web keeps the media above a 48px band so the white counts never sit on
    // a bright photo and the slide arrows centre on the media, not the window.
    let mut row = div()
        .id("media-viewer-counts")
        .w_full()
        .h(tokens::size::VIEWER_COUNTS_BAND())
        .flex()
        .items_center();
    row = if wide {
        row.justify_center().gap(tokens::size::VIEWER_COUNT_GAP())
    } else {
        // On a phone the five items spread across the whole width, as in
        // x-web's 480 lightbox, instead of keeping the desktop gap.
        row.justify_between().px(tokens::space::LG())
    };
    row.child(item(Icon::Reply, post.metrics.replies))
        .child(item(Icon::Repost, post.metrics.reposts))
        .child(item(Icon::Like, post.metrics.likes))
        .child(item(Icon::Views, post.metrics.views))
        .child(icon_el(Icon::Share, ink, tokens::icon::SM()))
}

/// The desktop reply pane: the post (without its media, which fills the
/// stage), then the reply-sort strip, a composer line and the replies.
fn post_pane(
    focal: Option<&Post>,
    replies: &[Post],
    pal: theme::Pal,
    window: &mut Window,
    cx: &mut Context<'_, MediaViewer>,
) -> AnyElement {
    let Some(post) = focal else {
        return div().into_any_element();
    };
    let mut shown = post.clone();
    shown.media.clear();
    let handler: PostActionHandler = std::rc::Rc::new(|_, _, _| {});
    let mut content = div()
        .id("media-viewer-pane")
        .flex()
        .flex_col()
        .child(focal_post(
            &shown,
            pal,
            std::rc::Rc::clone(&handler),
            false,
            0,
            window,
            cx,
        ))
        .child(sort_strip(pal))
        .child(reply_composer(pal, cx));
    for reply in replies.iter().take(8) {
        content = content.child(post_row(reply, pal, std::rc::Rc::clone(&handler)));
    }
    div()
        .w(tokens::size::VIEWER_PANE())
        .h_full()
        .bg(pal.bg)
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_l_1()
        .border_color(pal.border)
        // The pane scrolls like x-web's; clipping a taller post would hide its
        // header above the visible area.
        .child(
            div()
                .id("media-viewer-pane-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(content),
        )
        .into_any_element()
}

/// "Relevant" and "View quotes" above the pane's composer, at x-web's 13px.
fn sort_strip(pal: theme::Pal) -> impl IntoElement {
    div()
        .h(tokens::size::SORT_ROW())
        .px(tokens::space::LG())
        .flex()
        .items_start()
        .pt(tokens::space::XXS())
        .justify_between()
        .border_b_1()
        .border_color(pal.border)
        .with_text(tokens::type_scale::CAPTION())
        .font_weight(tokens::weight::MEDIUM)
        .text_color(pal.fg_secondary)
        .child(
            div()
                .flex()
                .items_center()
                .gap(tokens::space::XXS())
                .child("Relevant")
                .child(icon_el(
                    Icon::ChevronDown,
                    pal.fg_secondary,
                    tokens::icon::CONTEXT(),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(tokens::space::XXS())
                .child("View quotes")
                .child(icon_el(
                    Icon::ChevronRight,
                    pal.fg_secondary,
                    tokens::icon::CONTEXT(),
                )),
        )
}

/// The static "Post your reply" line in the pane.
fn reply_composer(pal: theme::Pal, cx: &mut Context<'_, MediaViewer>) -> AnyElement {
    let user = service::viewer(cx).unwrap_or_default();
    let (surface, _) = overlay_surface(pal, pal.accent);
    div()
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .flex()
        .items_center()
        .gap(tokens::space::SM())
        .border_b_1()
        .border_color(pal.border)
        .child(avatar(&user, tokens::avatar::MD(), pal))
        .child(
            div()
                .flex_1()
                .with_text(tokens::type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child("Post your reply"),
        )
        .child(
            surface
                .h(tokens::size::BUTTON())
                .px(tokens::space::LG())
                .rounded(tokens::radius::PILL())
                .when(!theme::high_contrast(), |el| el.opacity(0.5))
                .flex()
                .items_center()
                .with_text(tokens::type_scale::BODY())
                .font_weight(tokens::weight::BOLD)
                .child("Reply"),
        )
        .into_any_element()
}

/// The centered media: the inline video player when one is active, otherwise
/// the poster photo at its own aspect ratio. Clicking it is a no-op so the
/// backdrop close does not also fire (x-web keeps the viewer open when the
/// media itself is clicked).
fn media_frame(
    url: String,
    player: Option<Entity<VideoPlayer>>,
    frame: PhotoFrame,
    viewport: gpui::Size<gpui::Pixels>,
    alt_badge: Option<AnyElement>,
    pal: theme::Pal,
) -> impl IntoElement {
    // x.com's profile photo views: the avatar photo is a circle about 41% of
    // the window's short side (368 at 1280x900), the banner spans the window at
    // its 3:1. Post media keeps the usual contain.
    let picture = match frame {
        PhotoFrame::Media | PhotoFrame::Banner => false,
        PhotoFrame::Avatar => true,
    };
    let placeholder = backdrop(pal, tokens::color::VIEWER_CONTROL);
    let inner: AnyElement = if let Some(player) = player {
        player.into_any_element()
    } else if url.is_empty() || !crate::data::models::media_url_allowed(&url) {
        div().size_full().bg(placeholder).into_any_element()
    } else if picture {
        let short = f32::from(viewport.width.min(viewport.height));
        let diameter = gpui::px(short * 0.41);
        let radius = tokens::radius::PILL();
        // GPUI only rounds the image itself (a rounded wrapper clips with a
        // rectangular mask), so the radius rides the img like the avatar's.
        div()
            .size(diameter)
            .rounded(radius)
            .bg(placeholder)
            .child(
                img(url.clone())
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element()
    } else if frame == PhotoFrame::Banner {
        div()
            .w_full()
            .aspect_ratio(tokens::ratio::BANNER)
            .child(img(url.clone()).size_full().object_fit(ObjectFit::Cover))
            .into_any_element()
    } else {
        img(url)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    };
    div()
        .id("media-viewer-frame")
        .relative()
        .flex_1()
        .w_full()
        .min_h_0()
        .flex()
        .items_center()
        .justify_center()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(inner)
        .when_some(alt_badge, ParentElement::child)
}

fn close_control(
    focus: &FocusHandle,
    window: &Window,
    pal: theme::Pal,
    cx: &mut Context<'_, MediaViewer>,
) -> impl IntoElement {
    let (surface, ink) = overlay_surface(pal, tokens::color::VIEWER_CONTROL_SOFT);
    let control = surface
        .id("media-viewer-close")
        .size(tokens::size::BUTTON())
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon_el(Icon::Close, ink, tokens::icon::SM()))
        .on_click(cx.listener(|this, _, window, cx| {
            this.close(window, cx);
            cx.stop_propagation();
        }))
        .on_key_down(cx.listener(
            |this, event: &gpui::KeyDownEvent, window, cx| match viewer_key(
                event.keystroke.key.as_str(),
            ) {
                Some(ViewerKey::Close) => {
                    this.close(window, cx);
                    cx.stop_propagation();
                }
                Some(ViewerKey::Trap) => cx.stop_propagation(),
                None => {}
            },
        ));
    // x.com's lightbox close sits 12px in from both edges (its 36px control at
    // 12,12 on the 1280 photo and header-photo views). The ring helper makes
    // its element relative, so the absolute placement stays on a wrapper and
    // the control keeps the corner.
    div()
        .absolute()
        .top(tokens::space::MD())
        .left(tokens::space::MD())
        .child(crate::ui::components::track_focus_ring(
            control,
            Some(focus),
            window,
            pal,
        ))
}

/// Side arrow: prev on the left, next on the right, vertically centred.
fn arrow_control(
    is_next: bool,
    pal: theme::Pal,
    cx: &mut Context<'_, MediaViewer>,
) -> impl IntoElement {
    let (id, icon) = if is_next {
        ("media-viewer-next", Icon::ChevronRight)
    } else {
        ("media-viewer-prev", Icon::ChevronLeft)
    };
    let (surface, ink) = overlay_surface(pal, tokens::color::VIEWER_CONTROL_SOFT);
    let control = div()
        .absolute()
        .top_0()
        .bottom(tokens::size::VIEWER_COUNTS_BAND())
        .flex()
        .items_center()
        .px(tokens::space::MD())
        .id(id)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.step(if is_next { 1 } else { -1 }, cx);
            cx.stop_propagation();
        }))
        .child(
            surface
                .size(tokens::size::BUTTON())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_el(icon, ink, tokens::icon::SM())),
        );
    if is_next {
        control.right_0()
    } else {
        control.left_0()
    }
}

fn play_button(pal: theme::Pal) -> impl IntoElement {
    let (surface, ink) = overlay_surface(pal, tokens::color::VIEWER_CONTROL);
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            surface
                .size(tokens::size::PLAY_BADGE())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_el(Icon::Play, ink, tokens::icon::SM())),
        )
}

/// Opens GIFs and videos in the system browser when no player could start.
fn open_in_browser(url: String, pal: theme::Pal) -> impl IntoElement {
    let (surface, _) = overlay_surface(pal, pal.accent);
    surface
        .absolute()
        .bottom(tokens::space::XXL())
        .id("media-viewer-open-browser")
        .px(tokens::space::LG())
        .py(tokens::space::SM())
        .rounded_full()
        .with_text(tokens::type_scale::BODY())
        .font_weight(tokens::weight::BOLD)
        .child("Open in browser")
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            // Only X's own media hosts: the URL was chosen by the payload.
            if crate::data::models::media_url_allowed(&url) {
                crate::shell::open_external_url(cx, &url);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::{ViewerKey, pane_visible, stepped, viewer_key};
    use gpui::px;

    #[test]
    fn the_lightbox_closes_on_escape_and_traps_tab() {
        // Escape closes it and hands the keyboard back to its opener.
        assert_eq!(viewer_key("escape"), Some(ViewerKey::Close));
        // Tab (and Shift+Tab, the same key) stays inside the modal.
        assert_eq!(viewer_key("tab"), Some(ViewerKey::Trap));
        // The arrows stay on the viewer's key bindings, and Enter/Space are
        // the close button's own.
        for key in ["left", "right", "enter", "space", "up", "a"] {
            assert_eq!(viewer_key(key), None, "{key} is not the modal's");
        }
        assert_ne!(Some(ViewerKey::Close), Some(ViewerKey::Trap));
    }

    #[test]
    fn the_reply_pane_starts_at_the_desktop_breakpoint() {
        assert!(!pane_visible(px(480.0)), "phones are photo-only");
        assert!(!pane_visible(px(999.0)));
        assert!(pane_visible(px(1000.0)), "1000px gets the pane");
        assert!(pane_visible(px(1280.0)));
    }

    #[test]
    fn stepping_stops_at_both_ends() {
        assert_eq!(stepped(0, 2, 1), 1);
        assert_eq!(stepped(1, 2, 1), 1, "the last photo has no next");
        assert_eq!(stepped(0, 2, -1), 0, "the first has no previous");
        assert_eq!(stepped(0, 1, 1), 0, "a single photo never steps");
        assert_eq!(stepped(0, 0, 1), 0, "no media stays put");
    }
}
