//! Design tokens: every size, spacing, radius and type value used by the UI.
//!
//! Values come from x-web's Nov-2026 stylesheet . UI code
//! must use these constants instead of numeric literals; add a token here
//! (with its source) when a new value is needed.
//!
//! # Why there is no page zoom
//!
//! Browsers scale a page with Ctrl+= / Ctrl+- / Ctrl+0 by changing the
//! reference length every `rem` resolves to. This GPUI build offers the same
//! two levers — `Window::rem_size()` and `Window::scale_factor()` — but neither
//! reaches this UI: `rem_size` only changes sizes written in `rems` (every
//! token here is an absolute `Pixels`), `scale_factor` is the display's DPI and
//! is only settable under `test-support`, and there is no content transform on
//! elements. A working zoom therefore needs the token system to be
//! rem-relative first: turn every `px(...)` token into `rems(...)` (or multiply
//! it by a zoom factor at the point of use), then bind Ctrl+= / Ctrl+- / Ctrl+0
//! to `Window::set_rem_size`. Until that migration, the app ships no zoom
//! bindings rather than keys that would do nothing.

#![expect(
    non_snake_case,
    reason = "token names mirror the old constants (space::LG(), size::HEADER(), ...)"
)]

use std::sync::atomic::{AtomicU32, Ordering};

use gpui::{FontWeight, Pixels, Rgba, Styled, px};

/// The rem a browser would use at 100%: every token value below is written in
/// this 16px rem, so at zoom 1.0 the sizes are exactly the pixels they were.
pub const BASE_REM: f32 = 16.0;

/// Zoom steps for Ctrl+= / Ctrl+- , from 80% to 150%.
pub const ZOOM_STEPS: [f32; 6] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5];

/// The five stops of x-web's Settings > Display > Font size slider, on the
/// same scale as the zoom steps.
pub const FONT_STEPS: [f32; 5] = [0.9, 1.0, 1.1, 1.25, 1.5];

/// The page zoom the person chose, stored as f32 bits (0 means "never set",
/// i.e. 1.0) so a token can be read without an app handle.
static ZOOM: AtomicU32 = AtomicU32::new(0);

/// Windows' "Make text bigger" multiplier, stored as f32 bits (0 = 1.0).
static TEXT_SCALE: AtomicU32 = AtomicU32::new(0);

/// The high-contrast scheme's highlight colour (COLORREF + 1; 0 = off).
static HIGH_CONTRAST_RING: AtomicU32 = AtomicU32::new(0);

/// The zoom the person set with Ctrl+= or the font-size slider.
pub fn user_zoom() -> f32 {
    let raw = ZOOM.load(Ordering::Relaxed);
    if raw == 0 {
        1.0
    } else {
        f32::from_bits(raw - 1)
    }
}

/// How far Windows' "Make text bigger" scales the UI (1.0 is 100%).
pub fn text_scale() -> f32 {
    let raw = TEXT_SCALE.load(Ordering::Relaxed);
    if raw == 0 {
        1.0
    } else {
        f32::from_bits(raw - 1)
    }
}

/// Stores Windows' text scale; callers refresh the windows afterwards.
pub fn set_text_scale(scale: f32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    TEXT_SCALE.store(scale.to_bits().wrapping_add(1), Ordering::Relaxed);
}

/// The zoom every token is drawn at: the person's zoom times the text scale,
/// the way a browser multiplies its page zoom by the system text size.
pub fn zoom() -> f32 {
    scaled_zoom(user_zoom(), text_scale())
}

/// The zoom for a person's `user` zoom and Windows' `text` scale.
pub fn scaled_zoom(user: f32, text: f32) -> f32 {
    user * text
}

/// Stores the high-contrast focus-ring colour (a COLORREF), or clears it.
pub fn set_high_contrast_ring(colour: Option<u32>) {
    HIGH_CONTRAST_RING.store(
        colour.map_or(0, |colour| colour.wrapping_add(1)),
        Ordering::Relaxed,
    );
}

/// A COLORREF (0x00BBGGRR) as packed `0xRRGGBBAA` with full alpha.
pub const fn colourref_rgba(colour: u32) -> u32 {
    ((colour & 0xFF) << 24) | (((colour >> 8) & 0xFF) << 16) | (((colour >> 16) & 0xFF) << 8) | 0xFF
}

/// Sets the page zoom. Layouts read the tokens directly, so callers must
/// refresh the windows afterwards.
pub fn set_zoom(factor: f32) {
    let factor = factor.clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1]);
    ZOOM.store(factor.to_bits().wrapping_add(1), Ordering::Relaxed);
}

/// The next zoom step in `direction` (1 = in, -1 = out) from `current`.
///
/// A value between steps snaps to the step below before moving, so a stored
/// 1.05 goes to 1.1 rather than skipping a step.
pub fn next_zoom(current: f32, direction: i32) -> f32 {
    let index = ZOOM_STEPS
        .iter()
        .rposition(|step| *step <= current + 0.001)
        .unwrap_or(0);
    let next = if direction > 0 {
        (index + 1).min(ZOOM_STEPS.len() - 1)
    } else {
        index.saturating_sub(1)
    };
    ZOOM_STEPS[next]
}

/// The rem size the window reports: the base rem scaled by the zoom, which is
/// what `Window::set_rem_size` is given.
pub fn rem_size() -> Pixels {
    px(BASE_REM * zoom())
}

/// A token value at the current zoom; identical to the old constant at 1.0.
fn scaled(value: f32) -> Pixels {
    px(value * zoom())
}

/// Spacing scale on a 4px grid (`--space-*`).
pub mod space {
    use super::{Pixels, scaled};

    pub fn XXS() -> Pixels {
        scaled(2.0)
    }
    pub fn XS() -> Pixels {
        scaled(4.0)
    }
    pub fn SM() -> Pixels {
        scaled(8.0)
    }
    pub fn MD() -> Pixels {
        scaled(12.0)
    }
    pub fn LG() -> Pixels {
        scaled(16.0)
    }
    pub fn XL() -> Pixels {
        scaled(20.0)
    }
    pub fn XXL() -> Pixels {
        scaled(24.0)
    }
    pub fn XXXL() -> Pixels {
        scaled(32.0)
    }
    /// A 1px hairline, for the cases where a box's border sits inside its
    /// width and padding has to give the pixel back to keep an inset on the
    /// box's outer edge.
    pub fn HAIRLINE() -> Pixels {
        scaled(1.0)
    }
    /// Overlap of stacked face avatars inside a cell (4px, notification rows).
    pub fn FACE_OVERLAP() -> Pixels {
        scaled(-4.0)
    }
    /// Give-back under a thread prompt so its cell lands on x-web's 38px.
    pub fn PROMPT_PULL() -> Pixels {
        scaled(-2.0)
    }
    /// Overlap of the news facepile's 26px boxes: x-web steps its 22px faces
    /// 12px apart, i.e. 10px of circle showing past the ring.
    pub fn AVATAR_OVERLAP() -> Pixels {
        scaled(-14.0)
    }
    /// Pull under the discovery column's last card: x-web leaves 12 rows
    /// between "Who to follow" and its footer, while the card stack itself uses
    /// 16 (ref-home-1280x1400-light.png: card bottom 1333, footer ink 1347).
    pub fn FOOTER_PULL() -> Pixels {
        scaled(-4.0)
    }
}

/// Search-pill internals, measured from x-web's two search fields.
///
/// x-web puts the magnifier's ink 8px into the Explore header's pill and 16px
/// into the discovery column's pill, and the placeholder's first glyph 28px
/// and 41px from the same edge (explore.png, home.png). Our 18px magnifier
/// 16px asset draws its ink a little inside its box, and the 15px placeholder
/// font carries a three-pixel left bearing, so the layout compensates for both.
pub mod search_pill {
    use super::{Pixels, scaled};

    /// The magnifier's box. x-web's search SVGs carry the served classes
    /// `.r-1janqcz{width:16px}` and `.r-10ptun7{height:16px}` on every page,
    /// and the rendered ink measures 14px inside it (explore.png, home.png).
    pub fn ICON() -> Pixels {
        scaled(16.0)
    }
    /// The magnifier ink's offset in the Explore header's pill (live 1280
    /// probe: ink at 15.5 from the pill's left edge, the discovery column's
    /// 16px inset).
    pub fn HEADER_INSET() -> Pixels {
        scaled(16.0)
    }
    /// The text's first-glyph offset in the Explore header's pill: the live
    /// 1280 probe reads 34.5 in the empty field and 35.5 typed, and our font's
    /// smaller bearing puts the ink at 35 for a 37px origin.
    pub fn HEADER_TEXT() -> Pixels {
        scaled(37.0)
    }
    /// The magnifier ink's offset in the discovery column's pill.
    pub fn SIDEBAR_INSET() -> Pixels {
        scaled(16.0)
    }
    /// The text's first-glyph offset in the discovery column's pill: the live
    /// 1280 probe reads 34.5 in the empty field and 35.5 typed, and our font's
    /// smaller bearing puts the ink at 35 for a 37px origin.
    pub fn SIDEBAR_TEXT() -> Pixels {
        scaled(37.0)
    }
    /// The members page's "Search for people" pill text origin: the r35 live
    /// capture reads the placeholder ink 39 in from the pill's left (pill
    /// 300..866, text 339), which our font lands on a 38px origin.
    pub fn MEMBERS_TEXT() -> Pixels {
        scaled(38.0)
    }
    /// x-web's clear button in a search pill with text: a 22px square whose
    /// right edge sits 14 from the pill's (live 1280 probe: 773.5..795.5 in
    /// the Explore pill ending at 809.5).
    pub fn CLEAR_BOX() -> Pixels {
        scaled(22.0)
    }
    /// The clear button's inset from the pill's right edge.
    pub fn CLEAR_INSET() -> Pixels {
        scaled(14.0)
    }
    /// What sits between a pill's left edge and the magnifier's ink: the 1px
    /// field border and the asset's one-pixel leading bearing.
    pub fn BOX_BEARING() -> Pixels {
        scaled(2.0)
    }
    /// The placeholder font's left bearing, between the text box and its ink.
    pub fn TEXT_BEARING() -> Pixels {
        scaled(3.0)
    }
    /// A search field's border width.
    pub fn BORDER() -> Pixels {
        scaled(1.0)
    }
}

/// Search-page header metrics (live x-web at 1240): 36px back/overflow
/// buttons, an 8px left inset, 28px and 25px gaps around the pill and an
/// 11px right inset, so the 44px pill spans the column minus 72px on each
/// side.
pub mod search_header {
    use super::{Pixels, scaled};

    pub fn BUTTON() -> Pixels {
        scaled(36.0)
    }
    /// Gap between the back button and the pill. x-web's pill starts 72px from
    /// the column's left edge: 8px header padding + the 36px button + this 28px
    /// (DOM: back 291.5..327.5, pill 356.5 in a 283.5 column).
    pub fn BACK_GAP() -> Pixels {
        scaled(28.0)
    }
    /// Gap between the pill and the overflow button: x-web's pill ends 808.5
    /// and the 36px button starts 834.5 (DOM at 1280).
    pub fn MORE_GAP() -> Pixels {
        scaled(26.0)
    }
    /// The inset from the pill's right edge to the column's right edge: 26 gap +
    /// the 36px button + the 11px right inset, x-web's 72.5 at 1280.
    pub fn PILL_RIGHT_INSET() -> Pixels {
        MORE_GAP() + BUTTON() + RIGHT_INSET()
    }
    /// The inset from the column's left edge to the pill, as x-web draws it.
    pub fn PILL_LEFT_INSET() -> Pixels {
        super::space::SM() + BUTTON() + BACK_GAP()
    }
    pub fn RIGHT_INSET() -> Pixels {
        scaled(11.0)
    }
}

/// Corner radii.
pub mod radius {
    use super::{Pixels, scaled};

    pub fn SM() -> Pixels {
        scaled(4.0)
    }
    pub fn MD() -> Pixels {
        scaled(8.0)
    }
    pub fn MEDIA() -> Pixels {
        scaled(16.0)
    }
    pub fn CARD() -> Pixels {
        scaled(16.0)
    }
    /// `summary` card thumbnail corner (x-web insets the small preview).
    pub fn CARD_THUMB() -> Pixels {
        scaled(8.0)
    }
    /// Quoted-post card radius: x-web rounds a quote to 12, one step below the
    /// 16px media corner (measured on post-tall.png: the top border's straight
    /// run starts 11px in from the card's left edge).
    pub fn QUOTE_CARD() -> Pixels {
        // x-web's quoted-post card is 16px round on both the post page and the
        // Post activity list (1px #CFD9DE border, media clipped by the card).
        scaled(16.0)
    }
    pub fn MODAL() -> Pixels {
        scaled(16.0)
    }
    pub fn SHEET() -> Pixels {
        scaled(24.0)
    }
    /// Explore news-story thumbnail (12px, x-web "Today's News" row).
    pub fn THUMB() -> Pixels {
        scaled(12.0)
    }
    /// A floating menu panel's corner: x-web's More menu rounds to 12 (live
    /// 1280 probe), one step below the 16px cards.
    pub fn MENU() -> Pixels {
        scaled(12.0)
    }
    /// A sports score card's corner: x-web rounds its live 168x120 card to 24.
    pub fn SCORE() -> Pixels {
        scaled(24.0)
    }
    /// Pills and circles; larger than any element so it always rounds fully.
    pub fn PILL() -> Pixels {
        scaled(9999.0)
    }
    /// The Premium plan card's corner (rounded-[20px], dom/premium.html).
    pub fn PLAN() -> Pixels {
        scaled(20.0)
    }
}

/// A font size paired with its line height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: Pixels,
    pub line_height: Pixels,
}

fn text(size: f32, line_height: f32) -> TextStyle {
    TextStyle {
        size: scaled(size),
        line_height: scaled(line_height),
    }
}

/// Type scale (x-web `--font-size-*` / `--line-height-*`).
pub mod type_scale {
    use super::{TextStyle, text};

