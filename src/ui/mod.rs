//! GPUI user interface: theme, tokens, icons, components, pages and routing.

pub mod a11y;
pub mod components;
pub mod focus;
pub mod focus_visible;
pub mod icons;
pub mod image_cache;
pub mod input;
pub mod nav;
pub mod pages;
pub mod search_focus;
pub mod text;
pub mod theme;
#[expect(
    dead_code,
    reason = "token catalogue; adopted incrementally by components and pages"
)]
pub mod tokens;
pub mod video;
