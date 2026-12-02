//! The Edit profile sheet's picture picker: the picked file, its size/type
//! checks, the crop each box shows and the decoded preview.
//!
//! x-web opens the system file picker for the avatar and the banner, then
//! crops the chosen image (a square for the avatar, 3:1 for the banner) and
//! previews it in the sheet. Save re-encodes the picture with [`encode_upload`]
//! and hands the bytes to the service, which runs the chunked upload.
//!
//! The sheet draws an avatar's render frame as an opaque rectangle (GPUI
//! ignores the frame's alpha), so the circle is baked into the preview.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{ImageSource, RenderImage};

/// The extensions the sheet's picker accepts (x-web's image filter).
pub const IMAGE_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];

/// The largest picture the sheet accepts (5 MiB).
pub const MAX_PHOTO_BYTES: u64 = 5 * 1024 * 1024;

/// The picker's filter name, shown in the dialog's type dropdown.
pub const IMAGE_FILTER_NAME: &str = "Images";

/// The picker's filter pattern.
pub const IMAGE_FILTER_SPEC: &str = "*.jpg;*.jpeg;*.png;*.webp;*.gif";

/// The longest edge a preview is decoded to, so a 6000px photo does not land
/// in the atlas at full size.
const PREVIEW_EDGE: u32 = 1024;

/// Why a picked picture cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoError {
    /// The file is not one of the accepted image types.
    UnsupportedType,
    /// The file is larger than `MAX_PHOTO_BYTES`.
    TooLarge,
    /// The bytes could not be decoded as an image.
    Unreadable,
}

impl PhotoError {
    /// The sentence the sheet shows for the refusal.
    pub fn message(self) -> &'static str {
        match self {
            Self::UnsupportedType => "Choose a jpg, png, webp or gif image",
            Self::TooLarge => "That image is larger than 5 MB",
            Self::Unreadable => "That image couldn't be opened",
        }
    }
}

/// The sheet background as the r,g,b bytes the avatar matte uses.
pub fn color_bytes(color: gpui::Rgba) -> [u8; 3] {
    let channel = |value: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the channel is clamped to 0..=1 before scaling to 0..=255"
        )]
        let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        byte
    };
    [channel(color.r), channel(color.g), channel(color.b)]
}

/// Whether a path's extension is one the picker accepts.
pub fn has_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            let lower = extension.to_ascii_lowercase();
            IMAGE_EXTENSIONS.contains(&lower.as_str())
        })
}

/// Whether a file of this size may be picked.
pub fn within_size_cap(bytes: u64) -> bool {
    bytes <= MAX_PHOTO_BYTES
}

/// A source rectangle: the part of the decoded image a box shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropRect {
    /// The rectangle's left edge.
    pub x: u32,
    /// The rectangle's top edge.
    pub y: u32,
    /// The rectangle's width.
    pub width: u32,
    /// The rectangle's height.
    pub height: u32,
}

/// The centre crop of an image for a target ratio, as x-web's cropper does.
pub fn center_crop(width: u32, height: u32, ratio_num: u32, ratio_den: u32) -> CropRect {
    if width == 0 || height == 0 || ratio_num == 0 || ratio_den == 0 {
        return CropRect {
            x: 0,
            y: 0,
            width,
            height,
        };
    }
    // Compare the source and target aspects without floating point: a source
    // wider than the target keeps full height and loses width.
    let source = u64::from(width) * u64::from(ratio_den);
    let target = u64::from(height) * u64::from(ratio_num);
    if source > target {
        let cropped = u32::try_from(
            (u64::from(height) * u64::from(ratio_num) / u64::from(ratio_den))
                .max(1)
                .min(u64::from(width)),
        )
        .unwrap_or(width);
        CropRect {
            x: (width - cropped) / 2,
            y: 0,
            width: cropped,
            height,
        }
    } else {
        let cropped = u32::try_from(
            (u64::from(width) * u64::from(ratio_den) / u64::from(ratio_num))
                .max(1)
                .min(u64::from(height)),
        )
        .unwrap_or(height);
        CropRect {
            x: 0,
            y: (height - cropped) / 2,
            width,
            height: cropped,
        }
    }
}

/// The square the avatar circle shows.
pub fn avatar_crop(width: u32, height: u32) -> CropRect {
    center_crop(width, height, 1, 1)
}