    pub fn MICRO() -> TextStyle {
        text(11.0, 12.0)
    }
    pub fn CAPTION() -> TextStyle {
        text(13.0, 16.0)
    }
    pub fn SMALL() -> TextStyle {
        text(14.0, 16.0)
    }
    /// The relevance chip's label: x-web renders it at 15px Chirp, but the
    /// system font we fall back to runs "No" 2px wide of Chirp at that size,
    /// so the pills miss x-web's 69/73 widths; 14.5 lands both within a px.
    pub fn CHIP_LABEL() -> TextStyle {
        text(14.5, 20.0)
    }
    /// Timeline body text, names, handles.
    pub fn BODY() -> TextStyle {
        text(15.0, 20.0)
    }
    /// A centred info sheet's title: x-web's "Professional Categories" head is
    /// 26/32 at weight 800 (live probe, r36).
    pub fn SHEET_TITLE() -> TextStyle {
        text(26.0, 32.0)
    }
    /// The dense user cell's line style: x-web's People rows draw the name,
    /// handle and bio on 15/18 lines (fresh DOM at 1280: each span is 18 tall,
    /// the handle 4px under the name and the bio 6px under the handle).
    pub fn USER_LINE() -> TextStyle {
        text(15.0, 18.0)
    }
    pub fn BODY_LARGE() -> TextStyle {
        text(17.0, 20.0)
    }
    /// A sports score card's status line: x-web renders "Final"/"Today" and
    /// the kick-off time at 12/18 (live DOM, r30).
    pub fn SCORE_STATUS() -> TextStyle {
        text(12.0, 18.0)
    }
    /// The promo card's body line: x-web renders "It finds the best price…"
    /// at 14/20 (its inner span measures 302.9x36 for two lines).
    pub fn PROMO_BODY() -> TextStyle {
        text(14.0, 20.0)
    }
    /// Explore news-story title: x-web renders the story headline 17/20 bold
    /// (the served DOM's computed style, r20 probe), two lines tall in a row.
    pub fn STORY_TITLE() -> TextStyle {
        text(17.0, 20.0)
    }
    pub fn TITLE() -> TextStyle {
        text(20.0, 24.0)
    }
    /// Focal post text on the post-detail page (x-web renders a standalone
    /// post one step larger than the timeline, 17/24).
    /// A narrow page header's title: x-web's settings page draws it at
    /// 17/24 bold on its 53px bar (fresh 480 probe).
    pub fn PAGE_TITLE_COMPACT() -> TextStyle {
        text(17.0, 24.0)
    }
    pub fn FOCAL() -> TextStyle {
        text(17.0, 24.0)
    }
    pub fn HEADLINE() -> TextStyle {
        text(26.0, 32.0)
    }
    /// A community's name at the head of its page (31/36 bold,
    /// ref-community.png).
    pub fn COMMUNITY_TITLE() -> TextStyle {
        text(31.0, 36.0)
    }
    pub fn DISPLAY() -> TextStyle {
        text(30.0, 36.0)
    }
    /// Empty-state heading (31px/36px, x-web `empty_state_header_text`).
    pub fn EMPTY_TITLE() -> TextStyle {
        text(31.0, 36.0)
    }
    pub fn DISPLAY_LARGE() -> TextStyle {
        text(34.0, 40.0)
    }
    /// A plan's headline price in the Premium sheet: x-web renders
    /// text-[44px] with leading-none, so the line is as tall as the glyphs.
    pub fn PRICE() -> TextStyle {
        text(44.0, 44.0)
    }
    /// The logged-out landing's heading: x-web's 64/72 extra-bold
    /// "Happening now".
    pub fn LANDING_TITLE() -> TextStyle {
        text(64.0, 72.0)
    }
}

/// Families tried after the UI font, in order, so glyphs the primary face does
/// not carry (emoji in display names and post text, arrows, symbols) render
/// instead of tofu boxes. Windows ships the first two.
pub const FONT_FALLBACKS: [&str; 4] = ["Segoe UI Emoji", "Segoe UI Symbol", "Segoe UI", "Arial"];

/// The family the system draws colour emoji with; xrs ships no emoji artwork,
/// so pickers and glyph grids name this face directly.
pub fn emoji_font() -> &'static str {
    FONT_FALLBACKS[0]
}

/// The fallback chain as gpui's font configuration wants it.
pub fn font_fallbacks() -> gpui::FontFallbacks {
    gpui::FontFallbacks::from_fonts(
        FONT_FALLBACKS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
    )
}

/// Font weights used by Chirp (falls back to the system UI font).
pub mod weight {
    use super::FontWeight;

    pub const REGULAR: FontWeight = FontWeight::NORMAL;
    pub const MEDIUM: FontWeight = FontWeight::MEDIUM;
    pub const BOLD: FontWeight = FontWeight::BOLD;
    pub const HEAVY: FontWeight = FontWeight::EXTRA_BOLD;
}

/// Fixed component and layout dimensions.
pub mod size {
    use super::{Pixels, scaled};

    /// Left rail, icons only: the 68px slot the column placement reserves
    /// (home.png's collapsed column).
    pub fn RAIL_COLLAPSED() -> Pixels {
        scaled(68.0)
    }
    /// Left rail with labels: the 256px slot the placement reserves
    /// (256 = 72 + 184, home-wide.png).
    pub fn RAIL_EXPANDED() -> Pixels {
        scaled(256.0)
    }
    /// Gap between the rail slot and the timeline column (home-wide.png).
    pub fn RAIL_GAP() -> Pixels {
        scaled(12.0)
    }
    /// The nav column the rail paints inside its slot: x-web's live icon nav is
    /// 72px wide (1250 DOM: 86.5..158.5, the column on 166.5) and its labelled
    /// nav 259px (1280 DOM: 15.5..274.5, the column on 283) — 4px and 3px wider
    /// than the slot, running into the gap so the space left to the column is
    /// x-web's 8px (icon) and 9px (labelled).
    pub fn RAIL_NAV_COLLAPSED() -> Pixels {
        scaled(72.0)
    }
    pub fn RAIL_NAV_EXPANDED() -> Pixels {
        scaled(259.0)
    }
    /// One arrow-key press on a timeline scrolls about 40px (x-web's
    /// document scroll with nothing focused).
    pub fn SCROLL_LINE() -> Pixels {
        scaled(40.0)
    }
    /// The page scrollbar: x-web's 15px strip with a 9px thumb inset 3px a
    /// side, and the 18px arrow-button bands at each end that keep the thumb
    /// off the very top and bottom (live 1280 capture).
    pub fn SCROLLBAR() -> Pixels {
        scaled(15.0)
    }
    pub fn SCROLLBAR_THUMB() -> Pixels {
        scaled(9.0)
    }
    pub fn SCROLLBAR_INSET() -> Pixels {
        scaled(3.0)
    }
    pub fn SCROLLBAR_BUTTON() -> Pixels {
        scaled(18.0)
    }
    /// How far x-web lifts the account menu above the account button: the
    /// panel's bottom edge sits 10px over the 65px button (live 1280: panel
    /// bottom 812.9, button top 822.9).
    pub fn ACCOUNT_MENU_LIFT() -> Pixels {
        scaled(10.0)
    }
    /// The account switcher's hit box: x-web draws the labelled pill across
    /// its 259px nav and a 64x64 circle (40px avatar + 12px a side) centred in
    /// the 72px icon rail (live 1280 and 1250 DOM), never stretched to the
    /// rail's full width.
    pub fn ACCOUNT_CELL() -> Pixels {
        scaled(64.0)
    }
    /// Gap between the timeline column and the right sidebar (home.png).
    pub fn SIDEBAR_GAP() -> Pixels {
        scaled(30.0)
    }
    /// The tighter gap x-web keeps while the discovery column is squeezed: at
    /// 1020-1100 the column's right hairline and the card's left border sit 20px
    /// apart (live x-web captures), not the 30px of the full layout.
    pub fn SIDEBAR_GAP_MIN() -> Pixels {
        scaled(20.0)
    }
    /// Space above the discovery column's search pill: the pill's top border
    /// sits on row 7 of every 1280 reference (home.png, bookmarks.png).
    pub fn SIDEBAR_SEARCH_TOP() -> Pixels {
        scaled(7.0)
    }
    /// Top padding of the discovery column's card stack: the live 1280 DOM
    /// has `padding-top: 12px` on the scroller behind every route's first
    /// card (the Search filters card sits on 12), and on Home the fixed pill
    /// row sits above it, so the first card lands on 12 + 53 = 65.
    pub fn SIDEBAR_CARDS_TOP() -> Pixels {
        scaled(12.0)
    }
    /// x-web's page scrollbar: its `documentElement.clientWidth` is 15px
    /// under `innerWidth` at every width, so its column placement is computed
    /// on the narrower number (live 1280/1100/988 probe, 2026-12).
    pub fn SIDEBAR_SCROLLBAR() -> Pixels {
        scaled(15.0)
    }
    /// The gap x-web leaves between the discovery column's edge and a card:
    /// its cards are 348 wide in the 350 column and 288 in the 290 one, so 1px
    /// on each side (live 1280 and 988 DOM).
    pub fn SIDEBAR_CARD_INSET() -> Pixels {
        scaled(1.0)
    }
    /// The empty card x-web's Explore column opens with: a 2px box with its
    /// top hairline and no content (a hidden module's slot), so the news card
    /// starts on 30, not 12 (live 1280 DOM; explore.png shows the hairline).
    pub fn SIDEBAR_EMPTY_MODULE() -> Pixels {
        scaled(2.0)
    }
    /// Space between the discovery column's search pill and the card stack:
    /// the pill ends on row 50.5 and the stack starts on 64.5, so 2 rows sit
    /// under the pill once the stack's own 12px top padding is counted.
    pub fn SIDEBAR_SEARCH_GAP() -> Pixels {
        scaled(2.0)
    }
    /// Height of the logo row above the rail's destinations: the 32px logo with
    /// x-web's 13px breathing room above and below (home-wide.png).
    pub fn RAIL_LOGO() -> Pixels {
        scaled(58.0)
    }
    pub fn TIMELINE() -> Pixels {
        scaled(600.0)
    }
    pub fn SIDEBAR() -> Pixels {
        scaled(350.0)
    }
    /// The discovery column when the window only just fits it: x-web shows a
    /// ~290px column at 1100 (shots-chrome/home-1100.png).
    pub fn SIDEBAR_MIN() -> Pixels {
        scaled(290.0)
    }
    /// The 2px the reference three-column group sits right of the mathematical
    /// centre: home.png puts the column hairline at 189 (not 190), home-wide.png
    /// at 443 (not 444), and the 1020 band at 84.
    pub fn GROUP_BIAS() -> Pixels {
        scaled(2.0)
    }
    /// The gutter x-web's narrow (sub-1005) layout keeps before the rail.
    pub fn NARROW_GUTTER() -> Pixels {
        scaled(8.0)
    }
    /// Where x-web's narrow layout stops pinning the rail to the gutter and
    /// starts placing it one third into the leftover width (720px).
    pub fn NARROW_BREAKPOINT() -> Pixels {
        scaled(720.0)
    }
    pub fn HEADER() -> Pixels {
        scaled(53.0)
    }
    /// The advanced-search form's outlined field: x-web's box is 58px with the
    /// label inside at the top and the input line under it (DOM at 1280: box
    /// 237..296, input 267..287).
    pub fn ADVANCED_FIELD() -> Pixels {
        scaled(58.0)
    }
    /// The advanced search dialog's Search pill, 32px tall in x-web's header
    /// (DOM: 842.9,135.5 81.1x32).
    pub fn ADVANCED_ACTION() -> Pixels {
        scaled(32.0)
    }
    /// The relevance chip's label-side inset: x-web pads the pill 0 12 0 15
    /// (DOM at 1280: chip 715.6..784.6, label at 731.6, icon at 754).
    pub fn RELEVANCE_CHIP_PAD() -> Pixels {
        scaled(15.0)
    }
    /// x-web's settings dialog at desktop widths: 600 wide and 650 tall,
    /// centred on the modal scrim (a 2026 probe at 1280x900: the card runs
    /// x 340..940, y 125..775).
    pub fn SETTINGS_DIALOG() -> Pixels {
        scaled(600.0)
    }
    /// The same dialog's height (650: 125 above and 125 below in a 900 window).
    pub fn SETTINGS_DIALOG_HEIGHT() -> Pixels {
        scaled(650.0)
    }
    /// The dialog head's close slot: x-web gives the glyph 56px from the 16px
    /// inset, with its 36px button hanging 8px into the padding; the title
    /// then starts at 72.
    pub fn SETTINGS_CLOSE() -> Pixels {
        scaled(56.0)
    }
    /// A bordered header row: the 53px content box plus the 1px hairline that
    /// x-web draws *below* it. The divider row is 53 (communities.png) and a
    /// 53px header above a tab bar ends on 106 (explore.png, notifications.png),
    /// so the hairline must sit outside the 53px box rather than replace its
    /// last row.
    pub fn HEADER_LINE() -> Pixels {
        scaled(54.0)
    }
    /// Compact (mobile-web) bottom bar: 53px including its top hairline (the
    /// 480 phone capture has the divider on row 847 and the bar running to
    /// 900). The 64px the stylesheet's clearance suggested is the content
    /// inset above it, not the bar.
    pub fn BOTTOM_NAV() -> Pixels {
        scaled(53.0)
    }
    /// The phone top bar's height: x-web's mobile bar is 53px (r22 measured
    /// ours at 49), so this is the bar's box, not the old 50px guess.
    pub fn COMPACT_HEADER() -> Pixels {
        scaled(53.0)
    }
    /// The phone bar's search pill: 43px tall, so it sits 5..48 inside the 53px
    /// bar (x-web's mobile captures) when the bar centres it.
    pub fn PHONE_PILL() -> Pixels {
        scaled(43.0)
    }
    /// The phone bar's horizontal inset: 16px from the window edge to the
    /// avatar (x-web's captures; ours had drifted to 24).
    pub fn PHONE_BAR_INSET() -> Pixels {
        scaled(16.0)
    }
    /// The gap between the avatar and the bar's centre slot: 16 inset + 32
    /// avatar + 24 gap puts the pill on 72, as in x-web's mobile captures.
    pub fn PHONE_BAR_GAP() -> Pixels {
        scaled(24.0)
    }
    /// The phone bar's action slot: with 16 outset, a 32 avatar, the 24 gap and
    /// the 248 search pill (x-web's 72..320) it makes the bar's 480 total.
    pub fn PHONE_BAR_ACTION() -> Pixels {
        scaled(144.0)
    }
    pub fn FAB() -> Pixels {
        scaled(56.0)
    }
    pub fn POST_BUTTON() -> Pixels {
        scaled(52.0)
    }
    /// Post button when the rail shows labels (232px wide pill, home-wide.png).
    pub fn POST_BUTTON_WIDE() -> Pixels {
        scaled(232.0)
    }
    /// Rail destination row in the collapsed rail: a 50px hover pill, and the
    /// row height x-web stacks to a 50.3px pitch (home.png).
    pub fn NAV_ITEM() -> Pixels {
        scaled(50.0)
    }
    /// The pitch x-web stacks rail destinations on: 26.25px glyph + 24px
    /// padding = 50.25. gpui rounds each row's style height to a device pixel,
    /// so the rail spreads this pitch with its destinations block's
    /// justify-between instead of a per-row height (home.png: 58 + 11 * 50.25
    /// + 8 = 619 is the Post row).
    pub fn NAV_ITEM_PITCH() -> Pixels {
        scaled(50.25)
    }
    /// Destination row with its 20px label (26.25px glyph + 2x16px, the 58.3px
    /// pitch home-wide.png measures).
    pub fn NAV_ITEM_WIDE() -> Pixels {
        scaled(58.0)
    }
    /// The pitch x-web stacks labelled destinations on: 26.25 + 32 = 58.25.
    /// Like the collapsed pitch, gpui rounds a row's height, so the rail
    /// spreads this one with the destinations block (11 rows -> 641).
    pub fn NAV_ITEM_WIDE_PITCH() -> Pixels {
        scaled(58.25)
    }
    pub fn BUTTON() -> Pixels {
        scaled(36.0)
    }
    /// x-web's "Reply" pill: 15/20 bold with 16px side padding measures 74
    /// wide (post-tall.png, and the same pill in compose.png).
    pub fn REPLY_PILL() -> Pixels {
        scaled(74.0)
    }
    pub fn BUTTON_SMALL() -> Pixels {
        scaled(32.0)
    }
    /// The Trending hero card's "Explore" pill: 36px plus its 1px accent border
    /// on each side, as the reference renders it (explore-trending.png).
    pub fn BANNER_BUTTON() -> Pixels {
        scaled(38.0)
    }
    pub fn TAB_UNDERLINE() -> Pixels {
        scaled(4.0)
    }
    /// The trend row's overflow glyph: the live DOM's ⋯ button is 18.8 wide and
    /// 20 tall (the row is 284..350 in a 66px cell, so the glyph sits at its
    /// content top), flush with the row's 16px right padding.
    pub fn TREND_MORE_WIDTH() -> Pixels {
        scaled(18.8)
    }
    pub fn TREND_MORE_HEIGHT() -> Pixels {
        scaled(20.0)
    }
    /// The trend ⋯ menu's card width: x-web's live card is 337.5 wide at both
    /// 1280 and 1100, whatever its labels are (16 padding + an 18.8 glyph +
    /// The trend ⋯ button's top-right corner on the 1280 Explore page (live
    /// DOM: 846.8..865.6 by 297..317): the capture aid places its menu there
    /// so the card hangs off the button's corner.
    pub fn MENU_AID_ANCHOR_X() -> Pixels {
        scaled(865.6)
    }
    /// The trend ⋯ button's top row (see `MENU_AID_ANCHOR_X`).
    pub fn MENU_AID_ANCHOR_Y() -> Pixels {
        scaled(297.0)
    }
    /// a 12 gap + the label + 16).
    pub fn MENU_TREND_WIDTH() -> Pixels {
        scaled(337.5)
    }
    /// Gap between the Explore header's search pill and its settings button on
    /// a wide window: the *visible* pill's border box ends at 809.5 and the
    /// 36px Settings button starts at 838.5 in the live 1280 DOM, so the gap is
    /// 29 rows.
    pub fn HEADER_GAP_WIDE() -> Pixels {
        scaled(29.0)
    }
    /// Explore header's left inset: the visible pill's border box starts 16
    /// rows into the column (DOM: column 283.5, pill 299.5). The transparent
    /// wrapper inside it starts at 300.5 — the 1px border is why an inner-box
    /// The Explore header's back arrow: x-web pulls the 36px button 7 rows
    /// into the 16-row inset (its glyph ink starts 23.5 into the column, 307 in
    /// 283.5) and leaves 13 between the button and the pill.
    pub fn EXPLORE_BACK_PULL() -> Pixels {
        scaled(7.0)
    }
    /// The gap between the Explore header's back button and the search pill.
    pub fn EXPLORE_BACK_GAP() -> Pixels {
        scaled(13.0)
    }
    /// measurement reads 17.
    pub fn EXPLORE_LEFT_INSET() -> Pixels {
        scaled(16.0)
    }
    /// Explore header's right inset: the gear's 36px button ends 7 rows before
    /// the column's right edge (DOM: 874.5 in an 881.5 box).
    pub fn EXPLORE_RIGHT_INSET() -> Pixels {
        scaled(7.0)
    }
    /// The pill's width for a column: the space the insets, the gap and the
    /// 36px gear leave. At x-web's 598px column this is 510 — the visible
    /// pill's border box; the transparent wrapper inside it is 508.
    pub fn EXPLORE_PILL_WIDTH(column: Pixels) -> Pixels {
        column
            - EXPLORE_LEFT_INSET()
            - HEADER_GAP_WIDE()
            - ACTION_TARGET_LARGE()
            - EXPLORE_RIGHT_INSET()
    }
    /// The Explore header's pill-to-gear gap on a narrow desktop window: the
    /// 480px desktop page puts the visible pill's border box at 87..404 and the
    /// 36px gear at 436..472 (an 8-row right inset), so the gap is 32 rows.
    pub fn HEADER_GAP_NARROW() -> Pixels {
        scaled(32.0)
    }
    /// The composer's progress ring stroke (2px, x-web's arc).
    pub fn PROGRESS_STROKE() -> Pixels {
        scaled(2.0)
    }
    /// One compose-toolbar action's glyph (20px).
    pub fn COMPOSE_TOOL_GLYPH() -> Pixels {
        scaled(20.0)
    }
    /// One compose-toolbar action's target (34px).
    pub fn COMPOSE_TOOL_TARGET() -> Pixels {
        scaled(34.0)
    }
    /// Small optical pull toward a row's edge: the back button and the row
    /// toolbar's two circles sit 6px inside their padding (post.png).
    pub fn OPTICAL_PULL() -> Pixels {
        scaled(6.0)
    }
    /// A larger optical pull: the Grok/overflow pair sits 8px inside the
    /// row's right padding (post.png).
    pub fn OPTICAL_PULL_MEDIUM() -> Pixels {
        scaled(8.0)
    }
    /// The dot that marks a continued thread (2px, post-tall.png).
    pub fn THREAD_DOT() -> Pixels {
        scaled(2.0)
    }
    /// The space between thread dots, 9px centre to centre (post-tall.png).
    pub fn THREAD_DOT_GAP() -> Pixels {
        scaled(7.0)
    }
    /// The gap between a row's bookmark and share actions (7px, post.png).
    pub fn ACTION_PAIR_GAP() -> Pixels {
        scaled(7.0)
    }
    /// How far an action glyph is pulled left so its ink starts on the cell's
    /// edge: the action SVGs leave a 2px left bearing inside their box, which
    /// home.png does not have (its glyphs start at 255/370/485/605 while ours
    /// started 2-6px in).
    pub fn ACTION_ICON_PULL() -> Pixels {
        scaled(2.0)
    }
    /// How far the row share glyph is nudged right inside its cell: our
    /// share asset's ink lands 3px left of x-web's in the same 25px cell
    /// (home.png puts the share ink 2px from the row's edge, ours 5).
    pub fn SHARE_GLYPH_NUDGE() -> Pixels {
        scaled(3.0)
    }
    /// A row action's glyph (20px, post.png).
    pub fn ACTION_ICON() -> Pixels {
        scaled(20.0)
    }
    /// One cell of a row's trailing bookmark/share pair: x-web puts the two
    /// icons 25px apart with the pair flush to the row's right edge
    /// (home.png: icons at 722 and 747 with the row ending at 771).
    pub fn ACTION_PAIR_CELL() -> Pixels {
        scaled(25.0)
    }
    /// The fan-account label glyph beside a handle (16px, post.png).
    pub fn FAN_LABEL() -> Pixels {
        scaled(16.0)
    }
    /// The compact profile header's banner height (140px): x-web's narrow
    /// page shows this band under the 53px bar (profile-narrow.png: the banner
    /// runs 53..193 for a 412px column, a touch taller than a 3:1 slice).
    pub fn BANNER_COMPACT() -> Pixels {
        scaled(140.0)
    }

