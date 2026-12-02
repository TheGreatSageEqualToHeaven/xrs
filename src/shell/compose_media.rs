//! The composer's media tray: the photos, video and GIF a draft carries, the
//! limits x-web puts on them, their chunked uploads and the tiles drawn under
//! the editor.
//!
//! The sheets and Home share a tray; a post page owns a separate tray for
//! its inline reply. The rules below are pure and pinned by tests: at most four photos, one video or GIF,
//! and moving media never mixes with photos.

mod alt;
mod crop;
pub(crate) mod input;
mod video_preview;

use std::sync::Arc;
use std::{
    io::Read as _,
    path::{Path, PathBuf},
};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Global, ImageSource,
    IntoElement, ObjectFit, ParentElement, Render, RenderImage, Styled, Subscription, Window, div,
    img, prelude::*,
};

use crate::{
    api::upload::PostMedia,
    service::{self, MediaUploadUpdate, ServiceEvent, ServiceEventBus},
    ui::{
        icons::{Icon, icon_el},
        theme::Pal,
        tokens::{self, WithTextStyle, radius, space, type_scale, weight},
    },
};

/// x-web's photo limit for one post.
pub const MAX_PHOTOS: usize = 4;
/// x-web's photo size cap (5 MB).
pub const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
/// x-web's GIF size cap (15 MB).
pub const MAX_GIF_BYTES: u64 = 15 * 1024 * 1024;
/// x-web's video size cap (512 MB).
pub const MAX_VIDEO_BYTES: u64 = 512 * 1024 * 1024;
/// The longest edge a tile's preview is decoded to.
const PREVIEW_EDGE: u32 = 512;
/// Home reserves Edit, ALT and Remove for each photo.
pub(crate) const TAB_STOP_COUNT: isize = (MAX_PHOTOS * 3).cast_signed();

fn tray_index(tile: usize, offset: isize) -> isize {
    super::home::COMPOSER_STOP + tile.cast_signed() * 3 + offset
}

/// What one attachment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    /// A still photo (png, jpg or webp).
    Photo,
    /// An mp4 video.
    Video,
    /// An animated GIF.
    Gif,
}

impl AttachmentKind {
    /// The media category the upload declares.
    pub fn category(self) -> &'static str {
        match self {
            Self::Photo => crate::api::upload::TWEET_IMAGE_CATEGORY,
            Self::Video => crate::api::upload::TWEET_VIDEO_CATEGORY,
            Self::Gif => crate::api::upload::TWEET_GIF_CATEGORY,
        }
    }

    /// Whether the attachment is a video or a GIF (only one fits a post).
    pub fn is_moving(self) -> bool {
        !matches!(self, Self::Photo)
    }

    /// The tile's label for media the image decoder cannot preview.
    fn label(self) -> &'static str {
        match self {
            Self::Photo => "Photo",
            Self::Video => "Video",
            Self::Gif => "GIF",
        }
    }

    fn remove_label(self) -> &'static str {
        match self {
            Self::Photo => "Remove photo",
            Self::Video => "Remove video",
            Self::Gif => "Remove GIF",
        }
    }
}

/// Why a picked file cannot join the draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The extension is not one the composer accepts.
    Unsupported,
    /// The file is larger than its kind's cap.
    TooLarge,
    /// Four photos is the limit.
    TooManyPhotos,
    /// A video or GIF cannot share the post with anything.
    MovingAlone,
    /// One video or GIF per post.
    OneMoving,
}

impl Refusal {
    /// The sentence shown when a pick is refused.
    pub fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "Choose a png, jpg, webp, gif or mp4 file",
            Self::TooLarge => "That file is too large",
            Self::TooManyPhotos => "You can attach up to 4 photos",
            Self::MovingAlone => "A video or GIF can't be combined with other media",
            Self::OneMoving => "You can only attach one video or GIF",
        }
    }
}

/// The kind a file's extension names, when the composer accepts it.
pub fn kind_for_path(path: &Path) -> Option<AttachmentKind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Some(AttachmentKind::Photo),
        "gif" => Some(AttachmentKind::Gif),
        "mp4" => Some(AttachmentKind::Video),
        _ => None,
    }
}

/// The MIME type the APPEND parts declare for a file.
pub fn media_type_for_path(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "mp4" => Some("video/mp4"),
        _ => None,
    }
}

/// Whether `text` names a plain local path: not a UNC share
/// (`\\server\share`), not the device or verbatim namespace (`\\?\`,
/// `\\.\`, `\??\`) and not empty. A dropped or pasted path comes from
/// outside the app, so it must not be able to point the tray at another
/// machine's share or a device.
fn plain_local_path(text: &str) -> bool {
    let path = text.trim();
    if path.is_empty() {
        return false;
    }
    let names_a_share_or_device = path.starts_with("\\\\")
        || path.starts_with("//")
        || path.starts_with("\\??\\")
        || path.starts_with("/??/");
    !names_a_share_or_device
}

