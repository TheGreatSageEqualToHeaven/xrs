//! Clipboard and file drops feed the same upload tray as the file picker.

use std::io::Cursor;

use gpui::{App, ClipboardEntry, ClipboardItem, Entity, ExternalPaths, Image, ImageFormat, Window};

use super::{AttachmentKind, ComposeMedia, Refusal, check_ingest, handle};
use crate::{data::composer::ATTACHMENT_CONFLICT, shell};

const MAX_BITMAP_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipboardMedia {
    Encoded(AttachmentKind, &'static str),
    Bitmap,
}

fn classify(format: ImageFormat) -> Option<ClipboardMedia> {
    Some(match format {
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Webp => {
            ClipboardMedia::Encoded(AttachmentKind::Photo, format.mime_type())
        }
        ImageFormat::Gif => ClipboardMedia::Encoded(AttachmentKind::Gif, format.mime_type()),
        ImageFormat::Bmp => ClipboardMedia::Bitmap,
        _ => return None,
    })
}

fn compose_allows_input(cx: &mut App) -> bool {
    let Some(shell) = shell::shell_handle(cx) else {
        return false;
    };
    let shell = shell.read(cx);
    if !shell.show_compose {
        return true;
    }
    let has_poll = shell.poll.read(cx).is_open();
    let allowed = !has_poll
        && shell.thread.rows.is_empty()
        && shell
            .compose_kind()
            .allows(shell::compose_modal::Tool::Media);
    if !allowed {
        shell::toast::show_message(
            cx,
            if has_poll {
                ATTACHMENT_CONFLICT
            } else {
                "This draft can't take media"
            },
        );
    }
    allowed
}

pub(crate) fn drop_paths(paths: &ExternalPaths, _: &mut Window, cx: &mut App) {
    if paths.paths().is_empty() || !compose_allows_input(cx) {
        return;
    }
    if let Some(tray) = handle(cx) {
        drop_into(&tray, paths, cx);
    }
}

pub(crate) fn drop_into(tray: &Entity<ComposeMedia>, paths: &ExternalPaths, cx: &mut App) {
    for refusal in tray.update(cx, |tray, cx| tray.add_paths(paths.paths().to_vec(), cx)) {
        shell::toast::show_message(cx, &refusal);
    }
}

pub(crate) fn paste_image(item: &mut ClipboardItem, cx: &mut App) -> bool {
    paste_into(item, None, cx)
}

pub(crate) fn paste_into(
    item: &mut ClipboardItem,
    tray: Option<&Entity<ComposeMedia>>,
    cx: &mut App,
) -> bool {
    let Some(index) = item.entries.iter().position(
        |entry| matches!(entry, ClipboardEntry::Image(image) if classify(image.format).is_some()),
    ) else {
        return false;
    };
    let recipient = tray.cloned().or_else(|| {
        if compose_allows_input(cx) {
            handle(cx)
        } else {
            None
        }
    });
    if let Some(tray) = recipient
        && let ClipboardEntry::Image(image) = item.entries.remove(index)
        && let Err(refusal) = tray.update(cx, |tray, cx| tray.add_clipboard(image, cx))
    {
        shell::toast::show_message(cx, refusal.message());
    }
    true
}

/// Feeds a test PNG through the paste path without opening the system clipboard.
pub(crate) fn seed_pasted_fixture(tray: &Entity<ComposeMedia>, cx: &mut App) -> bool {
    if !crate::service::fixtures_forced(cx) {
        return false;
    }
    let Some(path) = crate::dev_aid::aid("XRS_REPLY_PASTE_SAMPLE") else {
        return false;
    };
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let mut item = ClipboardItem {
        entries: vec![ClipboardEntry::Image(Image {
            format: ImageFormat::Png,
            bytes,
            id: 0,
        })],
    };
    paste_into(&mut item, Some(tray), cx)
}

fn png_from_bitmap(bytes: Vec<u8>) -> Result<Vec<u8>, Refusal> {
    if bytes.len() > MAX_BITMAP_BYTES {
        return Err(Refusal::TooLarge);
    }
    let image =
        crate::images::decode_with(&bytes, image::ImageFormat::Bmp).ok_or(Refusal::Unsupported)?;
    let mut output = Cursor::new(Vec::new());
    image
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|_| Refusal::Unsupported)?;
    Ok(output.into_inner())
}