    /// The hover card's width (300px, x-web's profile preview).
    pub fn HOVER_CARD() -> Pixels {
        scaled(300.0)
    }
    /// The hover card's avatar (64px).
    pub fn HOVER_CARD_AVATAR() -> Pixels {
        scaled(64.0)
    }
    /// How far the hover card floats off the name it belongs to (12px).
    pub fn HOVER_CARD_OFFSET() -> Pixels {
        scaled(12.0)
    }
    /// The list-members sheet's width (598px, the 600px column less its two
    /// hairlines).
    pub fn LIST_MEMBERS() -> Pixels {
        scaled(598.0)
    }
    /// The list-members sheet's tallest height (636px).
    pub fn LIST_MEMBERS_HEIGHT() -> Pixels {
        scaled(636.0)
    }
    /// The narrowest column a profile renders its header at (586px, the 600px
    /// column less the scrollbar's room).
    pub fn PROFILE_COMPACT_MIN() -> Pixels {
        scaled(586.0)
    }
    /// How far the compact profile header scrolls before its title fades in
    /// (140px).
    pub fn PROFILE_TITLE_FADE() -> Pixels {
        scaled(140.0)
    }
    /// The search empty-state block's width: x-web's empty state draws a
    /// 336px wrap centred in the 600px results column (DOM at 1280: the block
    /// is 414.5..750.5 inside 283.5..881.5).
    pub fn EMPTY_BLOCK() -> Pixels {
        scaled(336.0)
    }
    /// The narrowest window xrs opens at. Keep the 480px compact layout
    /// reachable even when the Windows accessibility text scale is large.
    pub fn WINDOW_MIN_WIDTH() -> Pixels {
        scaled(360.0).min(super::px(480.0 * super::user_zoom()))
    }
    /// The shortest window xrs opens at: the rail's compact row rule keeps
    /// the account cell above the fold at this height (500 gets five
    /// destinations plus More; 600 gets seven), so the shell stays whole when
    /// the window is snapped small.
    pub fn WINDOW_MIN_HEIGHT() -> Pixels {
        scaled(500.0)
    }
    /// The text caret's width (2px).
    pub fn CARET() -> Pixels {
        scaled(2.0)
    }
    /// The right inset x-web's notifications tab strip leaves in a column at
    /// its 600px cap (measured: the "All" underline centres 138.5px into a
    /// 600px column, 94.5px into the 412px one a 480px window gets, which is
    /// 600-12 and 412-0 with the strip's own label widths).
    pub fn TAB_STRIP_INSET() -> Pixels {
        scaled(12.0)
    }
    /// Approximate X home tab label width (web-ui.md S4.1).
    pub fn TAB_LABEL() -> Pixels {
        scaled(56.0)
    }
    /// How far a growing tab's underline bar sits inside its padded label box:
    /// x-web's bar is the label plus 2px a side while the box adds 12, so the
    /// bar starts 10px in on each side (the "Mentions" bar measured 67px wide
    /// in a 90px box).
    pub fn TAB_BAR_INSET() -> Pixels {
        scaled(10.0)
    }
    /// Padding inside a search tab's label box: x-web draws the search
    /// underline as the label plus 3px a side (a 56px minimum on "Top").
    pub fn TAB_LABEL_PAD() -> Pixels {
        scaled(3.0)
    }
    /// The add-column button at the end of Home's tab strip. The live 1280 DOM
    /// gives the two tabs 263.8 and 281.3 (their labels plus an equal share of
    /// the free space) and leaves 52.9 for the button, putting the plus at
    /// 855.5 (r32 probe).
    pub fn TAB_ADD_COLUMN() -> Pixels {
        scaled(52.9)
    }
    /// The same button on a narrow window: home-narrow.png's tabs are 183.5px
    /// wide, which leaves 44px of 411 for the plus button.
    pub fn TAB_ADD_COLUMN_NARROW() -> Pixels {
        scaled(44.0)
    }
    /// Width budget for a post's window title: the author, "on X:" and as much
    /// of the text as fits, measured in the body face like a browser tab.
    pub fn TITLE_TEXT() -> Pixels {
        scaled(520.0)
    }
    /// The startup splash's X mark, roughly the Android client's launch logo.
    pub fn SPLASH_LOGO() -> Pixels {
        scaled(72.0)
    }
    /// The logged-out landing's content column (x-web's hero sits in a ~620px
    /// column beside its sign-up card).
    pub fn LANDING_COLUMN() -> Pixels {
        scaled(620.0)
    }
    /// The logged-out landing's X mark (~48px, x-web's hero logo).
    pub fn LANDING_LOGO() -> Pixels {
        scaled(48.0)
    }
    /// The landing's Sign in pill, x-web's 300px auth button.
    pub fn LANDING_BUTTON() -> Pixels {
        scaled(300.0)
    }
    /// The offline banner's height (a slim strip above the page).
    pub fn OFFLINE_BANNER() -> Pixels {
        scaled(40.0)
    }
    /// Gap between the photo viewer's count items, measured from x-web's
    /// 1280 capture (icon centres ~128px apart).
    pub fn VIEWER_COUNT_GAP() -> Pixels {
        scaled(88.0)
    }
    /// A page's conversation-footer prompt ("Show more replies", "Show
    /// probable spam"): x-web draws a 48px cell with a centered 15/20 accent
    /// label and the strip's 1px hairline, so the box is 49.
    pub fn CONVERSATION_FOOTER() -> Pixels {
        scaled(49.0)
    }
    /// The Embed sheet's full-width "Copy code" pill: x-web draws it 44px
    /// tall across the sheet's 568px content width.
    pub fn EMBED_COPY() -> Pixels {
        scaled(44.0)
    }
    /// The band under the lightbox media that holds the counts row; x-web
    /// keeps the photo itself 48px shorter so the white icons sit on black.
    pub fn VIEWER_COUNTS_BAND() -> Pixels {
        scaled(48.0)
    }
    /// The photo viewer's reply pane at desktop widths (1280 - 920 stage).
    pub fn VIEWER_PANE() -> Pixels {
        scaled(360.0)
    }
    /// Below this viewport width the viewer is photo-only, as on x-web's phone
    /// layout.
    pub fn VIEWER_PANE_MIN_WIDTH() -> Pixels {
        scaled(1000.0)
    }
    pub fn MEDIA_MAX_HEIGHT() -> Pixels {
        scaled(600.0)
    }
    /// The quote composer's card poster: a 16:9 crop two steps shorter than
    /// the timeline's media cap, so the card stays under the editor.
    pub fn QUOTE_MEDIA_HEIGHT() -> Pixels {
        scaled(200.0)
    }
    pub fn MEDIA_GAP() -> Pixels {
        scaled(2.0)
    }
    pub fn MODAL_SMALL() -> Pixels {
        scaled(400.0)
    }
    /// Max width of x-web's desktop image-description popover.
    pub fn ALT_POPOVER_WIDTH() -> Pixels {
        scaled(360.0)
    }
    /// Space from the ALT chip to the panel edge in x-web's popover placement.
    pub fn ALT_POPOVER_GAP() -> Pixels {
        scaled(10.0)
    }
    /// Viewport clearance in x-web's popover placement.
    pub fn ALT_POPOVER_MARGIN() -> Pixels {
        scaled(15.0)
    }
    pub fn MODAL() -> Pixels {
        scaled(600.0)
    }
    /// How far a deferred overlay's anchored origin sits inside the window's
    /// left edge: a dialog drawn at x inside the anchor lands at x + 10 in the
    /// client (measured with the advanced-search sheet at 1280 and 1600, both
    /// 10px right of its computed offset).
    pub fn OVERLAY_INSET() -> Pixels {
        scaled(10.0)
    }
    pub fn MODAL_LARGE() -> Pixels {
        scaled(880.0)
    }
    /// The keyboard-shortcut sheet's capped height; its rows scroll inside.
    pub fn SHORTCUTS_SHEET() -> Pixels {
        scaled(640.0)
    }
    /// Search pill height (x-web search box, web-ui.md S4.3).
    pub fn SEARCH() -> Pixels {
        scaled(44.0)
    }
    /// Search-results header pill: the live 2026 search page measures 44
    /// (y=8.5..52.5), with a 40px input box inside; the sidebar pill keeps
    /// the same 44px `SEARCH` box.
    pub fn SEARCH_PILL() -> Pixels {
        scaled(44.0)
    }
    /// One row of the search typeahead dropdown: x-web's 44px rows
    /// (measured from the Recent panel: icon tops 44px apart).
    pub fn SUGGEST_ROW() -> Pixels {
        scaled(44.0)
    }
    /// A suggested query or topic row: x-web draws it 64px tall around its
    /// 20px glyph, the same height as the account rows (a 480
    /// desktop-viewport probe lists every suggested row at 64).
    pub fn SUGGEST_TALL() -> Pixels {
        scaled(64.0)
    }
    /// The "Go to user…" prompt's card width (x-web's small dialog).
    pub fn GO_TO_USER() -> Pixels {
        scaled(320.0)
    }
    /// Large pill button height (52px, like the Post button).
    pub fn BUTTON_LARGE() -> Pixels {
        scaled(52.0)
    }
    /// Engagement pill hit target (34px circle, web-ui.md S4.1).
    pub fn ACTION_TARGET() -> Pixels {
        scaled(34.0)
    }
    /// The timeline action row's layout height: x-web hangs the 34px targets
    /// off a 20px row (measured from the live 2026 capture), so a post row is
    /// ~14px shorter than the sum of its hit targets.
    pub fn ACTION_ROW() -> Pixels {
        scaled(20.0)
    }
    /// Detail-page engagement pill (x-web grows the circle to 36px beside the
    /// 22.5px icons of a standalone post).
    pub fn ACTION_TARGET_LARGE() -> Pixels {
        scaled(36.0)
    }
    /// Timeline action bar: the four counted actions spread over 472px, with
    /// the bookmark/share pair in the remaining 84px (measured on x-web:
    /// icon origins 118px apart from the body's left edge).
    pub fn ACTION_GRID() -> Pixels {
        scaled(472.0)
    }
    /// Web action-bar max width (web-ui.md S3.2).
    pub fn ACTION_BAR_MAX() -> Pixels {
        scaled(425.0)
    }
    /// Detail-page action bar height.
    /// The focal post's action row: post.html's group carries `height:48px`
    /// with a 1px top border.
    pub fn ACTION_BAR_FOCAL() -> Pixels {
        scaled(48.0)
    }
    /// The "Relevant / View quotes" strip between the action bar and the
    /// composer: the reference page gives it 28px, which keeps the
    /// bar-plus-strip block at the same 76px total.
    pub fn SORT_ROW() -> Pixels {
        scaled(28.0)
    }
    /// Inline "Post your reply" composer under a detail post (x-web: 83px
    /// between dividers).
    pub fn REPLY_COMPOSER() -> Pixels {
        scaled(83.0)
    }
    /// Dialog composer text area's minimum height (x-web compose sheet).
    pub fn COMPOSE_BODY() -> Pixels {
        scaled(120.0)
    }
    /// The compose sheet's Post pill: x-web measures 70 wide for "Post" at
    /// 15/20 bold (quote-modal-a.png: 855..925).
    pub fn COMPOSE_POST() -> Pixels {
        scaled(70.0)
    }
    /// How far the compose editor's first line sits inside its 120px box:
    /// x-web's placeholder ink starts 8px below the body's top (compose.png:
    /// body 114, ink 122) where a flush box starts it at 2.
    pub fn COMPOSE_EDITOR_INSET() -> Pixels {
        scaled(9.0)
    }
    /// Composer media tray: a single attachment fills the editor column
    /// (x-web shows one wide tile for a lone photo or video).
    pub fn COMPOSE_MEDIA_SINGLE() -> Pixels {
        scaled(210.0)
    }
    /// Composer media tray: one tile when two sit side by side.
    pub fn COMPOSE_MEDIA_TILE() -> Pixels {
        scaled(140.0)
    }
    /// The composer tray's remove circle (x-web's 24px dark disc).
    pub fn COMPOSE_MEDIA_REMOVE() -> Pixels {
        scaled(24.0)
    }
    /// How far the remove circle sits inside a tile's corner.
    pub fn COMPOSE_MEDIA_REMOVE_INSET() -> Pixels {
        scaled(6.0)
    }
    /// The cross inside the remove circle.
    pub fn COMPOSE_MEDIA_REMOVE_GLYPH() -> Pixels {
        scaled(14.0)
    }
    /// The progress bar under an uploading tile.
    pub fn COMPOSE_MEDIA_PROGRESS() -> Pixels {
        scaled(3.0)
    }
    /// Character-progress ring beside the compose Post button.
    pub fn PROGRESS_RING() -> Pixels {
        scaled(26.0)
    }
    /// Poll footer: x-web pads its 20px text with 16px at both ends.
    pub fn POLL_REMOVE() -> Pixels {
        scaled(52.0)
    }
    /// Native poll selection flyout, enough to show two-digit choices.
    pub fn POLL_MENU_WIDTH() -> Pixels {
        scaled(100.0)
    }
    /// Bounds the minute selector to a scrollable menu.
    pub fn POLL_MENU_HEIGHT() -> Pixels {
        scaled(240.0)
    }
    /// The composer dropdown fits five account rows at desktop text scale.
    pub fn COMPOSE_SUGGESTIONS() -> Pixels {
        scaled(320.0)
    }
    /// The composer's emoji picker: x-web's 340x400 popover.
    pub fn EMOJI_PICKER() -> Pixels {
        scaled(340.0)
    }
    /// The picker's height, under its search field.
    pub fn EMOJI_PICKER_HEIGHT() -> Pixels {
        scaled(360.0)
    }
    /// The nine-column emoji grid's native hit target.
    pub fn EMOJI_CELL() -> Pixels {
        scaled(36.0)
    }
    /// Emoji picker footer with preview text and skin tone control.
    pub fn EMOJI_FOOTER() -> Pixels {
        scaled(44.0)
    }
    /// The 20px glyph in x-web's emoji grid.
    pub fn EMOJI_GLYPH() -> Pixels {
        scaled(20.0)
    }
    /// The schedule dialog's card width (x-web's 600px sheet, inset).
    pub fn SCHEDULE_CARD() -> Pixels {
        scaled(600.0)
    }
    /// The Unsent posts sheet.
    pub fn SCHEDULED_SHEET() -> Pixels {
        scaled(600.0)
    }
    /// A scheduled row's height in the Unsent posts list.
    pub fn SCHEDULED_ROW() -> Pixels {
        scaled(84.0)
    }
    /// The location search sheet's card.
    pub fn PLACE_SHEET() -> Pixels {
        scaled(600.0)
    }
    /// One place row in the location sheet.
    pub fn PLACE_ROW() -> Pixels {
        scaled(64.0)
    }
    pub fn COMPOSE_TOOL() -> Pixels {
        scaled(40.0)
    }
    /// Compose-sheet toolbar height under its divider (x-web: 56px).
    pub fn COMPOSE_TOOLBAR() -> Pixels {
        scaled(56.0)
    }
    /// Indent of the "X reposted" / "Pinned" line inside a row's pad
    /// (x-web puts the context glyph 24px in from the 16px row padding).
    pub fn CONTEXT_INDENT() -> Pixels {
        scaled(24.0)
    }
    /// Quote-card media crop cap (x-web renders a quoted attachment up to
    /// ~420px tall inside the card).
    pub fn QUOTE_MEDIA_MAX() -> Pixels {
        scaled(420.0)
    }
    /// The height cap of a two-photo quoted tile: x-web holds the tile to 4/3
    /// of its half-column width (1280 focal-quote probe: 356.4px for a 268px
    /// half), so a portrait tile narrows to its aspect instead of stretching.
    pub fn QUOTE_TILE_HEIGHT() -> Pixels {
        scaled(357.0)
    }
    /// Link-card image height cap (`summary_large_image`).
    pub fn CARD_IMAGE_MAX() -> Pixels {
        scaled(260.0)
    }
    /// `summary` card thumbnail (x-web's compact preview is 130px square).
    pub fn CARD_THUMB() -> Pixels {
        scaled(130.0)
    }
    /// One poll choice's bar (x-web's ballot rows are 32px tall).
    pub fn POLL_ROW() -> Pixels {
        scaled(32.0)
    }
    /// Centered video play affordance: x-web's timeline button is a 60px
    /// circle (the SVG's `circle r="30"`), 24px larger than the Android
    /// media viewer's, which is what a paused row shows.
    pub fn PLAY_BADGE() -> Pixels {
        scaled(60.0)
    }
    /// The play triangle inside the badge: x-web's glyph spans 21 of the 60
    /// viewBox units. The asset's triangle fills about 62% of its box, so a
    /// 34px render draws the same 21px triangle x-web does.
    pub fn PLAY_GLYPH() -> Pixels {
        scaled(34.0)
    }
    /// Trend row height in the discovery cards and the Explore "For You" list
    /// (62px pitch, measured on home.png's What's happening card and in the
    /// Explore DOM cells).
    pub fn TREND_ROW() -> Pixels {
        scaled(62.0)
    }
    /// A ranked trend row (the Explore Trending tab): 66px, the pitch the
    /// Explore DOM reports for those cells.
    pub fn TREND_ROW_RANKED() -> Pixels {
        scaled(66.0)
    }
    /// One sports score card in Explore's carousel: x-web's live card is 168
    /// wide and 120 tall with a 12px gutter and a 24px corner, inset 8px from
    /// the column (r29 DOM probe at 1280, Light and Dark).
    pub fn SCORE_CARD() -> Pixels {
        scaled(168.0)
    }
    pub fn SCORE_CARD_HEIGHT() -> Pixels {
        scaled(120.0)
    }
    pub fn SCORE_GAP() -> Pixels {
        scaled(12.0)
    }
    /// The score carousel's horizontal inset from the Explore column (x-web: 8px).
    pub fn SCORE_INSET() -> Pixels {
        scaled(8.0)
    }
    /// A score card's team flag: x-web draws it 21.3 wide and 16 tall.
    pub fn SCORE_LOGO() -> Pixels {
        scaled(21.3)
    }
    pub fn SCORE_LOGO_HEIGHT() -> Pixels {
        scaled(16.0)
    }
    /// Space above the card row: none — the live band puts its heading line
    /// and then the cards straight on (r29 DOM: heading 123..145, cards at
    /// 153.2), so it is the heading cell that ends at the cards.
    pub fn SCORE_PAD_TOP() -> Pixels {
        scaled(0.0)
    }
    /// Space between the card row and the module divider: the cards end at
    /// 273 and the divider's hairline sits at 286.
    pub fn SCORE_PAD_BOTTOM() -> Pixels {
        scaled(8.0)
    }
    /// The heading cell above the carousel, the same 48px section heading the
    /// news module uses.
    pub fn SCORE_HEADING() -> Pixels {
        scaled(48.0)
    }
    /// The narrowest Explore column that still shows the carousel. x-web keeps
    /// the band at every desktop width: its 480px desktop page (column 412)
    /// opens on the "Sports" heading with two and a half 168px cards clipped at
    /// the edge, exactly as the 1280 page does. Only the phone layout drops it
    /// (ref-mobile-*-light.png), and that is the shell's compact mode.
    pub fn SCORES_MIN_COLUMN() -> Pixels {
        scaled(400.0)
    }
    /// Loading ring diameter (x-web draws a 24px accent ring).
    pub fn SPINNER() -> Pixels {
        scaled(24.0)
    }
    /// Loading ring stroke: the accent circle minus twice this is the hole.
    pub fn SPINNER_RING() -> Pixels {
        scaled(2.5)
    }
    /// Inline composer avatar/text row height (matches the 40px avatar).
    pub fn COMPOSER_ROW() -> Pixels {
        scaled(40.0)
    }
    /// Inline composer tool row: 32px Post pill plus air (home.png).
    pub fn COMPOSER_TOOLS() -> Pixels {
        scaled(36.0)
    }
    /// Sidebar card header height for a card without a close target: the
    /// title's 24px line with x-web's 12px above and below (48, measured on the
    /// "What's happening" header).
    pub fn CARD_HEADER() -> Pixels {
        scaled(48.0)
    }
    /// The taller header x-web gives a dismissible card: 56 rows, which is
    /// what its 32px close target needs around the same 24px line
    /// (probe: "Today's News" header 306..362).
    pub fn CARD_HEADER_CLOSE() -> Pixels {
        scaled(56.0)
    }
    /// New-posts pill height: the live x-web button measures 28 (4px
    /// padding around a 20px line), centred under the header.
    pub fn NEW_POSTS_PILL() -> Pixels {
        scaled(28.0)
    }

