//! GPUI video player with libmpv frames delivered from a dedicated worker.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use gpui::{
    Context, FocusHandle, ImageSource, Length, ObjectFit, Render, RenderImage, Task, Window, div,
    img, prelude::*,
};
use image::{Frame, RgbaImage};

use crate::{
    data::{Media, MediaKind},
    ui::{
        theme,
        tokens::{self, WithTextStyle},
    },
};

use super::mpv::Mpv;

const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const MAX_FRAME_WIDTH: u32 = 640;
const MAX_FRAME_HEIGHT: u32 = 360;

/// How many replaced frames the player keeps for the renderer to release.
///
/// One: the frame just replaced may still be in the sprite atlas for the frame
/// being painted, so it is let go on the next paint, a frame later. A player
/// whose row stopped being painted (scrolled out, its page left) would
/// otherwise pile up every frame the worker delivered - a 640x360 RGBA frame is
/// 900 KiB, so a second of playback is 27 MB.
const RETIRED_FRAMES: usize = 1;
static ACTIVE_GENERATION: AtomicU64 = AtomicU64::new(0);

enum PlayerMessage {
    Frame {
        bgr0: Vec<u8>,
        position_ms: Option<u64>,
        duration_ms: Option<u64>,
    },
    /// The media carries a subtitle track, so x-web's captions button shows.
    Captions,
    Failed(String),
}

#[derive(Clone, Copy)]
enum PlayerCommand {
    Pause(bool),
    Mute(bool),
    Seek(u64),
}

/// A video view that owns a software-rendered libmpv session and its controls.
pub struct VideoPlayer {
    focus: FocusHandle,
    kind: MediaKind,
    receiver: Receiver<PlayerMessage>,
    commands: Sender<PlayerCommand>,
    cancel: Arc<AtomicBool>,
    frame: Option<Arc<RenderImage>>,
    retired_frames: Vec<Arc<RenderImage>>,
    /// The post's still, shown until the first decoded frame arrives.
    poster: Option<String>,
    width: u32,
    height: u32,
    duration_ms: u64,
    elapsed_ms: u64,
    is_paused: bool,
    is_muted: bool,
    /// Whether the media carries captions (x-web's CC button). The payload has
    /// no flag: the worker asks mpv once the HLS manifest is parsed.
    has_captions: bool,
    frame_count: u64,
    task: Task<()>,
}