/// The 3:1 rectangle the banner shows.
pub fn banner_crop(width: u32, height: u32) -> CropRect {
    center_crop(width, height, 3, 1)
}

/// A picture the viewer picked, decoded for the sheet's preview.
pub struct PickedPhoto {
    /// The file it came from.
    pub path: PathBuf,
    /// The decoded preview, already cropped to the box's ratio.
    pub preview: Arc<RenderImage>,
}

/// Reads and decodes a picked picture, checking its type and size first.
///
/// The avatar is matted onto `backdrop` (the sheet's own background), because
/// GPUI paints a rendered frame as an opaque rectangle: a baked circle reads
/// the same as the clip x-web draws.
pub fn load_photo(path: &Path, banner: bool, backdrop: [u8; 3]) -> Result<PickedPhoto, PhotoError> {
    if !has_image_extension(path) {
        return Err(PhotoError::UnsupportedType);
    }
    let metadata = std::fs::metadata(path).map_err(|_| PhotoError::Unreadable)?;
    if !within_size_cap(metadata.len()) {
        return Err(PhotoError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| PhotoError::Unreadable)?;
    let decoded = crate::images::decode(&bytes).ok_or(PhotoError::Unreadable)?;
    let crop = if banner {
        banner_crop(decoded.width(), decoded.height())
    } else {
        avatar_crop(decoded.width(), decoded.height())
    };
    let preview = preview_image(&decoded, crop, (!banner).then_some(backdrop));
    Ok(PickedPhoto {
        path: path.to_path_buf(),
        preview,
    })
}

/// Crops, downscales and stores one decoded image the way GPUI draws frames
/// (BGRA bytes in an RGBA buffer).
///
/// An avatar is matted onto `backdrop` in a circle: the paint path draws a
/// rendered frame as an opaque rectangle (its alpha is ignored), so the round
/// edge has to be in the pixels.
fn preview_image(
    decoded: &image::DynamicImage,
    crop: CropRect,
    matte: Option<[u8; 3]>,
) -> Arc<RenderImage> {
    let cropped = decoded.crop_imm(crop.x, crop.y, crop.width, crop.height);
    let (width, height) = fitted(cropped.width(), cropped.height(), PREVIEW_EDGE);
    let mut buffer = cropped
        .resize_exact(width, height, image::imageops::FilterType::Triangle)
        .to_rgba8();
    if let Some(backdrop) = matte {
        matte_circle(&mut buffer, backdrop);
    }
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(buffer)]))
}

/// Composites the pixels outside the inscribed circle onto `backdrop`,
/// antialiasing the edge.
fn matte_circle(buffer: &mut image::RgbaImage, backdrop: [u8; 3]) {
    let width = buffer.width();
    let height = buffer.height();
    let cx = f64::from(width) / 2.0;
    let cy = f64::from(height) / 2.0;
    let radius = f64::from(width.min(height)) / 2.0;
    for (x, y, pixel) in buffer.enumerate_pixels_mut() {
        let dx = f64::from(x) + 0.5 - cx;
        let dy = f64::from(y) + 0.5 - cy;
        let distance = (dx * dx + dy * dy).sqrt();
        let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
        for (channel, base) in pixel.0[..3].iter_mut().zip(backdrop) {
            let blended = f64::from(*channel) * coverage + f64::from(base) * (1.0 - coverage);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the blend stays within 0..=255"
            )]
            let value = blended.round().clamp(0.0, 255.0) as u8;
            *channel = value;
        }
        pixel[3] = 255;
    }
}

/// The size an image is decoded to: its own, scaled down so the long edge is
/// at most the preview edge.
fn fitted(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= edge || longest == 0 {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(edge) / f64::from(longest);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the scale is a positive fraction of a u32 that is already in range"
    )]
    let scaled = |value: u32| (f64::from(value) * scale).round().max(1.0) as u32;
    (scaled(width), scaled(height))
}

/// A picture re-encoded for upload: the JPEG bytes x-web would send and the
/// chunked plan built over them. The sheet builds one on Save but never sends
/// it (uploading is still unwired).
#[derive(Debug)]
pub struct PhotoUpload {
    /// The JPEG bytes (1024px on the long edge, quality 90).
    pub bytes: Vec<u8>,
    /// The media type the INIT declares.
    pub media_type: &'static str,
    /// The INIT/APPEND/FINALIZE/STATUS plan over those bytes.
    pub plan: crate::api::upload::ImageUploadPlan,
}

