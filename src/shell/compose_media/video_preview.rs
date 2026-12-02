//! Decode a local attachment's first video frame and duration off the UI thread.

use std::{path::Path, sync::Arc, thread, time::Duration};

use gpui::RenderImage;

use crate::ui::video::mpv::Mpv;

/// What a local video can show while the upload is still processing.
pub(super) struct Preview {
    pub(super) image: Arc<RenderImage>,
    pub(super) duration_ms: Option<u64>,
}

/// libmpv is optional; the tray falls back to the file name on failure.
pub(super) fn read(path: &Path) -> Option<Preview> {
    let player = Mpv::open(path.to_str()?, false, true).ok()?;
    // Keep the first frame and never play sound while picking an attachment.
    player.command(&["set", "pause", "yes"]).ok()?;
    let (width, height) = decoded_size(&player)?;
    let (width, height) = super::fitted(width, height, super::PREVIEW_EDGE);
    let mut buffer = player.render_frame(width, height).ok()?;
    for pixel in buffer.as_chunks_mut::<4>().0 {
        // libmpv's renderer writes BGR0; GPUI needs an opaque BGRA image.
        pixel[3] = u8::MAX;
    }
    let pixels = image::RgbaImage::from_raw(width, height, buffer)?;
    let duration_ms = player
        .property_double("duration")
        .ok()
        .flatten()
        .and_then(milliseconds);
    Some(Preview {
        image: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        duration_ms,
    })
}

fn decoded_size(player: &Mpv) -> Option<(u32, u32)> {
    let dimension = |name| {
        player
            .property_string(name)
            .ok()
            .flatten()?
            .parse::<u32>()
            .ok()
    };
    // The local demuxer publishes dimensions asynchronously. Stop waiting
    // after 1 second so missing/invalid files keep the normal tray fallback.
    for _ in 0..50 {
        if let (Some(width), Some(height)) = (dimension("dwidth"), dimension("dheight"))
            && width > 0
            && height > 0
        {
            return Some((width, height));
        }
        thread::park_timeout(Duration::from_millis(20));
    }
    None
}

fn milliseconds(seconds: f64) -> Option<u64> {
    Duration::try_from_secs_f64(seconds)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_duration_chip_uses_the_local_clips_length() {
        let duration = milliseconds(65.5).unwrap();
        assert_eq!(duration, 65_500);
        assert_eq!(crate::ui::components::format::duration(duration), "1:05");
        assert_eq!(milliseconds(-1.0), None);
        assert_eq!(milliseconds(f64::NAN), None);
    }
}