impl VideoPlayer {
    /// Creates a player view and starts decoding on a background thread.
    pub fn new(media: &Media, muted: bool, cx: &mut Context<'_, Self>) -> Self {
        let url = media.playable_url().unwrap_or_default().to_owned();
        let looping = media.kind == MediaKind::Gif;
        // Keep the mute control in sync with what the decoder starts with.
        let is_muted = looping || muted;
        let width = frame_width(media.width, media.height);
        let height = frame_height(media.width, media.height);
        let (sender, receiver) = mpsc::channel();
        let (command_sender, command_receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let generation = ACTIVE_GENERATION
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        log::debug!("video player: {width}x{height} surface, looping={looping}");

        let worker_result = thread::Builder::new()
            .name("xrs-video-render".to_owned())
            .spawn(move || {
                render_worker(
                    url,
                    width,
                    height,
                    looping,
                    is_muted,
                    generation,
                    worker_cancel,
                    sender,
                    command_receiver,
                );
            });
        if let Err(error) = worker_result {
            log::error!("failed to start video render worker: {error}");
        }
        let weak = cx.weak_entity();
        let task = cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(FRAME_INTERVAL).await;
                if weak.update(cx, VideoPlayer::receive_frames).is_err() {
                    break;
                }
            }
        });
        Self {
            focus: cx.focus_handle().tab_stop(true),
            kind: media.kind,
            receiver,
            commands: command_sender,
            cancel,
            frame: None,
            retired_frames: Vec::new(),
            poster: media
                .preview_url
                .clone()
                .filter(|poster| crate::data::models::image_url_allowed(poster).is_some()),
            width,
            height,
            duration_ms: media.duration_ms.unwrap_or_default(),
            elapsed_ms: 0,
            is_paused: false,
            is_muted,
            has_captions: crate::dev_aid::value("XRS_VIDEO_CAPTIONS")
                .is_some_and(|value| value == "1"),
            frame_count: 0,
            task,
        }
    }

    /// Current number of decoded frames, useful for playback diagnostics.
    #[expect(dead_code, reason = "queried by the video self-test diagnostics")]
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }

    fn receive_frames(&mut self, cx: &mut Context<'_, Self>) {
        let mut changed = false;
        loop {
            match self.receiver.try_recv() {
                Ok(PlayerMessage::Captions) => {
                    if !self.has_captions {
                        self.has_captions = true;
                        changed = true;
                    }
                }
                Ok(PlayerMessage::Frame {
                    mut bgr0,
                    position_ms,
                    duration_ms,
                }) => {
                    bgr0_to_gpui_bgra(&mut bgr0);
                    match RgbaImage::from_raw(self.width, self.height, bgr0) {
                        Some(buffer) => {
                            if let Some(old) = self.frame.take() {
                                self.retired_frames.push(old);
                            }
                            // Only the newest retired frame can still be on
                            // screen; the rest were never painted and must not
                            // pile up while the player goes unpainted.
                            for dropped in trim_retired(&mut self.retired_frames, RETIRED_FRAMES) {
                                cx.drop_image(dropped, None);
                            }
                            self.frame = Some(Arc::new(RenderImage::new(vec![Frame::new(buffer)])));
                            self.frame_count = self.frame_count.saturating_add(1);
                            if let Some(position_ms) = position_ms {
                                self.elapsed_ms = position_ms;
                            }
                            if let Some(duration_ms) = duration_ms {
                                self.duration_ms = duration_ms;
                            }
                            changed = true;
                        }
                        None => log::warn!(
                            "video frame did not fill the {}x{} surface",
                            self.width,
                            self.height
                        ),
                    }
                }
                Ok(PlayerMessage::Failed(error)) => {
                    log::warn!("video render worker stopped: {error}");
                    self.cancel.store(true, Ordering::Relaxed);
                    changed = true;
                    break;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn toggle_pause(&mut self, cx: &mut Context<'_, Self>) {
        self.is_paused = !self.is_paused;
        if self
            .commands
            .send(PlayerCommand::Pause(self.is_paused))
            .is_err()
        {
            log::debug!("video renderer is no longer accepting pause changes");
        }
        cx.notify();
    }

    fn toggle_mute(&mut self, cx: &mut Context<'_, Self>) {
        self.is_muted = !self.is_muted;
        if self
            .commands
            .send(PlayerCommand::Mute(self.is_muted))
            .is_err()
        {
            log::debug!("video renderer is no longer accepting mute changes");
        }
        cx.notify();
    }

    fn seek(&mut self, offset_ms: i64, cx: &mut Context<'_, Self>) {
        self.elapsed_ms = self.elapsed_ms.saturating_add_signed(offset_ms);
        if self.duration_ms > 0 {
            self.elapsed_ms = self.elapsed_ms.min(self.duration_ms);
        }
        if self
            .commands
            .send(PlayerCommand::Seek(self.elapsed_ms))
            .is_err()
        {
            log::debug!("video renderer is no longer accepting seek changes");
        }
        cx.notify();
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(super) fn shortcut(
        &mut self,
        action: super::VideoShortcut,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        use super::VideoShortcut;
        match action {
            VideoShortcut::PlayPause => self.toggle_pause(cx),
            VideoShortcut::Mute if self.kind == MediaKind::Gif => return false,
            VideoShortcut::Mute => self.toggle_mute(cx),
            VideoShortcut::Seek(offset_ms) => self.seek(offset_ms, cx),
            VideoShortcut::Fullscreen => window.toggle_fullscreen(),
        }
        true
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = &self.task;
    }
}

impl Render for VideoPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        for old in self.retired_frames.drain(..) {
            drop(window.drop_image(old));
        }
        let pal = theme::pal(cx);
        let image = self.frame.clone();
        // Fill the box it is given and let the image contain itself: the
        // timeline cell already carries the post's aspect and the viewer
        // hands over the whole window.
        let rounded = tokens::radius::MEDIA();
        div()
            .id("video-player")
            .aria_label("Video player")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(rounded)
            .bg(if theme::high_contrast() {
                pal.bg
            } else {
                tokens::color::VIDEO_SURFACE
            })
            .when_some(image, |el, frame| {
                el.child(
                    img(ImageSource::Render(frame))
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .rounded(rounded),
                )
            })
            .when(self.frame.is_none(), |el| {
                el.when_some(self.poster.clone(), |el, poster| {
                    el.child(
                        img(poster)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded(rounded),
                    )
                })
            })
            .child(controls(self, pal, cx))
            .when(
                self.focus.is_focused(window) && crate::ui::focus_visible::ring_paints(),
                |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(rounded)
                            .border_2()
                            .border_color(pal.accent),
                    )
                },
            )
    }
}