/// JPEG quality the sheet re-encodes a picked picture with.
const JPEG_QUALITY: u8 = 90;

/// Re-encodes a picked picture as the JPEG an upload would carry.
///
/// The picture is cropped exactly like its preview (square avatar, 3:1
/// banner), scaled to at most the preview edge and encoded at quality 90, so
/// the byte count and the INIT/APPEND chunking are the real ones.
pub fn encode_upload(photo: &PickedPhoto, banner: bool) -> Option<PhotoUpload> {
    let bytes = std::fs::read(&photo.path).ok()?;
    let decoded = crate::images::decode(&bytes)?;
    let crop = if banner {
        banner_crop(decoded.width(), decoded.height())
    } else {
        avatar_crop(decoded.width(), decoded.height())
    };
    let cropped = decoded.crop_imm(crop.x, crop.y, crop.width, crop.height);
    let (width, height) = fitted(cropped.width(), cropped.height(), PREVIEW_EDGE);
    let resized = cropped.resize_exact(width, height, image::imageops::FilterType::Triangle);
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY);
    encoder.encode_image(&resized).ok()?;
    let plan = crate::api::upload::plan_image_upload(
        jpeg.len(),
        crate::api::upload::PROFILE_IMAGE_MEDIA_TYPE,
    );
    Some(PhotoUpload {
        bytes: jpeg,
        media_type: crate::api::upload::PROFILE_IMAGE_MEDIA_TYPE,
        plan,
    })
}

/// The request sequence the upload would make once INIT answered `media_id`.
pub fn upload_sequence(
    upload: &PhotoUpload,
    media_id: &str,
    banner: bool,
) -> crate::api::upload::UploadSequence {
    crate::api::upload::sequence_for(&upload.plan, media_id, banner)
}

/// The preview as an image source the sheet can draw.
pub fn preview_source(photo: &PickedPhoto) -> ImageSource {
    ImageSource::Render(Arc::clone(&photo.preview))
}

#[cfg(test)]
mod tests {
    use super::{
        CropRect, IMAGE_FILTER_SPEC, MAX_PHOTO_BYTES, PhotoError, avatar_crop, banner_crop,
        has_image_extension, within_size_cap,
    };