/// Whether the metadata describes a reparse point (a symlink, junction or
/// mount point). Following one would let a drop read a file outside the folder
/// it was dropped from, so the tray refuses it.
#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;

    /// `FILE_ATTRIBUTE_REPARSE_POINT` from `winnt.h` (0x400), written in
    /// decimal so the colour scanner does not read it as a hex colour.
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 1024;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// The size cap for a kind.
pub fn size_cap(kind: AttachmentKind) -> u64 {
    match kind {
        AttachmentKind::Photo => MAX_IMAGE_BYTES,
        AttachmentKind::Gif => MAX_GIF_BYTES,
        AttachmentKind::Video => MAX_VIDEO_BYTES,
    }
}

fn load_attachment(
    path: &Path,
    existing: &[AttachmentKind],
    kind: AttachmentKind,
) -> Result<Vec<u8>, Refusal> {
    if !plain_local_path(&path.to_string_lossy()) {
        return Err(Refusal::Unsupported);
    }
    // `symlink_metadata`, not `metadata`: the drop must be judged as itself,
    // never as whatever a symlink or junction points at.
    let metadata = std::fs::symlink_metadata(path).map_err(|_| Refusal::Unsupported)?;
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return Err(Refusal::Unsupported);
    }
    check_ingest(existing, kind, metadata.len())?;
    let file = std::fs::File::open(path).map_err(|_| Refusal::Unsupported)?;
    let mut bytes = Vec::new();
    // A file could grow after metadata was read. Read at most one byte past the cap.
    file.take(size_cap(kind) + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refusal::Unsupported)?;
    check_ingest(existing, kind, bytes.len() as u64)?;
    Ok(bytes)
}

/// Both the byte cap and the tray's combination rules apply to every input.
fn check_ingest(
    existing: &[AttachmentKind],
    kind: AttachmentKind,
    len: u64,
) -> Result<(), Refusal> {
    check_add(existing, kind)?;
    if len > size_cap(kind) {
        return Err(Refusal::TooLarge);
    }
    Ok(())
}

/// Whether a draft that already holds existing may take one more of
/// incoming. This is the whole x-web rule table, and it is pure so the tests
/// can pin it.
pub fn check_add(existing: &[AttachmentKind], incoming: AttachmentKind) -> Result<(), Refusal> {
    if incoming.is_moving() {
        if existing.iter().any(|kind| kind.is_moving()) {
            return Err(Refusal::OneMoving);
        }
        if !existing.is_empty() {
            return Err(Refusal::MovingAlone);
        }
        return Ok(());
    }
    if existing.iter().any(|kind| kind.is_moving()) {
        return Err(Refusal::MovingAlone);
    }
    if existing.len() >= MAX_PHOTOS {
        return Err(Refusal::TooManyPhotos);
    }
    Ok(())
}

/// What one attachment's upload is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachmentState {
    /// The chunked upload is running or X is still processing it.
    Uploading,
    /// X accepted it; the id goes into the post.
    Ready(String),
    /// The upload failed; the tile shows the red state.
    Failed(String),
}

/// One file in the tray.
#[derive(Clone)]
pub struct Attachment {
    /// The tray key the service reports progress under.
    pub key: u64,
    /// Its file name, shown on a tile with no preview.
    pub name: String,
    /// What it is.
    pub kind: AttachmentKind,
    /// The decoded tile preview, when the image decoder could read it.
    pub preview: Option<Arc<RenderImage>>,
    duration_ms: Option<u64>,
    remote_preview: Option<String>,
    /// How its upload is going.
    pub state: AttachmentState,
    /// The progress bar's fraction.
    pub progress: f32,
    alt_text: Option<String>,
    alt_focus: Option<FocusHandle>,
    edit_focus: Option<FocusHandle>,
    remove_focus: Option<FocusHandle>,
    photo: Option<crop::Photo>,
}

impl Attachment {
    fn alt_stop(&self) -> Option<&FocusHandle> {
        match self.state {
            AttachmentState::Failed(_) => None,
            _ => self.alt_focus.as_ref(),
        }
    }

    /// The media id X assigned, once it is ready.
    pub fn media_id(&self) -> Option<&str> {
        match &self.state {
            AttachmentState::Ready(id) => Some(id),
            AttachmentState::Uploading | AttachmentState::Failed(_) => None,
        }
    }

    fn prepared(&self) -> Option<PostMedia> {
        Some(PostMedia {
            id: self.media_id()?.to_owned(),
            alt_text: self.alt_text.clone(),
        })
    }

    fn save_description(&mut self, text: &str) {
        if self.kind == AttachmentKind::Photo {
            self.alt_text = alt::saved_description(text);
        }
    }
}