/// What the video bar's settings and picture-in-picture buttons say: the
/// controls are drawn for x-web's bar but have no menu or floating-player
/// surface here.
const VIDEO_CAPTIONS_MESSAGE: &str = "Captions aren't available in xrs";
const VIDEO_SETTINGS_MESSAGE: &str = "Video settings isn't available in xrs";
const VIDEO_PIP_MESSAGE: &str = "Picture-in-picture isn't available in xrs";

#[expect(
    clippy::too_many_lines,
    reason = "the control bar lays out every x-web player affordance in one row"
)]
fn controls(
    player: &VideoPlayer,
    pal: theme::Pal,
    cx: &mut Context<'_, VideoPlayer>,
) -> impl IntoElement {
    let high_contrast = theme::high_contrast();
    let ink = if high_contrast {
        pal.fg
    } else {
        tokens::color::ON_ACCENT
    };
    let paused = player.is_paused;
    let muted = player.is_muted;
    let elapsed = format_time(player.elapsed_ms);
    let duration = format_time(player.duration_ms);
    let progress = if player.duration_ms > 0 {
        (player.elapsed_ms as f32 / player.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // x-web's bar is a dark gradient over the picture with white controls, in
    // both themes; the buttons sit 36px with a 4px inset and the clock reads
    // 15px. The top padding gives the fade room above the buttons.
    // x-web shows the CC control only when the video carries captions; ours
    // is visual-only and explains that captions cannot be drawn here.
    let captions = player.has_captions.then(|| {
        div()
            .id("video-captions")
            .size(tokens::size::BUTTON())
            .flex()
            .items_center()
            .justify_center()
            .text_color(ink)
            .child(crate::ui::icons::icon_el(
                crate::ui::icons::Icon::Captions,
                ink,
                tokens::icon::CONTROL(),
            ))
            .on_click(|_, _, cx| {
                crate::shell::toast::show_message(cx, VIDEO_CAPTIONS_MESSAGE);
            })
            .into_any_element()
    });
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .px(tokens::space::XS())
        .pt(tokens::space::XXL())
        .pb(tokens::space::XS())
        .when(high_contrast, |el| el.pt(tokens::space::XS()).bg(pal.bg).border_t_1().border_color(ink))
        .when(!high_contrast, |el| el.bg(gpui::linear_gradient(
            180.0,
            gpui::linear_color_stop(
                tokens::with_alpha(tokens::color::VIEWER_STAGE, 0.0),
                0.0,
            ),
            gpui::linear_color_stop(
                tokens::with_alpha(
                    tokens::color::VIEWER_STAGE,
                    tokens::alpha::VIDEO_BAR,
                ),
                1.0,
            ),
        )))
        .flex()
        .items_center()
        .gap(tokens::space::SM())
        .child(
            div()
                .id("video-play-pause")
                .size(tokens::size::BUTTON())
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .child(crate::ui::icons::icon_el(
                    if paused {
                        crate::ui::icons::Icon::Play
                    } else {
                        crate::ui::icons::Icon::MediaPause
                    },
                    ink,
                    tokens::icon::CONTROL(),
                ))
                .on_click(cx.listener(|player, _, _, cx| player.toggle_pause(cx))),
        )
        .child(
            div()
                .id("video-progress")
                .flex_1()
                .h(tokens::space::XS())
                .rounded_full()
                .bg(tokens::with_alpha(ink, tokens::alpha::VIDEO_TRACK))
                .when(high_contrast, |el| el.bg(pal.bg).border_1().border_color(ink))
                .child(
                    div()
                        .h_full()
                        .w(Length::Definite(gpui::DefiniteLength::Fraction(progress)))
                        .rounded_full()
                        .bg(ink),
                )
                .on_click(cx.listener(|player, _, _, cx| player.seek(5_000, cx))),
        )
        .child(
            div()
                .with_text(tokens::type_scale::BODY())
                .text_color(ink)
                .child(format!("{elapsed} / {duration}")),
        )
        .when_some(captions, ParentElement::child)
        .child(
            div()
                .id("video-mute")
                .size(tokens::size::BUTTON())
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .child(crate::ui::icons::icon_el(
                    if muted {
                        crate::ui::icons::Icon::MediaSoundOff
                    } else {
                        crate::ui::icons::Icon::MediaSound
                    },
                    ink,
                    tokens::icon::CONTROL(),
                ))
                .on_click(cx.listener(|player, _, _, cx| player.toggle_mute(cx))),
        )
        // x-web's bar carries settings and picture-in-picture beside mute; we
        // draw both and explain that they have no surface here.
        .child(
            div()
                .id("video-settings")
                .size(tokens::size::BUTTON())
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .child(crate::ui::icons::icon_el(
                    crate::ui::icons::Icon::Settings,
                    ink,
                    tokens::icon::CONTROL(),
                ))
                .on_click(|_, _, cx| {
                    crate::shell::toast::show_message(cx, VIDEO_SETTINGS_MESSAGE);
                }),
        )
        .child(
            div()
                .id("video-pip")
                .size(tokens::size::BUTTON())
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .child(crate::ui::icons::icon_el(
                    crate::ui::icons::Icon::PictureInPicture,
                    ink,
                    tokens::icon::CONTROL(),
                ))
                .on_click(|_, _, cx| {
                    crate::shell::toast::show_message(cx, VIDEO_PIP_MESSAGE);
                }),
        )
        // x-web's player carries a full-screen control at its right edge.
        .child(
            div()
                .id("video-fullscreen")
                .size(tokens::size::BUTTON())
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .child(crate::ui::icons::icon_el(
                    crate::ui::icons::Icon::Fullscreen,
                    ink,
                    tokens::icon::CONTROL(),
                ))
                .on_click(|_, window, _| window.toggle_fullscreen()),
        )
}

#[expect(
    clippy::too_many_arguments,
    reason = "worker arguments isolate its player, thread state and channels"
)]
#[expect(
    clippy::too_many_lines,
    reason = "the worker owns the playback, sampling, reporting and frame-delivery loop"
)]
fn render_worker(
    url: String,
    width: u32,
    height: u32,
    looping: bool,
    muted: bool,
    generation: u64,
    cancelled: Arc<AtomicBool>,
    sender: Sender<PlayerMessage>,
    commands: Receiver<PlayerCommand>,
) {
    let is_self_test = crate::dev_aid::value("XRS_VIDEO_TEST").as_deref() == Some(url.as_str());
    // A GIF loops silently; an autoplaying timeline row is muted too, while a
    // video the reader opened keeps its sound.
    let player = match Mpv::open(&url, looping, muted) {
        Ok(player) => player,
        Err(error) => {
            if sender
                .send(PlayerMessage::Failed(format!("{error:#}")))
                .is_err()
            {
                log::debug!("video player closed before startup failure was delivered");
            }
            return;
        }
    };
    let mut last_report = Instant::now();
    let mut frames = 0_u64;
    let started = Instant::now();
    let mut pixel_reported = false;
    // Captions live in the HLS manifest, not the tweet payload: mpv knows the
    // track list once the file is parsed, so retry briefly after the load.
    let mut captions_found = false;
    let mut next_caption_check = Instant::now() + Duration::from_millis(700);
    while !cancelled.load(Ordering::Relaxed)
        && ACTIVE_GENERATION.load(Ordering::Relaxed) == generation
    {
        while let Ok(command) = commands.try_recv() {
            let result = match command {
                PlayerCommand::Pause(value) => {
                    player.command(&["set", "pause", if value { "yes" } else { "no" }])
                }
                PlayerCommand::Mute(value) => {
                    player.command(&["set", "mute", if value { "yes" } else { "no" }])
                }
                PlayerCommand::Seek(time) => {
                    player.command(&["seek", &format!("{:.3}", time as f64 / 1_000.0), "absolute"])
                }
            };
            if let Err(error) = result {
                log::debug!("failed to apply libmpv control: {error:#}");
            }
        }
        if !captions_found
            && Instant::now() >= next_caption_check
            && started.elapsed() < Duration::from_secs(15)
        {
            captions_found = player.has_subtitles();
            if captions_found && sender.send(PlayerMessage::Captions).is_err() {
                break;
            }
            next_caption_check = Instant::now() + Duration::from_secs(1);
        }
        match player.render_frame(width, height) {
            Ok(frame) => {
                frames = frames.saturating_add(1);
                if is_self_test && !pixel_reported && started.elapsed() >= Duration::from_secs(3) {
                    let sample_len = frame.len().min(4096);
                    let mean = if sample_len == 0 {
                        0.0
                    } else {
                        frame[..sample_len]
                            .iter()
                            .map(|value| f64::from(*value))
                            .sum::<f64>()
                            / sample_len as f64
                    };
                    let center = ((height / 2 * width + width / 2) * 4) as usize;
                    if let Some(pixel) = frame.get(center..center + 4) {
                        log::info!(
                            "video self-test decoded center BGR0={},{},{},{} sample_mean={mean:.2}",
                            pixel[0],
                            pixel[1],
                            pixel[2],
                            pixel[3]
                        );
                    } else {
                        log::warn!(
                            "video self-test center pixel offset outside frame ({center}, {} bytes)",
                            frame.len()
                        );
                    }
                    pixel_reported = true;
                }
                let position_ms = player
                    .property_double("time-pos")
                    .ok()
                    .flatten()
                    .and_then(seconds_to_milliseconds);
                let duration_ms = player
                    .property_double("duration")
                    .ok()
                    .flatten()
                    .and_then(seconds_to_milliseconds);
                if sender
                    .send(PlayerMessage::Frame {
                        bgr0: frame,
                        position_ms,
                        duration_ms,
                    })
                    .is_err()
                {
                    break;
                }
                if is_self_test && last_report.elapsed() >= Duration::from_secs(5) {
                    log::info!("video self-test: rendered {frames} frames in five seconds");
                    last_report = Instant::now();
                }
            }
            Err(error) => {
                if sender
                    .send(PlayerMessage::Failed(format!("{error:#}")))
                    .is_err()
                {
                    log::debug!("video player closed before render failure was delivered");
                }
                break;
            }
        }
        thread::park_timeout(FRAME_INTERVAL);
    }
}