    /// The Grok Bot mark's box on the promo card (56px in x-web's payload).
    pub fn PROMO_BOT() -> Pixels {
        scaled(56.0)
    }
    /// The mark's white disc: a 53.9 x 45.1 ellipse drawn in a 54px box, with
    /// the pupils layered on top in the same box (home.png).
    pub fn PROMO_BOT_DISC() -> Pixels {
        scaled(54.0)
    }
    /// The gift-box watermark bleeding off the promo card's top-right corner:
    /// x-web positions its own 156.8px box at (card right + 36, card top - 38)
    /// on the live promo (r23 DOM probe).
    pub fn PROMO_GIFT() -> Pixels {
        scaled(156.8)
    }
    /// How far the gift box hangs above the promo card's top edge.
    pub fn PROMO_GIFT_TOP() -> Pixels {
        scaled(38.0)
    }
    /// How far the gift box hangs past the promo card's right edge.
    pub fn PROMO_GIFT_RIGHT() -> Pixels {
        scaled(36.0)
    }
    /// Notification count bubble minimum size (x-web badge).
    pub fn BADGE_MIN() -> Pixels {
        scaled(18.0)
    }
    /// Thumbnail of the post a notification is about (64px square, x-web
    /// notification row).
    pub fn NOTIF_THUMB() -> Pixels {
        scaled(64.0)
    }
    /// Empty-state block width cap, centred in the column (400px, x-web
    /// `emptyState`).
    pub fn EMPTY_STATE_MAX() -> Pixels {
        scaled(400.0)
    }
    /// List row thumbnail (48px square, x-web `listCell`).
    pub fn LIST_THUMB() -> Pixels {
        scaled(48.0)
    }
    /// The List sheet's banner strip (96px tall, x-web's edit sheet).
    pub fn LIST_BANNER_SHEET() -> Pixels {
        scaled(96.0)
    }
    /// Community discovery row thumbnail (96px square, ref-comm-suggested).
    pub fn COMMUNITY_THUMB() -> Pixels {
        scaled(96.0)
    }
    /// Settings menu row height (48px, x-web's section rows).
    pub fn SETTINGS_ROW() -> Pixels {
        scaled(48.0)
    }
    /// Vertical padding of a detail row: x-web's 48px rows hold a 20px title
    /// and a 16px explanation with 6px above and below.
    pub fn SETTINGS_ROW_PAD() -> Pixels {
        scaled(6.0)
    }
    /// Space between detail rows: x-web's rows sit on a 72px pitch.
    pub fn SETTINGS_ROW_GAP() -> Pixels {
        scaled(24.0)
    }
    /// The pill switch's track (44x16, x-web's `/settings/push_notifications`
    /// header switch) and the 22px knob that overhangs it by 3px.
    pub fn SWITCH_WIDTH() -> Pixels {
        scaled(44.0)
    }
    pub fn SWITCH_HEIGHT() -> Pixels {
        scaled(16.0)
    }
    pub fn SWITCH_KNOB() -> Pixels {
        scaled(22.0)
    }
    pub fn SWITCH_TRACK_INSET() -> Pixels {
        scaled(3.0)
    }
    /// Settings menu pane width: the 390px menu x-web draws at 1280, less the
    /// 1px hairline it ends on (the split lands on x=578, settings.png), so a
    /// 389px cell plus its border.
    pub fn SETTINGS_MENU() -> Pixels {
        scaled(389.0)
    }
    /// The widest the settings menu gets: x.web keeps the detail pane at 600
    /// and lets the menu grow with the page, reaching 449 on the 1049px page a
    /// 1600px window gets (live read-only capture, r22), so the split tops out
    /// at 1050 together.
    pub fn SETTINGS_MENU_MAX() -> Pixels {
        scaled(449.0)
    }
    /// Grok's prompt box width (770px, measured from x-web grok.png).
    pub fn GROK_PROMPT() -> Pixels {
        scaled(770.0)
    }
    /// Notification kind column left of an aggregated row (40px, X Android
    /// notifications list).
    pub fn NOTIF_ICON() -> Pixels {
        scaled(40.0)
    }
    /// Minimum width of a tab in a scrollable tab bar.
    pub fn TAB_MIN() -> Pixels {
        scaled(80.0)
    }
    /// Explore news-story thumbnail (80px square, measured on explore.png: the
    /// "Today's News" row is 104px with 12px above and below it).
    pub fn NEWS_THUMB() -> Pixels {
        scaled(80.0)
    }
    /// The same thumbnail on x-web's narrow desktop CSS (below 500px): a 76px
    /// square, so the news row is 100 tall (the 480px desktop page's story
    /// pitch is 100, against 104 at 1280).
    pub fn NEWS_THUMB_NARROW() -> Pixels {
        scaled(76.0)
    }
    /// Explore news-story row minimum height (74px for a row without a
    /// thumbnail, x-web's cellInnerDiv offsets in explore-foryou.html).
    pub fn NEWS_ROW() -> Pixels {
        scaled(74.0)
    }
    /// User-cell vertical padding: x-web's account rows carry 15px above and
    /// below (a bio-less row is 40px avatar + 30 = 70px, a one-line-bio row 90).
    /// The 12px top/bottom inset of x-web's user cells (live 2026 capture).
    pub fn USER_PAD() -> Pixels {
        scaled(12.0)
    }
    /// The gap under a dense user cell's name line (4px: x-web's name span
    /// ends at 137 and the handle starts at 141.1).
    pub fn USER_NAME_GAP() -> Pixels {
        scaled(4.0)
    }
    /// The gap under a dense user cell's handle line (6px: 159.1 -> 165.1).
    pub fn USER_HANDLE_GAP() -> Pixels {
        scaled(6.0)
    }
    /// User-cell row minimum height: x-web draws a 70px row for an account
    /// without a bio (measured on a following list).
    /// x-web's compact user cell: 12 + name 20 + handle 20 + 12, minus a
    /// hairline (65px, live 2026 capture). A cell with a bio grows past it.
    pub fn USER_ROW() -> Pixels {
        scaled(65.0)
    }
    /// Explore search header height (60px; the pill is 44px with 8px above and
    /// below, x-web explore header).
    pub fn SEARCH_HEADER() -> Pixels {
        scaled(60.0)
    }
    /// Explore section gap: x-web inserts a 9px spacer cell with the 1px
    /// hairline through its middle between an Explore module and the list.
    pub fn SECTION_GAP() -> Pixels {
        scaled(9.0)
    }
    /// Explore tab bar's content box: x-web's strip is 46 rows *including* the
    /// hairline under it (the 4px underline flush on the last content row), so
    /// the content box is 45 and the hairline makes 46. The labels are not
    /// centred in that short box: x-web's tab boxes are 53px and overflow
    /// above the strip, which leaves the label's cap top 32px above the
    /// hairline (see `tabs::growing_tabs`).
    pub fn EXPLORE_TABS() -> Pixels {
        scaled(45.0)
    }
    /// The Calls page's header: x-web's calls.png puts the bar's hairline at
    /// 64 (the date row is 63 tall plus the line).
    pub fn CALLS_HEADER() -> Pixels {
        scaled(64.0)
    }
    /// The Calls page's empty-state badge: x-web's 48px circle behind the
    /// video glyph (calls.png: the circle spans 157..204).
    pub fn CALLS_EMPTY_BADGE() -> Pixels {
        scaled(48.0)
    }
    /// The Explore tab strip on x-web's phone layout: the strip sits directly
    /// under the shell's 53px top bar and its hairline lands at 105, so the
    /// strip is 52 rows (ref-mobile-*-light.png, 480x900 phone emulation).
    pub fn EXPLORE_TABS_MOBILE() -> Pixels {
        scaled(52.0)
    }
    /// The Explore page's pinned header: the search row, the tab strip and the
    /// hairline under it. x-web measures 106 at every width (explore.png,
    /// ref-explore-700/1280), which is x-web's 60px search row plus its 46px
    /// tab strip; a test pins the sum so the header cannot drift again.
    pub fn EXPLORE_HEADER() -> Pixels {
        SEARCH_HEADER() + EXPLORE_TABS() + HAIRLINE()
    }
    /// Trending tab hero card height (136px, x-web Explore trending banner).
    pub fn TRENDING_CARD() -> Pixels {
        scaled(136.0)
    }
    /// Hairline divider height.
    pub fn HAIRLINE() -> Pixels {
        scaled(1.0)
    }
    /// Grok's chip row height (36px chip + 12px padding, x-web Grok page).
    pub fn GROK_BAR() -> Pixels {
        scaled(60.0)
    }
    /// Grok voice-button waveform bar width (x-web assistant button).
    pub fn GROK_BAR_WIDTH() -> Pixels {
        scaled(2.0)
    }
    /// Grok's Usage chip glyph: four bars, left to right (x-web's page draws
    /// them from y=11/3/14/8.5 to the 21 baseline, grok.png).
    pub fn GROK_USAGE_BARS() -> [Pixels; 4] {
        [scaled(10.0), scaled(18.0), scaled(7.0), scaled(12.5)]
    }
    /// How far above the middle x-web's Grok landing content sits: its prompt
    /// card's ink starts 43px higher than a centred block (grok.png), so the
    /// body carries a bottom spacer of twice that.
    pub fn GROK_BODY_LIFT() -> Pixels {
        scaled(84.0)
    }
    /// An outlined pill chip (Grok's History/Usage/Private): 36px of content
    /// plus its 1px border, which is how x-web renders it (grok.png).
    pub fn CHIP() -> Pixels {
        scaled(38.0)
    }