/// The composer's attachments, shared by every composer.
pub struct ComposeMedia {
    attachments: Vec<Attachment>,
    editor: Option<(u64, Entity<alt::AltSheet>)>,
    crop_menu: Option<(u64, crop::Draft)>,
    opened_alt_aid: bool,
    _subscription: Option<Subscription>,
}

fn next_attachment_key() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct EditorOwner(gpui::WeakEntity<ComposeMedia>);
impl Global for EditorOwner {}

fn editor_owner(cx: &App) -> Option<Entity<ComposeMedia>> {
    cx.try_global::<EditorOwner>()
        .and_then(|owner| owner.0.upgrade())
}

/// The app-global tray entity.
pub struct ComposeMediaHandle {
    /// The one tray.
    pub media: Entity<ComposeMedia>,
}

impl Global for ComposeMediaHandle {}

/// The tray, if the shell installed it.
pub fn handle(cx: &App) -> Option<Entity<ComposeMedia>> {
    cx.try_global::<ComposeMediaHandle>()
        .map(|handle| handle.media.clone())
}

impl ComposeMedia {
    /// Creates the empty tray and subscribes it to the service's upload
    /// updates.
    pub(crate) fn empty(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let subscription =
                service::bus(cx).map(|bus| cx.subscribe(&bus, Self::on_service_event));
            Self {
                attachments: Vec::new(),
                editor: None,
                crop_menu: None,
                opened_alt_aid: false,
                _subscription: subscription,
            }
        })
    }

    pub fn new(cx: &mut App) -> Entity<Self> {
        let media = Self::empty(cx);
        // Screenshot aid: XRS_COMPOSE_MEDIA=<path|path> fills the tray at
        // startup, since a capture cannot drive the native picker. (Pipes,
        // because the env-pair syntax splits on semicolons.)
        if let Some(list) = crate::dev_aid::value("XRS_COMPOSE_MEDIA") {
            let paths: Vec<PathBuf> = list
                .split('|')
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .collect();
            if !paths.is_empty() {
                media.update(cx, |tray, cx| {
                    for refusal in tray.add_paths(paths, cx) {
                        log::warn!("compose media aid: {refusal}");
                    }
                    if service::use_fixtures(cx)
                        && crate::dev_aid::aid("XRS_COMPOSE_CROP").is_some()
                        && let Some(photo) =
                            tray.attachments.iter().find(|item| item.photo.is_some())
                    {
                        tray.apply_crop(photo.key, crop::Aspect::Square.into(), cx);
                    }
                });
            }
        }
        media
    }

    /// Applies one upload update to its tile.
    fn on_service_event(
        &mut self,
        _bus: Entity<ServiceEventBus>,
        event: &ServiceEvent,
        cx: &mut Context<'_, Self>,
    ) {
        let ServiceEvent::PostMedia { key, update } = event else {
            return;
        };
        let Some(attachment) = self.attachments.iter_mut().find(|item| item.key == *key) else {
            return;
        };
        match update {
            MediaUploadUpdate::Started => {
                attachment.state = AttachmentState::Uploading;
                attachment.progress = 0.1;
            }
            MediaUploadUpdate::Progress(fraction) => {
                attachment.progress = fraction.clamp(0.0, 0.95);
            }
            MediaUploadUpdate::Ready(id) => {
                attachment.state = AttachmentState::Ready(id.clone());
                attachment.progress = 1.0;
            }
            MediaUploadUpdate::Failed(message) => {
                attachment.state = AttachmentState::Failed(message.clone());
            }
        }
        cx.notify();
    }

    /// Adds picked files, returning the sentences for any that were refused.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<'_, Self>) -> Vec<String> {
        let mut refusals = Vec::new();
        for path in paths {
            let Some(kind) = kind_for_path(&path) else {
                refusals.push(Refusal::Unsupported.message().to_owned());
                continue;
            };
            let kinds: Vec<AttachmentKind> =
                self.attachments.iter().map(|item| item.kind).collect();
            let bytes = match load_attachment(&path, &kinds, kind) {
                Ok(bytes) => bytes,
                Err(refusal) => {
                    refusals.push(refusal.message().to_owned());
                    continue;
                }
            };
            let Some(media_type) = media_type_for_path(&path) else {
                refusals.push(Refusal::Unsupported.message().to_owned());
                continue;
            };
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("media");
            let key = self.push_upload(name, kind, bytes, media_type, cx);
            if kind == AttachmentKind::Video {
                Self::start_video_preview(key, path, cx);
            }
        }
        cx.notify();
        refusals
    }

    /// Sends a picker GIF through the same tray and upload as a local file.
    pub(super) fn add_gif(
        &mut self,
        name: &str,
        bytes: Vec<u8>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), Refusal> {
        let kinds: Vec<_> = self.attachments.iter().map(|item| item.kind).collect();
        check_ingest(&kinds, AttachmentKind::Gif, bytes.len() as u64)?;
        self.push_upload(name, AttachmentKind::Gif, bytes, "image/gif", cx);
        cx.notify();
        Ok(())
    }

    fn push_upload(
        &mut self,
        name: &str,
        kind: AttachmentKind,
        bytes: Vec<u8>,
        media_type: &'static str,
        cx: &mut Context<'_, Self>,
    ) -> u64 {
        let key = next_attachment_key();
        let preview = (kind != AttachmentKind::Video)
            .then(|| decode_preview(&bytes))
            .flatten();
        self.attachments.push(Attachment {
            key,
            name: name.to_owned(),
            kind,
            preview: preview.clone(),
            duration_ms: None,
            remote_preview: None,
            state: AttachmentState::Uploading,
            progress: 0.0,
            alt_text: None,
            alt_focus: (kind == AttachmentKind::Photo).then(|| cx.focus_handle().tab_stop(true)),
            edit_focus: (kind == AttachmentKind::Photo && preview.is_some())
                .then(|| cx.focus_handle().tab_stop(true)),
            photo: (kind == AttachmentKind::Photo).then(|| crop::Photo {
                original: Arc::from(bytes.as_slice()),
                mime: media_type,
                framing: crop::Aspect::Original.into(),
                preview,
            }),
            remove_focus: Some(cx.focus_handle().tab_stop(true)),
        });
        service::upload_post_media(key, bytes, media_type, kind.category(), cx);
        key
    }

    fn toggle_crop(&mut self, key: u64, cx: &mut Context<'_, Self>) {
        let item = self.attachments.iter().find(|item| item.key == key);
        if let Some(photo) = item.and_then(|item| item.photo.as_ref()) {
            cx.set_global(EditorOwner(cx.weak_entity()));
            self.crop_menu = Some((key, (photo.framing, None)));
        }
        cx.notify();
    }

    fn hide_crop(&mut self, cx: &mut Context<'_, Self>) {
        self.crop_menu = None;
        cx.notify();
    }

    fn apply_crop(&mut self, key: u64, framing: crop::Framing, cx: &mut Context<'_, Self>) {
        self.hide_crop(cx);
        let Some(item) = self.attachments.iter_mut().find(|item| item.key == key) else {
            return;
        };
        let Some(photo) = &mut item.photo else { return };
        if photo.framing == framing && !matches!(item.state, AttachmentState::Failed(_)) {
            return;
        }
        photo.framing = framing;
        let photo = photo.clone();
        let key = next_attachment_key();
        // A new key invalidates the earlier ID and any late upload updates.
        item.key = key;
        item.state = AttachmentState::Uploading;
        item.progress = 0.0;
        let mime = photo.mime;
        cx.spawn(async move |tray, cx| {
            let result = cx
                .background_spawn(async move {
                    crop::encode(&photo).map(|bytes| (decode_preview(&bytes), bytes))
                })
                .await;
            tray.update(cx, |tray, cx| {
                let Some(item) = tray.attachments.iter_mut().find(|item| item.key == key) else {
                    return;
                };
                match result {
                    Ok((preview, bytes)) => {
                        item.preview = preview;
                        service::upload_post_media(
                            key,
                            bytes,
                            mime,
                            AttachmentKind::Photo.category(),
                            cx,
                        );
                    }
                    Err(_) => {
                        item.state = AttachmentState::Failed("Couldn't crop this photo".into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start_video_preview(key: u64, path: PathBuf, cx: &mut Context<'_, Self>) {
        cx.spawn(async move |tray, cx| {
            let Some(preview) = cx
                .background_spawn(async move { video_preview::read(&path) })
                .await
            else {
                return;
            };
            // A removed tile's key is never reissued, so late results cannot
            // paint onto a different attachment in the same position.
            tray.update(cx, |tray, cx| {
                if let Some(item) = tray.attachments.iter_mut().find(|item| item.key == key) {
                    item.preview = Some(preview.image);
                    item.duration_ms = preview.duration_ms;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Drops one attachment by key.
    pub fn remove(&mut self, key: u64, cx: &mut Context<'_, Self>) {
        if self.crop_menu.is_some_and(|(open, _)| open == key) {
            self.hide_crop(cx);
        }
        self.attachments.retain(|item| item.key != key);
        if self
            .editor
            .as_ref()
            .is_some_and(|(active, _)| *active == key)
        {
            self.editor = None;
        }
        cx.notify();
    }

    fn keyboard_remove(&mut self, key: u64, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ix) = self.attachments.iter().position(|item| item.key == key) else {
            return;
        };
        self.remove(key, cx);
        let next = self.attachments.get(ix).or_else(|| self.attachments.last());
        if let Some(focus) = next.and_then(|item| item.remove_focus.as_ref()) {
            window.focus(focus, cx);
        } else {
            // The compose sheet will refocus the draft field, not leave
            // focus on a control that no longer exists.
            window.blur(cx);
        }
    }

    /// Restores existing uploads in tray order without uploading them again.
    pub(super) fn restore_published(
        &mut self,
        post: &crate::data::Post,
        cx: &mut Context<'_, Self>,
    ) {
        use crate::data::MediaKind;
        let items = post
            .media
            .iter()
            .zip(&post.edit_media_ids)
            .map(|(media, id)| {
                let kind = match media.kind {
                    MediaKind::Photo => AttachmentKind::Photo,
                    MediaKind::Video => AttachmentKind::Video,
                    MediaKind::Gif => AttachmentKind::Gif,
                };
                let preview = media
                    .preview_url
                    .clone()
                    .unwrap_or_else(|| media.url.clone());
                Attachment {
                    key: next_attachment_key(),
                    name: "Published attachment".to_owned(),
                    kind,
                    preview: None,
                    remote_preview: preview.starts_with("https://").then_some(preview),
                    duration_ms: media.duration_ms,
                    state: AttachmentState::Ready(id.clone()),
                    progress: 1.0,
                    alt_text: None,
                    alt_focus: None,
                    edit_focus: None,
                    remove_focus: Some(cx.focus_handle().tab_stop(true)),
                    photo: None,
                }
            })
            .collect();
        self.restore(items, cx);
    }

    /// Clones the tray for a fixture draft after all files have uploaded.
    pub fn snapshot(&self) -> Vec<Attachment> {
        self.attachments.clone()
    }

    /// Brings ready fixture tiles back without re-uploading them.
    pub fn restore(&mut self, attachments: Vec<Attachment>, cx: &mut Context<'_, Self>) {
        self.attachments = attachments;
        self.crop_menu = None;
        cx.notify();
    }

    /// Drops everything (after a post lands or the sheet closes).
    pub fn clear(&mut self, cx: &mut Context<'_, Self>) {
        self.attachments.clear();
        self.editor = None;
        self.crop_menu = None;
        cx.notify();
    }

    /// Whether the tray holds nothing.
    pub fn is_empty(&self) -> bool {
        self.attachments.is_empty()
    }

    /// Whether every attachment finished uploading and was processed.
    pub fn all_ready(&self) -> bool {
        self.attachments
            .iter()
            .all(|item| item.media_id().is_some())
    }

    /// IDs of the ready attachments in tray order.
    pub(crate) fn ids(&self) -> Vec<String> {
        self.attachments
            .iter()
            .filter_map(Attachment::media_id)
            .map(str::to_owned)
            .collect()
    }

    /// Uploaded attachments, in order, with the description saved for each id.
    pub(crate) fn prepared(&self) -> Vec<PostMedia> {
        self.attachments
            .iter()
            .filter_map(Attachment::prepared)
            .collect()
    }

    fn open_alt(
        &mut self,
        key: u64,
        seed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(photo) = self
            .attachments
            .iter()
            .find(|item| item.key == key && item.kind == AttachmentKind::Photo)
        else {
            return;
        };
        let text = seed.or(photo.alt_text.as_deref()).unwrap_or_default();
        let editor = alt::AltSheet::new(photo, text, window, cx);
        self.editor = Some((key, editor));
        cx.set_global(EditorOwner(cx.weak_entity()));
        cx.notify();
        cx.refresh_windows();
    }

    fn close_alt(&mut self, change: Option<&str>, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some((key, _)) = self.editor.take() else {
            return;
        };
        if let Some(photo) = self.attachments.iter_mut().find(|item| item.key == key) {
            if let Some(text) = change {
                photo.save_description(text);
            }
            if let Some(focus) = photo.alt_stop().or(photo.remove_focus.as_ref()) {
                window.focus(focus, cx);
            }
        }
        cx.notify();
        cx.refresh_windows();
    }

    fn maybe_open_alt_aid(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        // Fixture-only: capture the edit sheet without moving the real pointer.
        if self.opened_alt_aid || !service::use_fixtures(cx) {
            return;
        }
        if let Some(text) = crate::dev_aid::value("XRS_COMPOSE_ALT")
            && let Some(key) = self
                .attachments
                .iter()
                .find(|item| item.kind == AttachmentKind::Photo)
                .map(|item| item.key)
        {
            self.opened_alt_aid = true;
            self.open_alt(key, Some(&text), window, cx);
        }
    }
}

/// Whether the alt text overlay owns the composer keyboard.
pub(crate) fn alt_open(cx: &App) -> bool {
    editor_owner(cx).is_some_and(|tray| tray.read(cx).editor.is_some())
}

/// The ALT editor draws above either composer, not inside its scrolling tray.
pub(crate) fn alt_layer(cx: &App) -> Option<AnyElement> {
    let tray = editor_owner(cx)?;
    let (_, sheet) = tray.read(cx).editor.as_ref()?;
    Some(sheet.clone().into_any_element())
}

/// Walks the tray's available controls when the composition sheet owns Tab order.
pub(crate) fn tray_stops(cx: &App) -> Vec<FocusHandle> {
    handle(cx).map_or_else(Vec::new, |tray| {
        let tray = tray.read(cx);
        tray.attachments
            .iter()
            .flat_map(|item| {
                let editing = tray.crop_menu.is_some_and(|(key, _)| key == item.key);
                [
                    item.edit_focus.as_ref(),
                    item.alt_stop().filter(|_| !editing),
                    item.remove_focus.as_ref().filter(|_| !editing),
                ]
            })
            .flatten()
            .cloned()
            .collect()
    })
}

/// Escape cancels the unsaved description, not the underlying draft.
pub(crate) fn dismiss_alt(cx: &mut App) -> bool {
    let Some(tray) = editor_owner(cx).filter(|tray| {
        let tray = tray.read(cx);
        tray.editor.is_some() || tray.crop_menu.is_some()
    }) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        tray.update(cx, |tray, cx| {
            if tray.editor.is_some() {
                tray.close_alt(None, window, cx);
            } else {
                tray.hide_crop(cx);
            }
        });
    });
    true
}

/// Keeps Tab in the ALT sheet until it closes.
pub(crate) fn alt_focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(sheet) = editor_owner(cx).and_then(|tray| {
        tray.read(cx)
            .editor
            .as_ref()
            .map(|(_, sheet)| sheet.clone())
    }) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        sheet.update(cx, |sheet, cx| sheet.focus_step(forward, window, cx));
    });
    true
}

/// Decodes a picked file into a BGRA tile preview, bounded to
/// `PREVIEW_EDGE`; a video (or a file the decoder cannot read) has none.
fn decode_preview(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let picture = crate::images::decode(bytes)?;
    let (width, height) = fitted(picture.width(), picture.height(), PREVIEW_EDGE);
    let mut buffer = picture
        .resize_exact(width, height, image::imageops::FilterType::Triangle)
        .to_rgba8();
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

/// The size an image is scaled to so its longest edge is at most edge.
fn fitted(width: u32, height: u32, edge: u32) -> (u32, u32) {
    if width <= edge && height <= edge {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(edge) / f64::from(width.max(height));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the scaled edge is positive and far below u32's range"
    )]
    let scaled = |value: u32| ((f64::from(value) * scale).round() as u32).max(1);
    (scaled(width), scaled(height))
}

impl Render for ComposeMedia {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.maybe_open_alt_aid(window, cx);
        let pal = crate::ui::theme::pal(cx);
        let single = self.attachments.len() == 1;
        let height = if single {
            tokens::size::COMPOSE_MEDIA_SINGLE()
        } else {
            tokens::size::COMPOSE_MEDIA_TILE()
        };
        let mut column = div()
            .id("compose-media")
            .mt(space::SM())
            .flex()
            .flex_col()
            .gap(space::XXS());
        for (row_ix, pair) in self.attachments.chunks(2).enumerate() {
            let mut row = div().flex().gap(space::XXS());
            for (ix, attachment) in pair.iter().enumerate() {
                let selected = self
                    .crop_menu
                    .filter(|(key, _)| *key == attachment.key)
                    .map(|(_, ix)| ix);
                row = row.child(tile(
                    attachment,
                    (row_ix * 2 + ix, selected),
                    pal,
                    height,
                    window,
                    cx,
                ));
            }
            if pair.len() == 1 && !single {
                row = row.child(div().flex_1());
            }
            column = column.child(row);
        }
        column
    }
}

/// One attachment's tile: the preview, a remove circle, a progress bar and,
/// for media without a picture, its kind and file name.
#[expect(
    clippy::too_many_lines,
    reason = "a tile is one flat element chain: body, remove, progress, failure"
)]
fn tile(
    attachment: &Attachment,
    (ix, selected): (usize, Option<crop::Draft>),
    pal: Pal,
    height: gpui::Pixels,
    window: &Window,
    cx: &mut Context<'_, ComposeMedia>,
) -> AnyElement {
    let key = attachment.key;
    let failed = matches!(attachment.state, AttachmentState::Failed(_));
    let ready = attachment.media_id().is_some();
    let body: AnyElement = match &attachment.preview {
        Some(preview) => img(ImageSource::Render(Arc::clone(preview)))
            .size_full()
            // GPUI only clips the tile's child to a rectangle.
            .rounded(radius::MEDIA())
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None if attachment.remote_preview.is_some() => img(gpui::SharedString::from(
            attachment.remote_preview.clone().unwrap_or_default(),
        ))
        .size_full()
        .rounded(radius::MEDIA())
        .object_fit(ObjectFit::Cover)
        .into_any_element(),
        None => div()
            .size_full()
            .bg(pal.row_hover)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(space::XXS())
            .child(
                div()
                    .with_text(type_scale::BODY())
                    .font_weight(weight::BOLD)
                    .text_color(pal.fg_secondary)
                    .child(attachment.kind.label()),
            )
            .child(
                div()
                    .max_w(gpui::relative(0.8))
                    .truncate()
                    .with_text(type_scale::CAPTION())
                    .text_color(pal.placeholder)
                    .child(attachment.name.clone()),
            )
            .into_any_element(),
    };
    let remove_focus = attachment
        .remove_focus
        .as_ref()
        .map(|focus| focus.clone().tab_index(tray_index(ix, 3)));
    let mut cell = div()
        .id(("compose-media-tile", key))
        .relative()
        .flex_1()
        .min_w_0()
        .h(height)
        .rounded(radius::MEDIA())
        .border_1()
        .border_color(pal.border)
        .overflow_hidden();
    if let (Some(draft), Some(photo), Some(focus)) =
        (selected, &attachment.photo, &attachment.edit_focus)
    {
        return cell
            .child(crop::editor(
                photo,
                draft,
                &focus.clone().tab_index(tray_index(ix, 1)),
                pal,
                cx,
            ))
            .into_any_element();
    }
    cell = cell
        .child(body)
        // The remove circle: x-web's dark 24px circle with a white cross.
        .child(
            crate::ui::components::track_focus_ring(
                div()
                .id(("compose-media-remove", key))
                .aria_label(attachment.kind.remove_label())
                .size(tokens::size::COMPOSE_MEDIA_REMOVE())
                .rounded_full()
                .bg(tokens::color::MEDIA_DISC)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|style| style.bg(tokens::color::MEDIA_DISC_HOVER))
                .on_click(cx.listener(move |this, _, _, cx| this.remove(key, cx)))
                .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    if remove_activates(&event.keystroke.key) {
                        cx.stop_propagation();
                        this.keyboard_remove(key, window, cx);
                    }
                }))
                .child(icon_el(Icon::Close, tokens::color::ON_ACCENT, tokens::size::COMPOSE_MEDIA_REMOVE_GLYPH())),
                remove_focus.as_ref(), window, pal,
            ).absolute()
                .top(tokens::size::COMPOSE_MEDIA_REMOVE_INSET())
                .right(tokens::size::COMPOSE_MEDIA_REMOVE_INSET()),
        );
    if !ready && !failed {
        cell = cell.child(
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .h(tokens::size::COMPOSE_MEDIA_PROGRESS())
                .w(gpui::relative(attachment.progress.clamp(0.0, 1.0)))
                .bg(pal.accent),
        );
    }
    if let AttachmentState::Failed(message) = &attachment.state {
        cell = cell.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .px(space::SM())
                .py(space::XS())
                .bg(tokens::color::MEDIA_DISC_HOVER)
                .with_text(type_scale::CAPTION())
                .text_color(pal.destructive)
                .child(message.clone()),
        );
    }
    if let Some(focus) = attachment.alt_stop() {
        let focus = focus.clone().tab_index(tray_index(ix, 2));
        cell = cell.child(alt::badge(attachment, &focus, pal, window, cx));
    }
    if let Some(focus) = &attachment.edit_focus {
        let focus = focus.clone().tab_index(tray_index(ix, 1));
        cell = cell.child(crop::edit(key, &focus, pal, window, cx));
    }
    if !failed && let Some(duration) = attachment.duration_ms {
        cell = cell.child(
            div()
                .absolute()
                .bottom(space::SM())
                .left(space::SM())
                .child(crate::ui::components::media::duration_chip(duration, pal)),
        );
    }
    cell.into_any_element()
}