impl ComposeMedia {
    fn add_clipboard(
        &mut self,
        image: Image,
        cx: &mut gpui::Context<'_, Self>,
    ) -> Result<(), Refusal> {
        let kinds: Vec<_> = self.attachments.iter().map(|item| item.kind).collect();
        let (kind, mime, bytes) = match classify(image.format).ok_or(Refusal::Unsupported)? {
            ClipboardMedia::Encoded(kind, mime) => (kind, mime, image.bytes),
            ClipboardMedia::Bitmap => {
                check_ingest(&kinds, AttachmentKind::Photo, 0)?;
                (
                    AttachmentKind::Photo,
                    "image/png",
                    png_from_bitmap(image.bytes)?,
                )
            }
        };
        check_ingest(&kinds, kind, bytes.len() as u64)?;
        self.push_upload("Clipboard image", kind, bytes, mime, cx);
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AttachmentKind, ClipboardMedia, ImageFormat, Refusal, check_ingest, classify,
        png_from_bitmap,
    };
    use crate::shell::compose_media::{MAX_PHOTOS, size_cap};

    #[test]
    fn drops_and_pastes_get_the_same_byte_and_slot_limits_as_the_picker() {
        use AttachmentKind::{Gif, Photo, Video};
        for kind in [Photo, Gif, Video] {
            assert_eq!(check_ingest(&[], kind, size_cap(kind)), Ok(()));
            assert_eq!(
                check_ingest(&[], kind, size_cap(kind) + 1),
                Err(Refusal::TooLarge)
            );
        }
        assert_eq!(
            check_ingest(&[Photo; MAX_PHOTOS], Photo, 1),
            Err(Refusal::TooManyPhotos)
        );
        assert_eq!(check_ingest(&[Photo], Gif, 1), Err(Refusal::MovingAlone));
        assert_eq!(check_ingest(&[Gif], Video, 1), Err(Refusal::OneMoving));
        assert_eq!(check_ingest(&[Video], Photo, 1), Err(Refusal::MovingAlone));
    }

    #[test]
    fn clipboard_images_reuse_known_types_and_bitmap_becomes_a_photo() {
        use AttachmentKind::{Gif, Photo};
        use ClipboardMedia::{Bitmap, Encoded};
        for (format, expected) in [
            (ImageFormat::Png, Some(Encoded(Photo, "image/png"))),
            (ImageFormat::Jpeg, Some(Encoded(Photo, "image/jpeg"))),
            (ImageFormat::Webp, Some(Encoded(Photo, "image/webp"))),
            (ImageFormat::Gif, Some(Encoded(Gif, "image/gif"))),
            (ImageFormat::Bmp, Some(Bitmap)),
            (ImageFormat::Svg, None),
            (ImageFormat::Tiff, None),
        ] {
            assert_eq!(classify(format), expected);
        }
    }

    #[test]
    fn a_windows_bitmap_is_encoded_as_png_without_changing_dimensions() {
        let source = image::DynamicImage::new_rgb8(2, 3);
        let mut bitmap = std::io::Cursor::new(Vec::new());
        source
            .write_to(&mut bitmap, image::ImageFormat::Bmp)
            .expect("BMP fixture");
        let png = png_from_bitmap(bitmap.into_inner()).expect("converted clipboard bitmap");
        let decoded = image::load_from_memory(&png).expect("PNG");
        assert_eq!((decoded.width(), decoded.height()), (2, 3));
        assert!(png_from_bitmap(vec![0; 23]).is_err());
    }
}
