//! Decoding image bytes that came from a file, the clipboard or the network,
//! under one set of limits.
//!
//! A small file can declare an enormous picture: the decoders allocate what the
//! header asks for unless they are told not to, so every local decode goes
//! through here, where a 8192-pixel edge and a 256 MiB budget are enforced
//! before any pixel buffer exists.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};

/// Longest edge a decoded picture may have.
pub(crate) const MAX_EDGE: u32 = 8192;

/// Most memory one decode may reserve.
pub(crate) const MAX_ALLOC: u64 = 256 * 1024 * 1024;

/// Decodes `bytes`, guessing the format from its first bytes.
///
/// `None` for bytes that are not a picture the client supports, and for one
/// whose declared size is over the limits.
pub(crate) fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    decode_reader(reader)
}

/// Decodes `bytes` as `format`, whatever the first bytes say.
pub(crate) fn decode_with(bytes: &[u8], format: ImageFormat) -> Option<DynamicImage> {
    decode_reader(ImageReader::with_format(Cursor::new(bytes), format))
}

fn decode_reader<R: std::io::BufRead + std::io::Seek>(
    mut reader: ImageReader<R>,
) -> Option<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    reader.decode().ok()
}

#[cfg(test)]
mod tests {
    use super::{decode, decode_with};

    /// A 24-bit bitmap declaring a 100,000 x 100,000 picture: 30 GB of pixels
    /// from a 54-byte file, which the limits must refuse before allocating.
    fn huge_bitmap() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&54u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&54u32.to_le_bytes());
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&100_000i32.to_le_bytes());
        bytes.extend_from_slice(&100_000i32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&24u16.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 24]);
        bytes
    }

    #[test]
    fn a_picture_declaring_an_enormous_size_is_refused_not_allocated() {
        assert_eq!(decode(&huge_bitmap()), None);
        assert_eq!(decode_with(&huge_bitmap(), image::ImageFormat::Bmp), None);
    }

    #[test]
    fn a_real_picture_still_decodes() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(4, 4)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode the fixture");
        let decoded = decode(&png).expect("the small picture decodes");
        assert_eq!((decoded.width(), decoded.height()), (4, 4));
    }
}