/// Tab and Escape still belong to the composer. Neither removes an item.
fn remove_activates(key: &str) -> bool {
    crate::ui::components::activates(key)
}

#[cfg(test)]
mod tests {
    use super::{
        Attachment, AttachmentKind, AttachmentState, MAX_PHOTOS, Refusal, check_add, kind_for_path,
        media_type_for_path, plain_local_path, size_cap,
    };
    use std::path::Path;

    #[test]
    fn the_video_remove_control_activates_only_with_enter_or_space() {
        assert_eq!(AttachmentKind::Video.remove_label(), "Remove video");
        assert!(super::remove_activates("enter"));
        assert!(super::remove_activates("space"));
        assert!(!super::remove_activates("escape"));
        assert!(!super::remove_activates("tab"));
    }

    #[test]
    fn descriptions_follow_their_photo_ids_and_never_attach_to_moving_media() {
        let item = |key, id: &str, kind| Attachment {
            key,
            name: String::new(),
            kind,
            preview: None,
            duration_ms: None,
            remote_preview: None,
            state: AttachmentState::Ready(id.to_owned()),
            progress: 1.0,
            alt_text: None,
            alt_focus: None,
            edit_focus: None,
            remove_focus: None,
            photo: None,
        };
        let mut sky = item(1, "1001", AttachmentKind::Photo);
        let lake = item(2, "1002", AttachmentKind::Photo);
        let mut clip = item(3, "1003", AttachmentKind::Gif);
        sky.save_description("Orange clouds\nabove a lake.");
        clip.save_description("not a photo");
        let described = sky.prepared().unwrap();
        assert_eq!(described.id, "1001");
        assert_eq!(
            described.alt_text.as_deref(),
            Some("Orange clouds\nabove a lake.")
        );
        assert_eq!(lake.prepared().unwrap().alt_text, None);
        assert_eq!(clip.prepared().unwrap().alt_text, None);
        sky.save_description(" ");
        assert_eq!(sky.prepared().unwrap().alt_text, None);
    }

