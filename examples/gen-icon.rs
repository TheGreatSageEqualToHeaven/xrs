//! Rasterises the application mark into `assets/app/icon.ico`.
//!
//! The drawing lives in `assets/app/icon.svg`; after changing it, regenerate and
//! commit both files (the .ico is checked in because the build embeds it):
//!
//! ```text
//! cargo run --example gen-icon
//! ```
//!
//! Every size is drawn at its own resolution from the same signed-distance
//! shapes, so nothing is downscaled from a single master bitmap and the 16 px
//! frame stays crisp. Sizes up to 64 px are stored as 32-bit DIBs (what every
//! Windows version reads) and 128/256 px as PNG, which the shell requires for
//! the large views.

#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the rasteriser maps f32 design units onto integer pixel and channel indices by construction"
)]

use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};
use image::ExtendedColorType;
use image::codecs::ico::{IcoEncoder, IcoFrame};

/// The design canvas the shapes below are expressed in; it matches the
/// `viewBox` of `icon.svg`.
const DESIGN: f32 = 512.0;
/// Sizes stored in the icon: the Windows sizes from the 16 px tree view to the
/// 256 px extra-large view.
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
/// Highest size stored as a DIB instead of PNG.
const DIB_MAX: u32 = 64;

/// Tile fill: near-black, as the mark is drawn on dark and light taskbars alike.
const TILE: [u8; 3] = [0x0a, 0x0a, 0x0a];
/// The app accent blue (`ui::theme::Pal::dark().accent`).
const ACCENT: [u8; 3] = [0x1d, 0x9b, 0xf0];
/// The thin stroke.
const INK: [u8; 3] = [0xff, 0xff, 0xff];
/// Corner radius of the tile.
const TILE_RADIUS: f32 = 112.0;
/// How finely each stroke's curve is flattened for the distance test.
const SEGMENTS: u32 = 16;

/// One round-capped stroke of the "x": a quadratic curve, so the mark reads as
/// a written lowercase letter rather than a geometric cross.
struct Stroke {
    /// Start of the curve, in design units.
    from: [f32; 2],
    /// Quadratic control point; it pulls the stroke off the straight line.
    control: [f32; 2],
    /// End of the curve.
    to: [f32; 2],
    /// Half the stroke width.
    half_width: f32,
    color: [u8; 3],
}

/// The mark, back to front: the thick accent stroke, then the thin white one.
const STROKES: [Stroke; 2] = [
    Stroke {
        from: [156.0, 150.0],
        control: [227.0, 282.0],
        to: [356.0, 358.0],
        half_width: 35.0,
        color: ACCENT,
    },
    Stroke {
        from: [344.0, 168.0],
        control: [235.0, 236.0],
        to: [164.0, 344.0],
        half_width: 27.0,
        color: INK,
    },
];

fn main() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app/icon.ico");
    write_ico(&path)?;
    report(&path);
    Ok(())
}

/// Writes every size into one multi-image icon file.
fn write_ico(path: &Path) -> Result<()> {
    let mut frames = Vec::with_capacity(SIZES.len());
    for size in SIZES {
        let rgba = render(size);
        let frame = if size <= DIB_MAX {
            IcoFrame::with_encoded(dib(&rgba, size), size, size, ExtendedColorType::Rgba8)?
        } else {
            IcoFrame::as_png(&rgba, size, size, ExtendedColorType::Rgba8)?
        };
        frames.push(frame);
    }
    let mut file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    IcoEncoder::new(&mut file)
        .encode_images(&frames)
        .with_context(|| format!("failed to encode {}", path.display()))
}

/// Renders one square frame as non-premultiplied RGBA.
fn render(size: u32) -> Vec<u8> {
    let scale = size as f32 / DESIGN;
    let mut pixels = vec![0_u8; (size * size * 4) as usize];
    for row in 0..size {
        for column in 0..size {
            // Sample pixel centres in design units so every size draws the same
            // geometry, just at a different scale.
            let point = [(column as f32 + 0.5) / scale, (row as f32 + 0.5) / scale];
            let mut rgb = TILE;
            for stroke in &STROKES {
                let alpha = coverage(stroke.distance(point), scale);
                rgb = over(rgb, stroke.color, alpha);
            }
            let alpha = coverage(tile_distance(point), scale);
            let at = ((row * size + column) * 4) as usize;
            pixels[at] = rgb[0];
            pixels[at + 1] = rgb[1];
            pixels[at + 2] = rgb[2];
            pixels[at + 3] = (alpha * 255.0).round() as u8;
        }
    }
    pixels
}