    /// The Premium sheet's card: x-web draws it 1248px wide in a 1280 window
    /// (16px side margins), premium.png. The scrim's 24px vertical padding
    /// gives it the reference's height less xrs's own titlebar.
    pub fn PREMIUM_SHEET() -> Pixels {
        scaled(1248.0)
    }
    /// One plan card in the sheet's row (330px: x-web's
    /// --x-commerce-plan-row-card, dom/premium.html).
    pub fn PREMIUM_CARD() -> Pixels {
        scaled(330.0)
    }
    /// The gutter between plan cards (x-web's gap-3, 12px; premium.png).
    pub fn PREMIUM_GAP() -> Pixels {
        scaled(12.0)
    }
    /// The plan row's left inset inside the sheet (22px, premium.png: the
    /// row's own 12px bleed plus the modal's padding).
    pub fn PREMIUM_ROW_PAD() -> Pixels {
        scaled(22.0)
    }
    /// The distance from the sheet's top edge to the promo title's line box in
    /// x-web's dialog (premium.png measures the title's ink 61px down from the
    /// sheet's top, 7px into its 36px line).
    pub fn PREMIUM_HEAD_PAD() -> Pixels {
        scaled(54.0)
    }
    /// The sheet width at which the plans become a scrolling row; below it they
    /// stack (x-web's plan grid switches at 586px, dom/premium.html).
    pub fn PREMIUM_ROW_MIN() -> Pixels {
        scaled(586.0)
    }
    /// The name-and-price block every card reserves so the CTAs share a line
    /// (x-web aligns them with a subgrid; premium.png's buttons sit at one y,
    /// 161px below the card's top edge).
    pub fn PLAN_HEAD() -> Pixels {
        scaled(125.0)
    }
    /// Grok voice-button waveform bar heights, left to right.
    pub fn GROK_WAVEFORM() -> [Pixels; 5] {
        [
            scaled(5.0),
            scaled(11.0),
            scaled(15.0),
            scaled(9.0),
            scaled(4.0),
        ]
    }
    /// Grok waveform bar gap.
    pub fn GROK_BAR_GAP() -> Pixels {
        scaled(2.0)
    }
    /// Conversation-thread connector line width (x-web detail page thread rail).
    pub fn THREAD_LINE() -> Pixels {
        scaled(2.0)
    }
    /// Unzoomed titlebar height in logical pixels.
    pub(crate) const TITLEBAR_DIP: i32 = 32;
    /// Unzoomed caption button width in logical pixels.
    pub(crate) const CAPTION_BUTTON_DIP: i32 = 46;
    /// Client-side titlebar height (Windows 11 caption height is 32px).
    pub fn TITLEBAR() -> Pixels {
        scaled(TITLEBAR_DIP as f32)
    }
    /// Caption button width (Windows 11 minimize/maximize/close are 46px wide).
    pub fn CAPTION_BUTTON() -> Pixels {
        scaled(CAPTION_BUTTON_DIP as f32)
    }
    /// Floating Grok/Chat drawer button in the bottom-right corner
    /// (52px circles, home.png).
    pub fn DRAWER_BUTTON() -> Pixels {
        scaled(52.0)
    }
    /// Direct-message attachment preview cap; x-web keeps a DM thumbnail
    /// inside its ~260px chat bubble.
    pub fn DM_MEDIA_MAX() -> Pixels {
        scaled(260.0)
    }
    /// Post overflow menu width (x-web row dropdown is ~220px wide).
    pub fn MENU_MIN() -> Pixels {
        scaled(220.0)
    }
    /// The search header's overflow menu: x-web's two-row dropdown measures
    /// 187.2 wide (fresh probe at 1280: 682.3..869.5, its items 44 tall and
    /// 12/16 padded).
    /// x-web's clear cross in a focused search pill: a 20px filled circle.
    pub fn SEARCH_CLEAR() -> Pixels {
        scaled(20.0)
    }
    pub fn SEARCH_MENU() -> Pixels {
        scaled(187.0)
    }
    /// Post overflow menu row height (x-web dropdown item, ~44px).
    pub fn MENU_ITEM() -> Pixels {
        scaled(44.0)
    }
    /// The rail's More menu: x-web's 318px panel with 56px rows, a 24px
    /// glyph box and a 24px glyph-to-label gap (live 1280 probe). It is
    /// wider and taller than the post overflow menu above.
    pub fn MORE_MENU_WIDTH() -> Pixels {
        scaled(318.0)
    }
    pub fn MORE_MENU_ITEM() -> Pixels {
        scaled(56.0)
    }
    pub fn MORE_MENU_ICON() -> Pixels {
        scaled(24.0)
    }
    pub fn MORE_MENU_GAP() -> Pixels {
        scaled(24.0)
    }
    /// The account switcher's panel: x-web's 300px menu with 12px above and
    /// below its 44px rows (live 1280 probe). Its rows carry no glyph, unlike
    /// the More menu's.
    pub fn ACCOUNT_MENU_WIDTH() -> Pixels {
        scaled(300.0)
    }
    /// Edit profile sheet height cap (x-web centers a 650px tall modal).
    pub fn EDIT_SHEET() -> Pixels {
        scaled(650.0)
    }
    /// Edit profile banner: the 600x200 profile banner over the column width.
    pub fn EDIT_BANNER() -> Pixels {
        scaled(200.0)
    }
    /// The protected account's notice card: x-web centres a 400px block in the
    /// 600px column (margins 99 either side at 1280).
    pub fn PROTECTED_NOTICE() -> Pixels {
        scaled(400.0)
    }
    /// The "Professional Categories" card: x-web's 600x228 centred sheet.
    pub fn CATEGORY_CARD() -> Pixels {
        scaled(600.0)
    }
    /// Its inner content column (400px, 100px side padding).
    pub fn CATEGORY_BODY() -> Pixels {
        scaled(400.0)
    }
    /// Its "Got it" pill (400x52).
    pub fn CATEGORY_BUTTON() -> Pixels {
        scaled(52.0)
    }
    /// Edit profile text field height for a single line. x-web's box spans 58
    /// rows on edit-profile.png (its top border at 465 and bottom at 522, both
    /// one row thick), so the border-box is 58 and not the 57 a content-height
    /// reading gives.
    pub fn FIELD() -> Pixels {
        scaled(58.0)
    }
    /// Edit profile text field height for the bio textarea (98 rows on
    /// edit-profile.png: 551..648, same one-row borders as `FIELD`).
    pub fn FIELD_BIO() -> Pixels {
        scaled(98.0)
    }
    /// Edit profile banner and avatar image control (32px circle).
    pub fn IMAGE_CONTROL() -> Pixels {
        scaled(32.0)
    }
}