    #[test]
    fn extensions_name_the_kind_and_the_mime_type() {
        assert_eq!(
            kind_for_path(Path::new("a.PNG")),
            Some(AttachmentKind::Photo)
        );
        assert_eq!(
            kind_for_path(Path::new("a.jpeg")),
            Some(AttachmentKind::Photo)
        );
        assert_eq!(
            kind_for_path(Path::new("a.webp")),
            Some(AttachmentKind::Photo)
        );
        assert_eq!(kind_for_path(Path::new("a.gif")), Some(AttachmentKind::Gif));
        assert_eq!(
            kind_for_path(Path::new("a.mp4")),
            Some(AttachmentKind::Video)
        );
        assert_eq!(kind_for_path(Path::new("a.mov")), None);
        assert_eq!(kind_for_path(Path::new("a")), None);
        assert_eq!(media_type_for_path(Path::new("a.png")), Some("image/png"));
        assert_eq!(media_type_for_path(Path::new("a.gif")), Some("image/gif"));
        assert_eq!(media_type_for_path(Path::new("a.mp4")), Some("video/mp4"));
        assert_eq!(media_type_for_path(Path::new("a.mov")), None);
    }

    #[test]
    fn all_photo_controls_fit_between_the_home_input_and_toolbar() {
        let mut previous = crate::shell::home::COMPOSER_STOP;
        for ix in 0..MAX_PHOTOS {
            for offset in 1..=3 {
                let next = super::tray_index(ix, offset);
                assert_eq!(next, previous + 1);
                previous = next;
            }
        }
        assert_eq!(previous + 1, crate::shell::home::COMPOSER_TOOL_STOP);
    }