    fn field<'a>(form: &'a [(&'static str, String)], name: &str) -> Option<&'a str> {
        form.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }
    use std::path::Path;

    #[test]
    fn the_picker_filter_names_the_accepted_images() {
        assert_eq!(IMAGE_FILTER_SPEC, "*.jpg;*.jpeg;*.png;*.webp;*.gif");
        for name in ["a.jpg", "a.JPEG", "a.png", "a.webp", "a.gif"] {
            assert!(has_image_extension(Path::new(name)), "{name}");
        }
        for name in ["a.bmp", "a.pdf", "a", "a.jpg.txt"] {
            assert!(!has_image_extension(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn the_avatar_preview_is_masked_to_a_circle() {
        let dir = std::env::temp_dir().join("xrs-photo-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("avatar.png");
        let square = image::RgbaImage::from_pixel(100, 100, image::Rgba::from([200u8, 0, 0, 255]));
        square.save(&path).expect("writes the sample png");
        let picked = super::load_photo(&path, false, [255, 255, 255]).expect("decodes the sample");
        let bytes = picked.preview.as_bytes(0).expect("one frame");
        let pixel = |x: usize, y: usize| {
            let at = (y * 100 + x) * 4;
            [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
        };
        // BGRA of the red sample is [0, 0, 200, 255]; the corner is the matte.
        assert_eq!(pixel(0, 0), [255, 255, 255, 255], "corner is the matte");
        assert_eq!(pixel(50, 50), [0, 0, 200, 255], "centre keeps the image");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_picked_jpeg_plans_the_chunked_upload_x_web_sends() {
        let dir =
            std::env::temp_dir().join(format!("xrs-photo-upload-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("photo.png");
        // A 1600x1200 gradient, cropped square for the avatar and then scaled
        // to the preview edge.
        let mut sample = image::RgbaImage::new(1600, 1200);
        for (x, y, pixel) in sample.enumerate_pixels_mut() {
            let hue = u8::try_from(x % 256).unwrap_or(0);
            let shade = u8::try_from(y % 256).unwrap_or(0);
            *pixel = image::Rgba::from([hue, shade, 128u8, 255]);
        }
        sample.save(&path).expect("writes the sample png");

        let picked = super::load_photo(&path, false, [255, 255, 255]).expect("decodes the sample");
        let upload = super::encode_upload(&picked, false).expect("re-encodes the sample");
        assert_eq!(upload.media_type, "image/jpeg");
        assert_eq!(&upload.bytes[..2], &[0xFF, 0xD8], "JPEG SOI");
        assert_eq!(&upload.bytes[upload.bytes.len() - 2..], &[0xFF, 0xD9]);
        let encoded = image::load_from_memory(&upload.bytes).expect("decodes the jpeg");
        assert!(encoded.width() <= 1024 && encoded.height() <= 1024);
        assert_eq!(
            encoded.width(),
            encoded.height(),
            "the avatar crop is square"
        );

        // The plan opens with INIT carrying the real byte count, then one
        // APPEND (a 1024px JPEG is far below the 5 MiB chunk), FINALIZE,
        // STATUS and the avatar write.
        assert_eq!(field(&upload.plan.init, "command"), Some("INIT"));
        assert_eq!(
            field(&upload.plan.init, "total_bytes"),
            Some(upload.bytes.len().to_string().as_str())
        );
        assert_eq!(field(&upload.plan.init, "media_type"), Some("image/jpeg"));
        assert_eq!(
            field(&upload.plan.init, "media_category"),
            Some("tweet_image")
        );
        assert_eq!(upload.plan.appends.len(), 1);
        assert_eq!(
            (upload.plan.appends[0].start, upload.plan.appends[0].end),
            (0, upload.bytes.len())
        );

        let sequence = super::upload_sequence(&upload, "42", false);
        assert_eq!(field(&sequence.init, "command"), Some("INIT"));
        assert_eq!(sequence.appends.len(), 1);
        assert_eq!(field(&sequence.appends[0], "command"), Some("APPEND"));
        assert_eq!(field(&sequence.appends[0], "media_id"), Some("42"));
        assert_eq!(field(&sequence.appends[0], "segment_index"), Some("0"));
        assert_eq!(field(&sequence.finalize, "command"), Some("FINALIZE"));
        assert_eq!(field(&sequence.finalize, "media_id"), Some("42"));
        assert_eq!(field(&sequence.status, "command"), Some("STATUS"));
        assert_eq!(field(&sequence.publish, "media_id"), Some("42"));
        assert_eq!(field(&sequence.publish, "return_user"), Some("true"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn the_size_cap_is_five_mebibytes() {
        assert_eq!(MAX_PHOTO_BYTES, 5 * 1024 * 1024);
        assert!(within_size_cap(MAX_PHOTO_BYTES));
        assert!(!within_size_cap(MAX_PHOTO_BYTES + 1));
        assert_ne!(PhotoError::TooLarge.message(), "");
    }

    #[test]
    fn the_avatar_crop_is_the_centre_square() {
        assert_eq!(
            avatar_crop(4000, 3000),
            CropRect {
                x: 500,
                y: 0,
                width: 3000,
                height: 3000
            }
        );
        assert_eq!(
            avatar_crop(3000, 4000),
            CropRect {
                x: 0,
                y: 500,
                width: 3000,
                height: 3000
            }
        );
        assert_eq!(
            avatar_crop(400, 400),
            CropRect {
                x: 0,
                y: 0,
                width: 400,
                height: 400
            }
        );
    }

    #[test]
    fn the_banner_crop_is_three_to_one() {
        // 4000x3000 is narrower than 3:1, so all the width and a third of the
        // height survive.
        assert_eq!(
            banner_crop(4000, 3000),
            CropRect {
                x: 0,
                y: 833,
                width: 4000,
                height: 1333
            }
        );
        // A very wide image keeps its height and loses the sides.
        assert_eq!(
            banner_crop(6000, 1000),
            CropRect {
                x: 1500,
                y: 0,
                width: 3000,
                height: 1000
            }
        );
    }
}