fn frame_width(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return MAX_FRAME_WIDTH;
    }
    if width <= MAX_FRAME_WIDTH && height <= MAX_FRAME_HEIGHT {
        return width;
    }
    if u64::from(width) * u64::from(MAX_FRAME_HEIGHT)
        > u64::from(height) * u64::from(MAX_FRAME_WIDTH)
    {
        MAX_FRAME_WIDTH
    } else {
        (u64::from(width) * u64::from(MAX_FRAME_HEIGHT) / u64::from(height))
            .clamp(1, u64::from(MAX_FRAME_WIDTH))
            .try_into()
            .unwrap_or(MAX_FRAME_WIDTH)
    }
}

fn frame_height(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return MAX_FRAME_HEIGHT;
    }
    if width <= MAX_FRAME_WIDTH && height <= MAX_FRAME_HEIGHT {
        return height;
    }
    if u64::from(width) * u64::from(MAX_FRAME_HEIGHT)
        > u64::from(height) * u64::from(MAX_FRAME_WIDTH)
    {
        (u64::from(height) * u64::from(MAX_FRAME_WIDTH) / u64::from(width))
            .clamp(1, u64::from(MAX_FRAME_HEIGHT))
            .try_into()
            .unwrap_or(MAX_FRAME_HEIGHT)
    } else {
        MAX_FRAME_HEIGHT
    }
}