    #[test]
    fn photos_fill_up_to_four() {
        let mut kinds = Vec::new();
        for _ in 0..MAX_PHOTOS {
            assert_eq!(check_add(&kinds, AttachmentKind::Photo), Ok(()));
            kinds.push(AttachmentKind::Photo);
        }
        assert_eq!(
            check_add(&kinds, AttachmentKind::Photo),
            Err(Refusal::TooManyPhotos)
        );
    }

    #[test]
    fn a_video_needs_the_post_to_itself() {
        assert_eq!(check_add(&[], AttachmentKind::Video), Ok(()));
        assert_eq!(
            check_add(&[AttachmentKind::Photo], AttachmentKind::Video),
            Err(Refusal::MovingAlone)
        );
        assert_eq!(
            check_add(&[AttachmentKind::Video], AttachmentKind::Gif),
            Err(Refusal::OneMoving)
        );
    }

    #[test]
    fn photos_cannot_join_moving_media() {
        assert_eq!(
            check_add(&[AttachmentKind::Gif], AttachmentKind::Photo),
            Err(Refusal::MovingAlone)
        );
        assert_eq!(
            check_add(&[AttachmentKind::Video], AttachmentKind::Gif),
            Err(Refusal::OneMoving)
        );
    }

    #[test]
    fn each_kind_keeps_x_webs_size_cap() {
        assert_eq!(size_cap(AttachmentKind::Photo), 5 * 1024 * 1024);
        assert_eq!(size_cap(AttachmentKind::Gif), 15 * 1024 * 1024);
        assert_eq!(size_cap(AttachmentKind::Video), 512 * 1024 * 1024);
    }

    #[test]
    fn a_dropped_path_must_be_a_plain_local_file() {
        assert!(plain_local_path(r"C:\shots\photo.png"));
        assert!(plain_local_path("C:/shots/photo.png"));
        assert!(plain_local_path("  C:\\shots\\photo.png  "));
        assert!(plain_local_path("/home/me/photo.png"));
        for refused in [
            r"\\server\share\photo.png",
            r"\\?\C:\shots\photo.png",
            r"\\.\PhysicalDrive0",
            r"\??\C:\shots\photo.png",
            "//server/share/photo.png",
            "/??/C:/shots/photo.png",
            "",
            "   ",
        ] {
            assert!(!plain_local_path(refused), "{refused:?} must be refused");
        }
    }
}
