//! The application mark, embedded at compile time.
//!
//! The executables get the icon from `assets/app/xrs.rc` (see `build.rs`), which
//! is what the Windows shell and the GPUI window class read. `WindowOptions` also
//! takes an icon, but only X11 consults it, so the same file is decoded here and
//! passed along: one asset, no per-platform copies.
//!
//! Regenerate the icon with `cargo run --release --example gen-icon` after
//! editing `assets/app/icon.svg`.

#[cfg(not(windows))]
use std::sync::Arc;

/// The multi-size icon, exactly as it is compiled into the binaries.
///
/// Windows never reads it: its window class takes the icon from the resource
/// `build.rs` embeds (gpui-pre-windows calls `LoadImageW` on the module), so
/// only the other platforms decode this copy.
#[cfg(not(windows))]
pub(crate) const ICO: &[u8] = include_bytes!("../assets/app/icon.ico");

/// The largest frame of the mark, for platforms that take an icon per window.
///
/// Windows returns none without touching the asset: gpui-pre-windows draws the
/// icon from the embedded resource, so the decode was work for a value nothing
/// reads on this platform. A decode failure is not fatal: the window keeps its
/// default icon.
#[cfg(not(windows))]
pub(crate) fn window_icon() -> Option<Arc<image::RgbaImage>> {
    match image::load_from_memory(ICO) {
        Ok(image) => Some(Arc::new(image.into_rgba8())),
        Err(error) => {
            log::warn!("could not decode the window icon: {error}");
            None
        }
    }
}

/// The window icon is unused on Windows (see the other arm).
#[cfg(windows)]
pub(crate) fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    None
}