fn format_time(milliseconds: u64) -> String {
    let seconds = milliseconds / 1_000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn seconds_to_milliseconds(seconds: f64) -> Option<u64> {
    if seconds.is_finite() && seconds >= 0.0 {
        (seconds * 1_000.0).round().to_string().parse().ok()
    } else {
        None
    }
}

/// Keeps the newest `keep` frames of `frames`, returning the ones dropped.
///
/// The dropped frames are handed back so the caller can take them out of the
/// sprite atlas; a bare drop would leave their textures there for the life of
/// the window.
fn trim_retired(frames: &mut Vec<Arc<RenderImage>>, keep: usize) -> Vec<Arc<RenderImage>> {
    if frames.len() <= keep {
        return Vec::new();
    }
    frames.drain(..frames.len() - keep).collect()
}

/// libmpv's `bgr0` byte order already matches `RenderImage`'s BGRA storage;
/// fill the unused fourth byte as opaque without swapping red and blue.
fn bgr0_to_gpui_bgra(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::{bgr0_to_gpui_bgra, trim_retired};
    use gpui::RenderImage;
    use std::sync::Arc;

    /// One black frame, built the way the player builds its own.
    fn frame() -> Arc<RenderImage> {
        let buffer = image::RgbaImage::from_raw(2, 2, vec![0_u8; 16]).expect("a full buffer");
        Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
    }

    #[test]
    fn only_the_newest_replaced_frame_is_kept() {
        let mut frames: Vec<Arc<RenderImage>> = Vec::new();
        for _ in 0..5 {
            frames.push(frame());
            let dropped = trim_retired(&mut frames, 1);
            assert!(dropped.len() <= 4);
        }
        assert_eq!(frames.len(), 1, "the queue never grows past the bound");
        // The newest frame is the one kept: the oldest four were handed back.
        let mut queue: Vec<Arc<RenderImage>> = (0..4).map(|_| frame()).collect();
        let newest = queue.last().map(Arc::as_ptr);
        let dropped = trim_retired(&mut queue, 1);
        assert_eq!(dropped.len(), 3);
        assert_eq!(queue.first().map(Arc::as_ptr), newest);
    }

    #[test]
    fn a_queue_inside_the_bound_is_left_alone() {
        let mut frames = vec![frame()];
        assert_eq!(trim_retired(&mut frames, 1).len(), 0);
        assert_eq!(frames.len(), 1);
        let mut empty: Vec<Arc<RenderImage>> = Vec::new();
        assert_eq!(trim_retired(&mut empty, 1).len(), 0);
    }

    #[test]
    fn bgr0_channels_match_gpui_bgra_without_swapping() {
        let mut pixel = [32, 72, 77, 0];
        bgr0_to_gpui_bgra(&mut pixel);
        assert_eq!(pixel, [32, 72, 77, 255]);
    }

    #[test]
    fn incomplete_trailing_bytes_are_ignored() {
        let mut pixels = [32, 72, 77, 0, 1, 2];
        bgr0_to_gpui_bgra(&mut pixels);
        assert_eq!(pixels, [32, 72, 77, 255, 1, 2]);
    }
}