/// Antialiased coverage of a shape whose edge is `distance` design units away:
/// one pixel wide ramp centred on the edge, negative inside.
fn coverage(distance: f32, scale: f32) -> f32 {
    (0.5 - distance * scale).clamp(0.0, 1.0)
}

/// Composites `top` over `base` at `alpha`.
fn over(base: [u8; 3], top: [u8; 3], alpha: f32) -> [u8; 3] {
    let blend =
        |a: u8, b: u8| (f32::from(a).mul_add(1.0 - alpha, f32::from(b) * alpha)).round() as u8;
    [
        blend(base[0], top[0]),
        blend(base[1], top[1]),
        blend(base[2], top[2]),
    ]
}

impl Stroke {
    /// Distance from `point` to the stroke's outer edge, negative inside.
    ///
    /// The curve is flattened into short segments and the nearest one wins; the
    /// join bulges are inside the stroke, so the union has the right shape.
    fn distance(&self, point: [f32; 2]) -> f32 {
        let mut nearest = f32::MAX;
        let mut start = self.from;
        for step in 1..=SEGMENTS {
            let t = step as f32 / SEGMENTS as f32;
            let end = self.at(t);
            nearest = nearest.min(segment_distance(point, start, end) - self.half_width);
            start = end;
        }
        nearest
    }

    /// The point on the curve at parameter `t`, from 0 at `from` to 1 at `to`.
    fn at(&self, t: f32) -> [f32; 2] {
        let inverse = 1.0 - t;
        let weights = [inverse * inverse, 2.0 * inverse * t, t * t];
        [
            self.from[0].mul_add(
                weights[0],
                self.control[0].mul_add(weights[1], self.to[0] * weights[2]),
            ),
            self.from[1].mul_add(
                weights[0],
                self.control[1].mul_add(weights[1], self.to[1] * weights[2]),
            ),
        ]
    }
}

/// Distance from `point` to the segment `from`-`to`.
fn segment_distance(point: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let to_point = [point[0] - from[0], point[1] - from[1]];
    let along = [to[0] - from[0], to[1] - from[1]];
    let length_squared = along[0].mul_add(along[0], along[1] * along[1]);
    let projection = if length_squared > 0.0 {
        (to_point[0].mul_add(along[0], to_point[1] * along[1]) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let offset = [
        to_point[0] - along[0] * projection,
        to_point[1] - along[1] * projection,
    ];
    offset[0].hypot(offset[1])
}

/// Distance from `point` to the rounded tile's edge, negative inside.
fn tile_distance(point: [f32; 2]) -> f32 {
    let half = DESIGN / 2.0;
    let radius = TILE_RADIUS;
    let corner = [
        (point[0] - half).abs() - (half - radius),
        (point[1] - half).abs() - (half - radius),
    ];
    let outside = corner[0].max(0.0).hypot(corner[1].max(0.0));
    outside + corner[0].max(corner[1]).min(0.0) - radius
}

/// Encodes a frame as an ICO 32-bit DIB entry: the image bottom-up in BGRA,
/// followed by the 1-bit AND mask, which is unused because alpha carries the
/// shape.
fn dib(rgba: &[u8], size: u32) -> Vec<u8> {
    let mask_row = size.div_ceil(32) * 4;
    let mask_size = mask_row * size;
    let mut out = Vec::with_capacity(40 + (size * size * 4 + mask_size) as usize);
    let mut header = Vec::with_capacity(40);
    header.extend_from_slice(&40_u32.to_le_bytes());
    header.extend_from_slice(&size.to_le_bytes());
    header.extend_from_slice(&(size * 2).to_le_bytes());
    header.extend_from_slice(&1_u16.to_le_bytes());
    header.extend_from_slice(&32_u16.to_le_bytes());
    header.extend_from_slice(&0_u32.to_le_bytes());
    header.extend_from_slice(&(size * size * 4 + mask_size).to_le_bytes());
    header.extend_from_slice(&[0_u8; 16]);
    out.extend_from_slice(&header);
    for row in (0..size).rev() {
        for column in 0..size {
            let at = ((row * size + column) * 4) as usize;
            out.extend_from_slice(&[rgba[at + 2], rgba[at + 1], rgba[at], rgba[at + 3]]);
        }
    }
    out.resize(out.len() + mask_size as usize, 0);
    out
}

#[expect(
    clippy::print_stdout,
    reason = "the one-shot generator reports the file it rewrote to the developer"
)]
fn report(path: &Path) {
    println!("wrote {}", path.display());
}