/// Elevation shadows (x-web dropdown menu shadow:
/// `0 0 15px rgba(101,119,134,.2)` plus `0 0 3px 1px rgba(101,119,134,.15)`).
pub mod shadow {
    use super::{Pixels, Rgba, hex_rgba, scaled};

    /// Blur radius of the menu's soft outer shadow.
    pub fn MENU_BLUR() -> Pixels {
        scaled(15.0)
    }
    /// Blur radius of the menu's tight contact shadow.
    pub fn MENU_CONTACT_BLUR() -> Pixels {
        scaled(3.0)
    }
    /// Spread of the tight contact shadow.
    pub fn MENU_CONTACT_SPREAD() -> Pixels {
        scaled(1.0)
    }
    /// Colour of both menu shadows (101, 119, 134 at 20% alpha).
    pub const MENU_COLOR: Rgba = hex_rgba(0x65778633);
    /// The two-layer card shadow x-web puts on a score card: black at 10%,
    /// 4 down over a 6px blur with -1 spread, then 2 down over 4 with -2.
    pub const CARD_SHADOW_COLOR: Rgba = hex_rgba(0x0000001a);
    pub fn CARD_SHADOW_OFFSET() -> Pixels {
        scaled(4.0)
    }
    pub fn CARD_SHADOW_BLUR() -> Pixels {
        scaled(6.0)
    }
    pub fn CARD_SHADOW_SPREAD() -> Pixels {
        scaled(-1.0)
    }
    pub fn CARD_SHADOW_CONTACT_OFFSET() -> Pixels {
        scaled(2.0)
    }
    pub fn CARD_SHADOW_CONTACT_BLUR() -> Pixels {
        scaled(4.0)
    }
    pub fn CARD_SHADOW_CONTACT_SPREAD() -> Pixels {
        scaled(-2.0)
    }
    /// The light menu's contact shadow (101, 119, 134 at 15%, no spread).
    pub const MENU_SOFT_COLOR: Rgba = hex_rgba(0x65778626);
    /// Lights-out's menu shadow: black at 50% over a 12px blur, 4px down.
    pub const MENU_DARK_COLOR: Rgba = hex_rgba(0x00000080);
    /// Its contact layer: black at 35%, no offset.
    pub const MENU_DARK_SOFT_COLOR: Rgba = hex_rgba(0x00000059);
    pub fn MENU_DARK_OFFSET() -> Pixels {
        scaled(4.0)
    }
    pub fn MENU_DARK_BLUR() -> Pixels {
        scaled(12.0)
    }
    pub fn MENU_DARK_CONTACT_BLUR() -> Pixels {
        scaled(2.0)
    }
    /// Both shadows are centred, with no offset.
    pub fn MENU_OFFSET() -> Pixels {
        scaled(0.0)
    }
    /// Focus-visible ring: 2px, no blur, no offset, in the caller's colour
    /// (see `ring_color`). x-web's rail pills and Post button carry exactly
    /// that, hugging the control's own radius.
    pub fn RING_SPREAD() -> Pixels {
        scaled(2.0)
    }
    pub fn RING_BLUR() -> Pixels {
        scaled(0.0)
    }

    /// The ring as a box shadow, so it never shifts the element's layout.
    pub fn focus_ring(color: Rgba) -> Vec<gpui::BoxShadow> {
        vec![ring_shadow(color, false)]
    }

    /// The tab strip's ring: the same width and colour, drawn inside the
    /// control instead of outside it, and square because the shadow follows
    /// the element's own corners. x-web's focused Home tab paints exactly
    /// this (`box-shadow: rgb(135,138,140) 0 0 0 2px inset`) over the label
    /// and its underline.
    pub fn inset_focus_ring(color: Rgba) -> Vec<gpui::BoxShadow> {
        vec![ring_shadow(color, true)]
    }

    /// The one 2px, unblurred, centred shadow that both rings are.
    fn ring_shadow(color: Rgba, inset: bool) -> gpui::BoxShadow {
        let shadow = gpui::BoxShadow::new(MENU_OFFSET(), MENU_OFFSET(), color.into())
            .blur_radius(RING_BLUR())
            .spread_radius(RING_SPREAD());
        if inset { shadow.inset() } else { shadow }
    }

    /// The new-posts pill's shadow (live x-web: 0 0 8px at 20% and
    /// 0 1px 3px 1px at 25% of #657786).
    pub fn NEW_POSTS_CONTACT_COLOR() -> Rgba {
        hex_rgba(0x65778640)
    }
    pub fn NEW_POSTS_BLUR() -> Pixels {
        scaled(8.0)
    }
    pub fn NEW_POSTS_OFFSET() -> Pixels {
        scaled(1.0)
    }
    pub fn new_posts() -> Vec<gpui::BoxShadow> {
        vec![
            gpui::BoxShadow::new(MENU_OFFSET(), MENU_OFFSET(), MENU_COLOR.into())
                .blur_radius(NEW_POSTS_BLUR()),
            gpui::BoxShadow::new(
                MENU_OFFSET(),
                NEW_POSTS_OFFSET(),
                NEW_POSTS_CONTACT_COLOR().into(),
            )
            .blur_radius(MENU_CONTACT_BLUR())
            .spread_radius(MENU_CONTACT_SPREAD()),
        ]
    }

    /// The compose FAB's shadow, x-web's 480 mobile compose button: a soft
    /// ambient layer and a tighter contact one (r81 live probe: Light carries
    /// `rgba(101,119,134,0.2) 0 0 8px 0, rgba(101,119,134,0.25) 0 1px 3px 1px`).
    pub const FAB_SHADOW_LIGHT: Rgba = hex_rgba(0x65778633);
    pub const FAB_CONTACT_LIGHT: Rgba = hex_rgba(0x65778640);
    /// The dark themes draw the same two layers in rgb(217,217,217) — a soft
    /// grey glow over the black page — with a 5px ambient blur and 4px contact.
    pub const FAB_SHADOW_DARK: Rgba = hex_rgba(0xd9d9d933);
    pub const FAB_CONTACT_DARK: Rgba = hex_rgba(0xd9d9d940);
    pub fn FAB_SHADOW_OFFSET() -> Pixels {
        scaled(0.0)
    }
    // gpui's blur radius is the Gaussian's sigma, half the CSS blur radius
    // (Raph Levien's blurred rounded rect), so x-web's 8px/3px Light blurs are
    // 4 and 1.5 here, and its 5px/4px Dark ones 2.5 and 2.
    pub fn FAB_SHADOW_BLUR() -> Pixels {
        scaled(4.0)
    }
    pub fn FAB_SHADOW_BLUR_DARK() -> Pixels {
        scaled(2.5)
    }
    pub fn FAB_CONTACT_OFFSET() -> Pixels {
        scaled(1.0)
    }
    pub fn FAB_CONTACT_BLUR() -> Pixels {
        scaled(1.5)
    }
    pub fn FAB_CONTACT_BLUR_DARK() -> Pixels {
        scaled(2.0)
    }
    pub fn FAB_CONTACT_SPREAD() -> Pixels {
        scaled(1.0)
    }

    /// The FAB's two box shadows, picking x-web's light or dark colours.
    pub fn fab(dark: bool) -> Vec<gpui::BoxShadow> {
        let (ambient, contact, blur, contact_blur) = if dark {
            (
                FAB_SHADOW_DARK,
                FAB_CONTACT_DARK,
                FAB_SHADOW_BLUR_DARK(),
                FAB_CONTACT_BLUR_DARK(),
            )
        } else {
            (
                FAB_SHADOW_LIGHT,
                FAB_CONTACT_LIGHT,
                FAB_SHADOW_BLUR(),
                FAB_CONTACT_BLUR(),
            )
        };
        vec![
            gpui::BoxShadow::new(FAB_SHADOW_OFFSET(), FAB_SHADOW_OFFSET(), ambient.into())
                .blur_radius(blur),
            gpui::BoxShadow::new(FAB_SHADOW_OFFSET(), FAB_CONTACT_OFFSET(), contact.into())
                .blur_radius(contact_blur)
                .spread_radius(FAB_CONTACT_SPREAD()),
        ]
    }

    /// The two-layer dropdown shadow x-web puts under menus and floating cards.
    pub fn menu() -> Vec<gpui::BoxShadow> {
        let color = MENU_COLOR.into();
        vec![
            gpui::BoxShadow::new(MENU_OFFSET(), MENU_OFFSET(), color).blur_radius(MENU_BLUR()),
            gpui::BoxShadow::new(MENU_OFFSET(), MENU_OFFSET(), color)
                .blur_radius(MENU_CONTACT_BLUR())
                .spread_radius(MENU_CONTACT_SPREAD()),
        ]
    }
}

/// Avatar diameters.
pub mod avatar {
    use super::{Pixels, scaled};

    /// The Edit profile page's avatar on the phone layout (64px, measured on
    /// x.com's 412px Edit profile page).
    pub fn EDIT_PHONE() -> Pixels {
        scaled(64.0)
    }

    /// The hover card's mutual-follows face (20px, measured on the 1280
    /// hover card: the small circle before "Followed by ...").
    pub fn CARD_MUTUAL() -> Pixels {
        scaled(20.0)
    }

    /// The "Followed by ..." facepile's faces (16px, measured from other.png).
    pub fn XXS() -> Pixels {
        scaled(16.0)
    }
    pub fn XS() -> Pixels {
        scaled(24.0)
    }
    /// List owner avatar in a list search row (16px, measured from
    /// x.com/search?f=list).
    pub fn TINY() -> Pixels {
        scaled(16.0)
    }
    pub fn SM() -> Pixels {
        scaled(32.0)
    }
    pub fn MD() -> Pixels {
        scaled(40.0)
    }
    pub fn LG() -> Pixels {
        scaled(48.0)
    }
    /// Profile-page avatar: 133px on x-web (measured from profile.png), with a
    /// 4px page-coloured ring drawn around it.
    /// The profile header's avatar. x-web's DOM draws it 142x142 at 988, 1100
    /// and 1280 alike (its column stays 600 wide), so the old 133 left it 9px
    /// small against every live capture.
    pub fn PROFILE() -> Pixels {
        scaled(142.0)
    }
    /// The same avatar once the profile column drops under 586px
    /// (profile-narrow.png draws a 96px one at a 412px column).
    pub fn PROFILE_COMPACT() -> Pixels {
        scaled(96.0)
    }
    pub fn PROFILE_LARGE() -> Pixels {
        scaled(244.0)
    }
    /// Edit profile modal avatar, smaller than the profile page's 132px
    /// (x-web's edit sheet draws a 112px avatar over the banner).
    pub fn EDIT() -> Pixels {
        scaled(112.0)
    }
    /// Quote-card avatar: 24px, 12px in from the card's border (x-web's
    /// quoted-post header on the post page and the Post activity list).
    pub fn QUOTE() -> Pixels {
        scaled(24.0)
    }
    /// One face of a news row's facepile: x-web draws a 22px circle inside a
    /// 2px page-coloured ring, so the box is 26 (r20 probe: the wrapper is
    /// 22x22 at a 12px step and the ring shows where the next one overlaps).
    pub fn FACE() -> Pixels {
        scaled(26.0)
    }
    /// The discovery column's news faces: x-web's sidebar row draws 24px boxes
    /// (the sidebar probe measures a 24-high meta row with 24x24 wrappers) at
    /// the same 12px step.
    pub fn SIDEBAR_FACE() -> Pixels {
        scaled(24.0)
    }
    /// Placeholder glyph scale relative to the avatar diameter (X default avatar).
    pub const PLACEHOLDER_RATIO: f32 = 0.6;
}

/// Icon sizes.
pub mod icon {
    use super::{Pixels, scaled};

    /// The globe glyph drawn at 19px so its 20-unit circle lands on a 16px
    /// slot (the shared asset's circle spans 20 of 24 viewBox units).
    pub fn GLOBE_OPTICAL() -> Pixels {
        scaled(19.0)
    }

    /// Verified badge (18.75px, x-web header badge).
    pub fn BADGE() -> Pixels {
        scaled(18.75)
    }
    /// The relevance chip's glyph: x-web's "No"/"Yes" pills draw their cross
    /// and check at 17.5px (DOM at 1280: the svg box is 754..771.5).
    pub fn FEEDBACK_CHIP() -> Pixels {
        scaled(17.5)
    }
    /// Affiliate badge image after the check (14px rounded square, x-web).
    pub fn AFFILIATE() -> Pixels {
        scaled(14.0)
    }
    /// Timeline engagement glyph (20px on x-web's timeline rows).
    pub fn ACTION() -> Pixels {
        scaled(20.0)
    }
    /// Standalone-post engagement glyph (22.5px on x-web's detail page).
    pub fn ACTION_LARGE() -> Pixels {
        scaled(22.5)
    }
    pub fn SM() -> Pixels {
        scaled(20.0)
    }
    /// The cross inside x-web's 20px clear-search circle.
    pub fn CLEAR_GLYPH() -> Pixels {
        scaled(12.0)
    }
    /// A dropdown menu row's leading glyph (x-web's trend menu draws 18.8).
    pub fn MENU() -> Pixels {
        scaled(18.8)
    }
    pub fn NAV() -> Pixels {
        scaled(26.25)
    }
    /// X logo in the rail (32px box; its glyph is 26px, home.png).
    pub fn LOGO() -> Pixels {
        scaled(32.0)
    }
    /// Social-context glyphs ("X reposted", pinned; 16px, web-ui.md S2.3).
    pub fn CONTEXT() -> Pixels {
        scaled(16.0)
    }
    /// The profile header's meta glyphs (briefcase, pin, link, balloon,
    /// calendar). x-web draws them 18px: on profile-other-live.png the
    /// briefcase's ink is 15x14 and the calendar's 14x14, which an 18px box of
    /// a 24-unit glyph gives; a 16px box came out 3px small.
    pub fn META() -> Pixels {
        scaled(18.0)
    }
    /// Grok button glyph in a post header (18px on x-web).
    pub fn TOOL() -> Pixels {
        scaled(18.0)
    }
    /// Search-field magnifier (18px, web-ui.md S4.3).
    pub fn SEARCH() -> Pixels {
        scaled(18.0)
    }
    /// Compose FAB glyph (24dp Android fab icon).
    pub fn FAB() -> Pixels {
        scaled(24.0)
    }
    /// Bottom-nav glyphs: the mobile bar draws the same 26.25px box as the
    /// desktop rail (the 480 capture's house/search/Grok ink is 22-23 wide;
    /// a 24px box came out 20).
    pub fn NAV_COMPACT() -> Pixels {
        scaled(26.25)
    }
    /// Check inside a search filter radio (12px, measured from search.png).
    pub fn RADIO() -> Pixels {
        scaled(12.0)
    }
    /// Notification kind glyph inside the 40px column. x-web's own icon is a
    /// 30px SVG whose ink is 24 wide, right-aligned in the column (live r24:
    /// ink 313..336); this asset's box draws 24px of ink at 28, which puts the
    /// heart's left edge on 314 and its right on 338.
    pub fn NOTIFICATION() -> Pixels {
        scaled(28.0)
    }
    /// Video player control glyph (pause, mute; 16px).
    pub fn CONTROL() -> Pixels {
        scaled(16.0)
    }
    /// Caption-button glyph (10px, Windows 11 titlebar).
    pub fn CAPTION() -> Pixels {
        scaled(10.0)
    }
}

/// Media aspect ratios (x-web `--aspect-*`, web-ui.md S3.5).
pub mod ratio {
    /// Profile banners are 3:1 (600x200 at the full column, profile.png).
    pub const BANNER: f32 = 3.0;
    /// Community banners are 5:2: x-web serves 1500x600 and draws a 598x239
    /// band at the 600px column (ref-community.png).
    pub const COMMUNITY_BANNER: f32 = 2.5;
    /// Single media default: 16:9 (`--aspect-video`).
    pub const WIDE: f32 = 16.0 / 9.0;
    /// Two-image grid cell crop (~7:8).
    pub const TWO_GRID: f32 = 7.0 / 8.0;
    /// Three-image grid: the big cell is ~1:1, so the grid is 3:2 overall.
    pub const THREE_GRID: f32 = 1.0;
    /// Four-image grid cells are square.
    pub const SQUARE: f32 = 1.0;
    /// `summary_large_image` link-card image.
    pub const CARD_IMAGE: f32 = 2.0;
    /// A post-page carousel slide: x-web's 1280 slide is 450.8 wide inside the
    /// 566px content column (79.65%) at a 382.9 height (width/height 1.177).
    pub const CAROUSEL_SLIDE_WIDTH: f32 = 0.7965;
    pub const CAROUSEL_SLIDE: f32 = 1.177;
}

/// Colours that do not depend on the theme (`Pal` covers the rest).
pub mod color {
    use super::{Rgba, hex_rgba};

    /// Text on accent fills (`--x-fg-on-brand`, web-ui.md S1.3).
    pub const ON_ACCENT: Rgba = hex_rgba(0xffffffff);
    /// The ring around the post the keyboard selected on a timeline: x-web
    /// paints the focused article with `box-shadow: rgb(142, 205, 248) 0 0 0
    /// 2px inset`, the same light blue in every theme (live 1280 j/k probe,
    /// and the light sheet's `.r-1teesnx` rule).
    pub const SELECTION_RING: Rgba = hex_rgba(0x8ecdf8ff);
    /// x-web's destructive red, the label and glyph of an emphasized menu row
    /// ("Delete") in every theme.
    pub const DANGER: Rgba = hex_rgba(0xf4212eff);
    /// The composer counter's warning colour: the served bundle's palette
    /// carries `yellow500: "#FFD400"` (r34), the yellow X shows once the draft
    /// is within 20 characters of the limit.
    pub const WARN: Rgba = hex_rgba(0xffd400ff);
    /// The regular account's verified badge (x-web's #1d9bf0).
    pub const VERIFIED_BLUE: Rgba = hex_rgba(0x1d9bf0ff);
    /// The business badge's gold, from the served Android vector
    /// (`ic_vector_verified_gold`, #d18800).
    pub const VERIFIED_GOLD: Rgba = hex_rgba(0xd18800ff);
    /// Government/affiliate verified grey (web-ui.md S1.7, approx).
    pub const VERIFIED_GOVERNMENT: Rgba = hex_rgba(0x838d97ff);
    /// ALT/GIF/duration chip background (75% black, Android media badges).
    pub const CHIP_BG: Rgba = hex_rgba(0x000000bf);
    /// Video play button: x-web paints #333333 at 60% opacity, not black.
    pub const PLAY_BADGE_BG: Rgba = hex_rgba(0x33333399);
    /// Chromium's Fluent page scrollbar, the one a headed Windows window draws:
    /// a #2C2C2C track with a #9F9F9F thumb in dark (read off a live 1280
    /// capture, `sb-top.png`) and #FCFCFC / #8B8B8B in light (a headed 492px
    /// window, `r43-xweb-492-light.png`).
    ///
    /// The values are Chromium's own, not sampled: `fluent_ui_color_mixer.cc`
    /// sets the scrollbar corner (its track) to 0xFCFCFC / 0x2C2C2C and the
    /// arrow foreground to 0x8B8B8B / 0x9F9F9F, and
    /// `CompleteFluentScrollbarColorsDefinition` maps the thumb onto that
    /// foreground and its hovered/held states onto the arrow's pressed
    /// foreground — so the thumb only ever moves once, from the rest pair to
    /// the hovered pair, and held is the same fill as hovered.
    pub const SCROLLBAR_TRACK_DARK: Rgba = hex_rgba(0x2c2c2cff);
    pub const SCROLLBAR_THUMB_DARK: Rgba = hex_rgba(0x9f9f9fff);
    pub const SCROLLBAR_TRACK_LIGHT: Rgba = hex_rgba(0xfcfcfcff);
    pub const SCROLLBAR_THUMB_LIGHT: Rgba = hex_rgba(0x8b8b8bff);
    /// The thumb's hovered and held fills: Chromium's arrow pressed foreground,
    /// 0xD1D1D1 in dark and 0x636363 in light, for both states.
    pub const SCROLLBAR_THUMB_HOVER_DARK: Rgba = hex_rgba(0xd1d1d1ff);
    pub const SCROLLBAR_THUMB_ACTIVE_DARK: Rgba = hex_rgba(0xd1d1d1ff);
    pub const SCROLLBAR_THUMB_HOVER_LIGHT: Rgba = hex_rgba(0x636363ff);
    pub const SCROLLBAR_THUMB_ACTIVE_LIGHT: Rgba = hex_rgba(0x636363ff);
    /// Media viewer backdrop (90% black scrim, x-web viewer overlay).
    pub const VIEWER_BACKDROP: Rgba = hex_rgba(0x000000e6);
    /// Dialog scrim over the page (60% black, web-ui.md S3.6).
    pub const SCRIM: Rgba = hex_rgba(0x00000099);
    /// Dialog scrim on the dark theme: x-web mixes the blue-grey (91, 112, 131)
    /// at 40%, because a black scrim would vanish on a black page.
    pub const SCRIM_DARK: Rgba = hex_rgba(0x5b708366);
    /// The lightbox's photo stage: opaque black behind the photo, so the page
    /// underneath never shows through (x-web photo view, 1280 capture).
    pub const VIEWER_STAGE: Rgba = hex_rgba(0x000000ff);
    /// Media viewer chrome circles (dark button, x-web viewer controls).
    pub const VIEWER_CONTROL: Rgba = hex_rgba(0x1f1f1fff);
    /// x-web's lightbox close and side arrows: black at 75% behind a white
    /// glyph, in 36px circles.
    pub const VIEWER_CONTROL_SOFT: Rgba = hex_rgba(0x000000bf);
    /// Windows 11's close-button hover fill (`WinUI`'s
    /// `CloseButtonBackgroundPointerOver`, `#C42B1C`), with a white glyph.
    pub const CAPTION_CLOSE_HOVER: Rgba = hex_rgba(0xc42b1cff);
    /// Windows 11's close-button pressed fill (`#8B1B12`), a step darker.
    pub const CAPTION_CLOSE_PRESSED: Rgba = hex_rgba(0x8b1b12ff);
    /// Video player surface behind letterboxed frames. Stays dark in both
    /// themes, like the rest of the player chrome.
    pub const VIDEO_SURFACE: Rgba = hex_rgba(0x262626ff);
    /// Always-dark marketing surface: x-web's promo card is pure black in both
    /// themes (the live aside measures rgb(0,0,0); #0F1419 made ours lighter
    /// than the black page in dark), with a 20%-white hairline around it.
    pub const PROMO_BG: Rgba = hex_rgba(0x000000ff);
    /// Promo card title and close glyph (white in both themes).
    pub const PROMO_FG: Rgba = hex_rgba(0xffffffff);
    /// Promo card body copy (80% white over the promo surface).
    pub const PROMO_MUTED: Rgba = hex_rgba(0xffffffcc);
    /// Promo call-to-action pill fill (light pill on the dark card).
    pub const PROMO_CTA: Rgba = hex_rgba(0xeff3f4ff);
    /// The near-black label x-web draws on the light grey secondary pill
    /// (#0f1419), in every theme.
    pub const BUTTON_ON_LIGHT: Rgba = hex_rgba(0x0f1419ff);
    /// The composer tray's remove disc: black at 70%, x-web's dark circle on
    /// a media tile.
    pub const MEDIA_DISC: Rgba = hex_rgba(0x0000_00b3);
    /// The remove disc under the pointer: black at 85%.
    pub const MEDIA_DISC_HOVER: Rgba = hex_rgba(0x0000_00d9);
}

/// Build an `Rgba` from 0xRRGGBBAA in constants (`rgba` is not const).
pub(crate) const fn hex_rgba(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 24) & 0xff) as f32 / 255.0,
        g: ((hex >> 16) & 0xff) as f32 / 255.0,
        b: ((hex >> 8) & 0xff) as f32 / 255.0,
        a: (hex & 0xff) as f32 / 255.0,
    }
}

/// Alpha fractions for tints derived from `Pal` colours.
pub mod alpha {
    /// A resting fill lighter than the wash: the Premium sheet's plan button,
    /// x-web's bg-fg-alpha-05 (5% of the foreground).
    pub const FAINT: f32 = 0.05;
    /// Engagement pill wash: 10% of the action colour (web-ui.md S1.5).
    pub const WASH: f32 = 0.10;
    /// Engagement pill while held: 20% of the action colour (x-web deepens
    /// the wash on press).
    pub const PRESSED_WASH: f32 = 0.20;
    /// Row wash while held: 7% of the foreground. A live probe of the People
    /// rows in Light at 1280 and 1100 reads `rgba(0, 0, 0, 0.03)` under the
    /// pointer and `rgba(0, 0, 0, 0.07)` while held, so the held step is 7%,
    /// not the 12% the old note guessed.
    pub const PRESSED: f32 = 0.07;
    /// An unread row's wash: x-web's `--x-brand-subtle` mixes the brand blue
    /// into the page. The light sheet served with the logged-in page carries
    /// exactly one accent wash, `.r-1w2mbsr{background-color:rgba(29,155,240,
    /// 0.12)}` (a captured x-web reference), so light is 12%; the
    /// dark and dim sheets carry their own 14% step of the same token.
    pub const BRAND_SUBTLE_LIGHT: f32 = 0.12;
    pub const BRAND_SUBTLE_DARK: f32 = 0.14;
    /// Light-theme translucent header background: 85% (web-ui.md S4.8).
    pub const TRANSLUCENT_LIGHT: f32 = 0.85;
    /// Dark-theme translucent header background: 85% rather than the web's
    /// 65%. x-web pairs the 65% fill with a 12px backdrop blur, which GPUI has
    /// no equivalent for; at 65% the unblurred bar leaves the scrolled post
    /// text and timestamps legible through it (r12-scroll-65.png), while 85%
    /// dims them to a hint and reads like the blurred bar does
    /// (r12-scroll-85.png against home.png's sticky header).
    pub const TRANSLUCENT_DARK: f32 = 0.85;
    /// Wash under the inline video's control bar, so the white controls read
    /// over any frame (x-web's gradient bottoms out near 60% black).
    pub const VIDEO_BAR: f32 = 0.6;
    /// The unfilled part of a video progress track: a third of the white.
    pub const VIDEO_TRACK: f32 = 0.35;
    /// Poll bar of the leading choice: 20% of the accent.
    pub const POLL_LEADER: f32 = 0.20;
    /// Poll bar of the other choices: 8% of the foreground.
    pub const POLL_OTHER: f32 = 0.08;
    /// Outlined pill border in dark themes: 33% of the foreground, x-web's
    /// #536471 on black (the Following pill on /<handle>/following).
    pub const OUTLINE_DARK: f32 = 0.33;
    /// Outlined pill border in light themes: 19% of the foreground, x-web's
    /// #CFD9DE on white.
    pub const OUTLINE_LIGHT: f32 = 0.19;
    /// The focus ring: the foreground at half strength, which is x-web's ring
    /// on the rail, the Post pill and the account cell. The served light sheet
    /// pins it as `.r-9235bf{box-shadow:rgb(135,138,140) 0 0 0 2px}`, exactly
    /// #0f1419 at 50% over the white page (CDP probe, Nov 2026).
    pub const RING: f32 = 0.50;
    /// Media edge border: 4% (`--x-border-media`, web-ui.md S1.3).
    pub const MEDIA_BORDER: f32 = 0.04;
    /// The promo card's gift watermark: 10% of the card's foreground
    /// (gift.svg ships with opacity .1).
    pub const PROMO_WATERMARK: f32 = 0.10;
    /// The promo card's 1px hairline: 20% of the card's foreground, which the
    /// live promo carries in every theme (r23 probe: border rgba(255,255,255,
    /// .2); the light raster shows it as #333333 on the black fill).
    pub const PROMO_BORDER: f32 = 0.20;
    /// Destructive pill hover: 80% (web-ui.md S1.4, light theme).
    pub const PRIMARY_HOVER_LIGHT: f32 = 0.80;
    /// Primary (inverted) button hover: 90% (web-ui.md S1.4, dark theme).
    pub const PRIMARY_HOVER_DARK: f32 = 0.90;
}

/// Responsive window-width breakpoints. These stay in window pixels: the
/// window is the same physical size at any zoom, only the tokens scale.
pub mod breakpoint {
    use super::{Pixels, px};

    /// At or above this width the left rail shows labels: the r52 probe puts
    /// the switch on 1265, x-web's own `(min-width:1265px)` query (11 nav
    /// labels at 1265 and none at 1264; banner 181/275/277.5/282.5 at
    /// 1264/1265/1270/1280). The old 1300 came from reading home.png as 1280.
    pub const RAIL_EXPANDED: Pixels = px(1265.0);
    /// The sidebar's real first appearance: the DOM probe shows it absent at
    /// 987 and present (290 wide) at 988.
    pub const SIDEBAR_FLOOR: Pixels = px(988.0);
    /// The top of the band whose column placement the DOM probe measured;
    /// above it the older pixel-calibrated centring still applies.
    pub const MEASURED_BAND: Pixels = px(1016.0);
    /// At or above this width the right sidebar is visible (legacy cutoff 1005px).
    /// Where the discovery column steps from the squeezed 290px to 350px: the
    /// r42 probe has 290 at 1070 and 350 at 1080.
    pub const SIDEBAR_STEP: Pixels = px(1080.0);
    pub const SIDEBAR: Pixels = px(1005.0);
    /// Below this width x-web swaps the settings dialog for a full page: the
    /// 2026 probe shows the page at 686 and the 600x650 card at 690.
    pub const SETTINGS_DIALOG: Pixels = px(688.0);
    /// Below this width the phone layout is used. r51's desktop-viewport probe
    /// (mobile:false, dpr 1) shows x-web keeping its 68px rail at 300, 350,
    /// 400, 440 and 470, so the phone layout is not a width switch at all: it
    /// only appears under CDP mobile emulation. This sits on the window's own
    /// minimum width, so it is unreachable in practice and `XRS_PHONE=1` is
    /// how the drawer and phone bars are still exercised.
    /// Below this viewport width x-web's desktop page shrinks the news
    /// thumbnail to 76px (its "below 500px" rule); the row pitch follows to 100.
    pub const NEWS_THUMB_NARROW_BELOW: Pixels = px(500.0);
    pub const COMPACT: Pixels = px(360.0);
    /// The phone layout's navigation drawer (280px): x-web's mobile drawer.
    pub const COMPACT_DRAWER: Pixels = px(280.0);

    /// The top of the band whose placement the DOM probe measured (988–1015);
    /// above it the older pixel-calibrated centring still applies until the
    /// sidebar container question is settled.
    pub const MEASURED_BAND_END: Pixels = px(1016.0);
    /// Below this width x-web is in its narrow (sub-`small`) layout, which does
    /// not mount profile hover cards: the bundle's breakpoints put `small` at
    /// 500px, and its hover cards also require a hovering pointer.
    pub const HOVER_CARD_MIN: Pixels = px(500.0);
    /// Below this width the chrome switches to its narrow variant: the composer
    /// drops its last tool and the tab strip narrows its add-column button
    /// (x-web shows seven glyphs and 183.5px tabs at 480, eight and 265px at
    /// 1280 -- home-narrow.png, home.png).
    pub const NARROW_CHROME: Pixels = px(520.0);

    /// Below this width the settings menu and its detail cannot both stay
    /// readable (a 381px menu, a 360px detail, the rail and its gaps), so the
    /// page shows one pane at a time and pushes the detail.
    pub const SETTINGS_PANES: Pixels = px(850.0);
}

/// Animation durations in milliseconds.
pub mod motion {
    pub const FAST_MS: u64 = 140;
    pub const NORMAL_MS: u64 = 200;
}

/// Return `color` with its alpha channel replaced by `alpha`.
///
/// X builds hover washes, scrims and translucent surfaces by mixing a theme
/// colour with transparency at a fixed percentage (web-ui.md S1.2); this
/// helper reproduces that without inventing new palette entries.
pub fn with_alpha(color: Rgba, alpha: f32) -> Rgba {
    Rgba { a: alpha, ..color }
}

/// The focus ring's colour: the theme's foreground at [`alpha::RING`].
///
/// x-web paints the ring as a 2px box shadow of the primary text colour,
/// with no offset and the control's own radius, so it reads rgb(135, 138,
/// 140) over the light page and a mid grey on both dark palettes.
pub fn ring_color(fg: Rgba) -> Rgba {
    let raw = HIGH_CONTRAST_RING.load(Ordering::Relaxed);
    if raw != 0 {
        // A high-contrast scheme wants its own highlight, opaque.
        return hex_rgba(colourref_rgba(raw.wrapping_sub(1)));
    }
    with_alpha(fg, alpha::RING)
}

/// Extension that applies a [`TextStyle`] size and line height together.
///
/// Text must never set one without the other (STYLE.md 5.1); this trait is the
/// single way components do it.
pub trait WithTextStyle: Styled {
    /// Set both the font size and its paired line height.
    fn with_text(self, style: TextStyle) -> Self;
}

impl<T: Styled> WithTextStyle for T {
    fn with_text(self, style: TextStyle) -> Self {
        self.text_size(style.size).line_height(style.line_height)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the composite test rounds channel maths back to bytes"
    )]

    use super::{FONT_STEPS, ZOOM_STEPS, next_zoom, size, zoom};

    #[test]
    fn the_page_scrollbar_carries_chromiums_fluent_colours() {
        // Chromium's Fluent scrollbar: `fluent_ui_color_mixer.cc` sets the
        // corner (the track) to 0xFCFCFC in light and 0x2C2C2C in dark and
        // the arrow foreground to 0x8B8B8B / 0x9F9F9F;
        // `CompleteFluentScrollbarColorsDefinition` maps the thumb onto that
        // foreground and both the hovered and the held thumb onto the arrow's
        // pressed foreground, 0x636363 / 0xD1D1D1.
        use super::color::{
            SCROLLBAR_THUMB_ACTIVE_DARK, SCROLLBAR_THUMB_ACTIVE_LIGHT, SCROLLBAR_THUMB_DARK,
            SCROLLBAR_THUMB_HOVER_DARK, SCROLLBAR_THUMB_HOVER_LIGHT, SCROLLBAR_THUMB_LIGHT,
            SCROLLBAR_TRACK_DARK, SCROLLBAR_TRACK_LIGHT,
        };
        use super::hex_rgba;
        assert_eq!(SCROLLBAR_TRACK_LIGHT, hex_rgba(0xfc_fcfcff));
        assert_eq!(SCROLLBAR_THUMB_LIGHT, hex_rgba(0x8b_8b8bff));
        assert_eq!(SCROLLBAR_THUMB_HOVER_LIGHT, hex_rgba(0x63_6363ff));
        assert_eq!(SCROLLBAR_THUMB_ACTIVE_LIGHT, hex_rgba(0x63_6363ff));
        assert_eq!(SCROLLBAR_TRACK_DARK, hex_rgba(0x2c_2c2cff));
        assert_eq!(SCROLLBAR_THUMB_DARK, hex_rgba(0x9f_9f9fff));
        assert_eq!(SCROLLBAR_THUMB_HOVER_DARK, hex_rgba(0xd1_d1d1ff));
        assert_eq!(SCROLLBAR_THUMB_ACTIVE_DARK, hex_rgba(0xd1_d1d1ff));
    }

    /// Flattens a translucent colour over an opaque one, the way the window
    /// composites the focus ring over the page.
    fn over(top: gpui::Rgba, bottom: gpui::Rgba) -> [u8; 3] {
        let mix = |t: f32, b: f32| ((t * top.a + b * (1.0 - top.a)) * 255.0).round() as u8;
        [
            mix(top.r, bottom.r),
            mix(top.g, bottom.g),
            mix(top.b, bottom.b),
        ]
    }

    /// x-web's ring, measured from the live client: the served light sheet
    /// pins `.r-9235bf{box-shadow:rgb(135,138,140) 0 0 0 2px}` and its dark
    /// token is the foreground mixed 75-50% over the page.
    #[test]
    fn the_text_scale_multiplies_the_zoom_ladder() {
        // Windows' "Make text bigger" (100-225%) multiplies the person's
        // page zoom, so Ctrl+= keeps stepping the stored value on its own.
        assert_eq!(super::scaled_zoom(1.0, 1.0), 1.0);
        assert_eq!(super::scaled_zoom(1.25, 1.5), 1.875);
        assert!((super::scaled_zoom(0.8, 2.25) - 1.8).abs() < 0.0001);
        // A COLORREF is 0x00BBGGRR and an Rgba packs 0xRRGGBBAA.
        assert_eq!(super::colourref_rgba(0x00FF0000), 0x0000FFFF);
        assert_eq!(super::colourref_rgba(0x00FFFFFF), 0xFFFFFFFF);
        assert_eq!(super::colourref_rgba(0x00000000), 0x000000FF);
    }

    #[test]
    fn the_selected_post_ring_is_x_webs_light_blue() {
        // Live 1280 j/k probe: the focused article carries
        // box-shadow rgb(142, 205, 248) 0 0 0 2px inset.
        assert_eq!(super::color::SELECTION_RING, super::hex_rgba(0x8ecdf8ff));
    }

    #[test]
    fn the_tab_ring_is_the_button_ring_turned_inside() {
        use gpui::px;

        let color = super::hex_rgba(0x878a8cff);
        let outside = super::shadow::focus_ring(color);
        let inside = super::shadow::inset_focus_ring(color);
        assert_eq!(outside.len(), 1);
        assert_eq!(inside.len(), 1);
        assert!(
            !outside[0].inset,
            "buttons and rail rows stand their ring outside"
        );
        assert!(
            inside[0].inset,
            "the tab strip paints its ring inside the tab"
        );
        // Same 2px, unblurred and centred: only the side changes.
        for ring in [&outside[0], &inside[0]] {
            assert_eq!(ring.spread_radius, super::shadow::RING_SPREAD());
            assert_eq!(ring.blur_radius, px(0.0));
            assert_eq!(ring.offset, gpui::point(px(0.0), px(0.0)));
            assert_eq!(ring.color, color.into());
        }
    }

    #[test]
    fn the_fab_shadow_is_x_webs_two_layers() {
        use gpui::px;

        let light = super::shadow::fab(false);
        let dark = super::shadow::fab(true);
        assert_eq!(light.len(), 2);
        assert_eq!(dark.len(), 2);
        // Ambient: centred, 8px CSS blur (4 sigma).
        assert_eq!(light[0].offset, gpui::point(px(0.0), px(0.0)));
        assert_eq!(light[0].blur_radius, px(4.0));
        assert_eq!(dark[0].blur_radius, px(2.5));
        // Contact: one down, 1px spread, 3px CSS blur in Light and 4 in Dark.
        assert_eq!(light[1].offset, gpui::point(px(0.0), px(1.0)));
        assert_eq!(light[1].spread_radius, px(1.0));
        assert_eq!(light[1].blur_radius, px(1.5));
        assert_eq!(dark[1].blur_radius, px(2.0));
        // Light draws the slate rgb(101,119,134), the dark themes the grey
        // rgb(217,217,217), at 20% and 25%.
        assert_eq!(
            light[0].color,
            super::hex_rgba(0x65778633).into(),
            "ambient"
        );
        assert_eq!(
            light[1].color,
            super::hex_rgba(0x65778640).into(),
            "contact"
        );
        assert_eq!(dark[0].color, super::hex_rgba(0xd9d9d933).into(), "ambient");
        assert_eq!(dark[1].color, super::hex_rgba(0xd9d9d940).into(), "contact");
    }

    #[test]
    fn the_focus_ring_is_the_foreground_at_half_strength() {
        use crate::ui::theme::Pal;

        let light = Pal::light();
        assert_eq!(
            over(super::ring_color(light.fg), light.bg),
            [135, 138, 140],
            "the light ring is x-web's rgb(135, 138, 140) over white"
        );
        let dark = Pal::dark();
        assert_eq!(
            over(super::ring_color(dark.fg), dark.bg),
            [116, 117, 117],
            "on lights-out the same mix keeps the ring a visible mid grey"
        );
        let dim = Pal::dim();
        assert_eq!(
            over(super::ring_color(dim.fg), dim.bg),
            [134, 141, 146],
            "and on dim it sits between the two"
        );
        assert_eq!(super::alpha::RING, 0.5);
    }

    #[test]
    fn the_zoom_ladder_steps_and_stops_at_its_ends() {
        assert_eq!(zoom(), 1.0, "the default is 100%");
        assert_eq!(next_zoom(1.0, 1), 1.1);
        assert_eq!(next_zoom(1.0, -1), 0.9);
        assert_eq!(next_zoom(1.5, 1), 1.5);
        assert_eq!(next_zoom(0.8, -1), 0.8);
        // Between steps it snaps to the one below before moving.
        assert_eq!(next_zoom(1.05, 1), 1.1);
        assert_eq!(next_zoom(1.05, -1), 0.9);
        assert_eq!(ZOOM_STEPS[ZOOM_STEPS.len() - 1], 1.5);
        assert_eq!(FONT_STEPS.len(), 5);
        assert_eq!(FONT_STEPS.iter().copied().fold(0.0, f32::max), 1.5);
    }

    #[test]
    fn the_explore_header_is_x_webs_106_rows() {
        // x-web's search row (8 + 44 + 8) and its tab strip (45 + the hairline)
        // add up to the 106 rows the header measures at every width.
        assert_eq!(f32::from(size::EXPLORE_HEADER()), 106.0);
        assert_eq!(f32::from(size::SEARCH_HEADER()), 60.0);
        assert_eq!(f32::from(size::EXPLORE_TABS()), 45.0);
    }
}
