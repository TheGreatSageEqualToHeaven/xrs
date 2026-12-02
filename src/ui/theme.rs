//! Exact semantic colour tokens from x-web's Nov-2026 stylesheet.

use gpui::{App, Global, Rgba, rgba};

#[derive(Clone, Copy, Debug)]
pub struct Pal {
    pub bg: Rgba,
    pub bg_secondary: Rgba,
    pub bg_tertiary: Rgba,
    pub input: Rgba,
    /// The system button face: Windows' `COLOR_BTNFACE` under a high-contrast
    /// scheme, the window colour in every other theme. Chromium paints a
    /// forced-colours scrollbar's track with it (its Fluent track is the
    /// scrollbar corner instead), so the page scrollbar reads this role.
    pub button_face: Rgba,
    pub fg: Rgba,
    pub fg_secondary: Rgba,
    pub fg_tertiary: Rgba,
    /// Placeholder text in a search field. The light theme's served inline
    /// sheet paints every placeholder rgb(117, 117, 117) -- darker than its
    /// secondary text gray (rgb(83, 100, 113)) -- and the Explore and discovery
    /// pills render exactly that (explore.png, home.png). The dark palettes
    /// keep their fields' secondary gray, which is what their filled pills draw.
    pub placeholder: Rgba,
    pub border: Rgba,
    pub divider: Rgba,
    pub hover: Rgba,
    /// A post row's hover wash, lighter than a button's: x-web tints rows
    /// at 3% of the foreground and buttons, tabs and rail rows at 10%
    /// (measured with real pointer events on the live client).
    pub row_hover: Rgba,
    /// A filled "inverted" pill (Follow, Subscribe): black in the light
    /// theme, x-web's legacy white #eff3f4 in both dark themes, with its own
    /// hover fill (r66 pointer probe: the dark Follow pill rests on
    /// rgb(239,243,244) and hovers to rgb(215,219,220)).
    pub inverted: Rgba,
    pub inverted_hover: Rgba,
    /// The inverted pill while held: x-web's live button table gives the
    /// rested white pill a 90% hover and an 80% press in the dark themes, and
    /// the black one 80%/70% in light (web-ui.md S1.4). These are the same
    /// composites over the page colour.
    pub inverted_pressed: Rgba,
    /// A row while held: x-web's live People rows read `rgba(0,0,0,0.03)`
    /// under the pointer in Light and `rgba(0,0,0,0.07)` while held (and the
    /// white equivalents in the dark themes), so the held wash is the
    /// foreground-agnostic 7% the hover's 3% grows to.
    pub row_pressed: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    /// Ink on an accent fill; high contrast uses Windows' highlight-text.
    pub on_accent: Rgba,
    /// A pill switch's track while the option is off and the knob that slides
    /// in it. x-web draws the off track in its gray700 (rgb(113,118,123) on the
    /// push-notifications page's switch) and keeps the knob white in every
    /// theme; the on track is the accent.
    pub switch_track: Rgba,
    pub switch_knob: Rgba,
    /// The tint x-web paints behind a community's identity block: the served
    /// light sheet gives that block `.r-x572qd{background-color:rgba(247,249,
    /// 249,1.00)}` (the light ramp's raised gray), lights-out uses its gray0
    /// raised surface and dim keeps its classic #1E2732 card.
    pub identity_tint: Rgba,
    /// The band x-web paints behind a profile that has no banner: the ramp's
    /// gray200 (served inline as rgb(207, 217, 222) on a banner-less profile,
    /// a captured x-web reference.
    pub default_banner: Rgba,
    /// The veil a modal sheet sits on. Light is the served mask rule
    /// `.r-11f8fnl{background-color:rgba(180,180,182,0.50)}` (a captured x-web reference)
    /// edit-profile.html); the dark and dim values are the served theme
    /// objects' `maskColor`, gray700 at 40%, from x.com's main bundle.
    pub modal_scrim: Rgba,
    pub like: Rgba,
    pub repost: Rgba,
    pub destructive: Rgba,
}

impl Pal {
    /// Whether this is the dark palette (x-web ships exactly two themes).
    pub fn is_dark(self) -> bool {
        (self.bg.r + self.bg.g + self.bg.b) / 3.0 < 0.5
    }

    /// Surface colour for sidebar cards and floating panels. x-web paints cards
    /// white on the light theme's white page (--x-bg-primary) and a raised grey
    /// in dark (--x-bg-secondary, web-ui.md S1.3).
    pub fn card_bg(self) -> Rgba {
        if self.is_dark() {
            self.bg_secondary
        } else {
            self.bg
        }
    }

    /// The hairline around a card. The light theme draws one in
    /// --x-border-divider (6% black; home.png measures #EFF3F4); the dark theme
    /// separates cards with their fill alone, as x-web does.
    pub fn card_border(self) -> Option<Rgba> {
        if self.is_dark() {
            None
        } else {
            Some(self.divider)
        }
    }

    /// The search pill's surface: the page's own colour. The live lights-out
    /// Explore page serves background rgb(0, 0, 0) on its pill, the same way
    /// the light theme serves white there (r28 dark DOM probe).
    pub fn field_bg(self) -> Rgba {
        self.bg
    }

    /// The search pill's border: one in every theme. Lights-out draws it in
    /// its gray200 rgb(51, 54, 57) (#333639) around the black field; the light
    /// theme draws #cfd9de around the white one; Dim keeps its own hairline.
    pub fn field_border(self) -> Rgba {
        self.border
    }

    /// Dim, the lighter dark palette x-web's native apps keep (the web client
    /// serves only light and lights-out, so its values come from the classic
    /// Dim ramp the bundle still carries for its dim sheets: #15202B page,
    /// #1E2732 cards, #38444D hairlines, #F7F9F9 text, #8B98A5 secondary).
    pub fn dim() -> Self {
        Self {
            bg: rgba(0x15202bff),
            bg_secondary: rgba(0x1e2732ff),
            bg_tertiary: rgba(0x263340ff),
            input: rgba(0x253341ff),
            button_face: rgba(0x15202bff),
            identity_tint: rgba(0x1e2732ff),
            switch_track: rgba(0x71767bff),
            switch_knob: rgba(0xffffffff),
            fg: rgba(0xf7f9f9ff),
            fg_secondary: rgba(0x8b98a5ff),
            fg_tertiary: rgba(0x5c6e7eff),
            placeholder: rgba(0x8b98a5ff),
            border: rgba(0x38444dff),
            divider: rgba(0x38444dff),
            // Dim's foreground is #f7f9f9, so its 10% wash is that tint, not
            // white (x-web's --x-fg-alpha-10).
            hover: rgba(0xf7f9f91a),
            row_hover: rgba(0xffffff08),
            row_pressed: rgba(0xffffff12),
            inverted: rgba(0xeff3f4ff),
            inverted_hover: rgba(0xd7dbdcff),
            inverted_pressed: rgba(0xbfc2c3ff),
            accent: rgba(0x1d9bf0ff),
            accent_hover: rgba(0x1a8cd8ff),
            on_accent: rgba(0xffffffff),
            default_banner: rgba(0x38444dff),
            modal_scrim: rgba(0x53647166),
            like: rgba(0xf91880ff),
            repost: rgba(0x00ba7cff),
            destructive: rgba(0xf4212eff),
        }
    }

    /// Lights out, from the palette x.com's own bundle serves for dark: the
    /// dark grey ramp in main.b886f4ed06b9dde1a.js maps gray1100 #E7E9EA (text),
    /// gray700 #71767B (secondary), gray200 #333639 (borders), gray50 #202327
    /// (dividers and filled fields) and gray0 #16181C (raised cards).
    pub fn dark() -> Self {
        Self {
            bg: rgba(0x000000ff),
            bg_secondary: rgba(0x16181cff),
            bg_tertiary: rgba(0x202327ff),
            input: rgba(0x202327ff),
            button_face: rgba(0x000000ff),
            identity_tint: rgba(0x16181cff),
            switch_track: rgba(0x71767bff),
            switch_knob: rgba(0xffffffff),
            fg: rgba(0xe7e9eaff),
            fg_secondary: rgba(0x71767bff),
            fg_tertiary: rgba(0x3e4144ff),
            placeholder: rgba(0x71767bff),
            border: rgba(0x333639ff),
            // x-web's lights-out hairlines are its classic #2F3336, not the
            // 202327 fill: the fresh Explore capture renders the tab strip's
            // line and the module divider as rgb(47, 51, 54) (r26).
            divider: rgba(0x2f3336ff),
            // x-web's 10% wash is its foreground at 10%, not pure white: the
            // live tab hover measures rgba(231, 233, 234, 0.1) (r65 probe).
            hover: rgba(0xe7e9ea1a),
            row_hover: rgba(0xffffff08),
            row_pressed: rgba(0xffffff12),
            // The legacy inverted pill stays #eff3f4 in lights-out (r66 probe).
            inverted: rgba(0xeff3f4ff),
            inverted_hover: rgba(0xd7dbdcff),
            inverted_pressed: rgba(0xbfc2c3ff),
            accent: rgba(0x1d9bf0ff),
            accent_hover: rgba(0x43b3f6ff),
            on_accent: rgba(0xffffffff),
            default_banner: rgba(0x333639ff),
            modal_scrim: rgba(0x53647166),
            like: rgba(0xf91880ff),
            repost: rgba(0x00ba7cff),
            destructive: rgba(0xf4212eff),
        }
    }

    /// The light palette x.com actually serves this account: its rendered DOM
    /// (a captured x-web reference) styles primary text as rgb(15, 20, 25),
    /// secondary text as rgb(83, 100, 113) in 99 places, borders as
    /// rgb(207, 217, 222) and hairlines as #EFF3F4 -- the legacy palette, which
    /// wins over the stylesheet's newer token table wherever the captures agree.
    pub fn light() -> Self {
        Self {
            bg: rgba(0xffffffff),
            bg_secondary: rgba(0xf7f9f9ff),
            bg_tertiary: rgba(0xeff3f4ff),
            input: rgba(0xeff3f4ff),
            button_face: rgba(0xffffffff),
            identity_tint: rgba(0xf7f9f9ff),
            switch_track: rgba(0x71767bff),
            switch_knob: rgba(0xffffffff),
            fg: rgba(0x0f1419ff),
            fg_secondary: rgba(0x536471ff),
            fg_tertiary: rgba(0xb9cad3ff),
            placeholder: rgba(0x757575ff),
            border: rgba(0xcfd9deff),
            divider: rgba(0xeff3f4ff),
            hover: rgba(0x0f14191a),
            row_hover: rgba(0x00000008),
            row_pressed: rgba(0x00000012),
            inverted: rgba(0x0f1419ff),
            inverted_hover: rgba(0x272c30ff),
            // The live pill hovers to 90% (rgb 39,44,48, pinned in the token
            // test); the held step one row down is 80%, rgb(63,67,71).
            inverted_pressed: rgba(0x3f4347ff),
            accent: rgba(0x1d9bf0ff),
            accent_hover: rgba(0x0083ebff),
            on_accent: rgba(0xffffffff),
            default_banner: rgba(0xcfd9deff),
            modal_scrim: rgba(0xb4b4b680),
            like: rgba(0xf91880ff),
            repost: rgba(0x00ba7cff),
            destructive: rgba(0xf4212eff),
        }
    }
}

/// The theme a person picks in Display settings: a fixed palette, or the
/// device's own app theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ThemeChoice {
    Light,
    Dim,
    #[default]
    Dark,
    /// Follow Windows' app theme: Light when `AppsUseLightTheme` is set,
    /// lights-out when it is not (the same default a fresh install gets).
    System,
}

impl ThemeChoice {
    /// Every choice, in the order Display settings lists them.
    pub const ALL: [Self; 4] = [Self::System, Self::Dark, Self::Dim, Self::Light];

    /// The palette this choice paints with. `system_light` is Windows'
    /// `AppsUseLightTheme` value, re-read on the settings tick.
    pub fn resolve(self, system_light: bool) -> ThemeKind {
        match (self, system_light) {
            (Self::Light, _) | (Self::System, true) => ThemeKind::Light,
            (Self::Dim, _) => ThemeKind::Dim,
            (Self::Dark, _) | (Self::System, false) => ThemeKind::Dark,
        }
    }

    /// Whether this choice follows the device.
    pub fn is_system(self) -> bool {
        matches!(self, Self::System)
    }

    /// The label Display settings prints.
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dim => "Dim",
            Self::Dark => "Dark",
            Self::System => "Use device setting",
        }
    }

    /// The next choice in Ctrl+Shift+L's cycle.
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|choice| *choice == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// The choice an `XRS_THEME` value or a stored name gives.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dim" => Some(Self::Dim),
            "dark" => Some(Self::Dark),
            "system" | "device" | "auto" => Some(Self::System),
            _ => None,
        }
    }
}

/// The three themes xrs offers: x-web's light and lights-out palettes plus the
/// Dim palette its native apps keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ThemeKind {
    Light,
    /// The blue-grey dark palette (#15202B).
    Dim,
    /// Lights out: black page.
    #[default]
    Dark,
}

impl ThemeKind {
    /// Whether surfaces here are dark (Light is the only light theme).
    pub fn is_dark(self) -> bool {
        !matches!(self, Self::Light)
    }

    /// The palette this theme paints with.
    pub fn pal(self) -> Pal {
        match self {
            Self::Light => Pal::light(),
            Self::Dim => Pal::dim(),
            Self::Dark => Pal::dark(),
        }
    }

    /// The theme an `XRS_THEME` value names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "light" => Some(Self::Light),
            "dim" => Some(Self::Dim),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

/// Global theme state. Read with `theme::pal(cx)`; switch with
/// `theme::set_kind(cx, kind)`.
pub struct Theme {
    pub kind: ThemeKind,
    pub pal: Pal,
}

impl Theme {
    /// Whether the current palette is one of the dark themes.
    pub fn is_dark(&self) -> bool {
        self.kind.is_dark()
    }
}

impl Global for Theme {}

/// Installs the theme, honouring the `XRS_THEME` screenshot aid (light, dim or
/// dark), which exists so screenshots can be compared with x-web's captures.
/// Anything else keeps the app's dark default until `prefs` restores a choice.
pub fn init(cx: &mut App) {
    let kind = match crate::dev_aid::value("XRS_THEME").as_deref() {
        Some(name) => ThemeKind::from_name(name).unwrap_or_else(|| {
            log::warn!("ignoring unknown XRS_THEME value {name:?}");
            ThemeKind::Dark
        }),
        None => ThemeKind::Dark,
    };
    cx.set_global(Theme {
        kind,
        pal: kind.pal(),
    });
}

/// The palette of the theme in force.
///
/// A Windows high-contrast scheme overrides the theme: surfaces become the
/// scheme's window colour, all ink its text colour and every accent its
/// highlight (see `high_contrast_pal`).
pub fn pal(cx: &App) -> Pal {
    let base = cx
        .try_global::<Theme>()
        .map_or_else(Pal::dark, |theme| theme.pal);
    match *HIGH_CONTRAST.lock() {
        Some(colours) => high_contrast_pal(colours),
        None => base,
    }
}

/// The Windows high-contrast scheme in force, if one is on.
static HIGH_CONTRAST: parking_lot::Mutex<Option<[u32; 5]>> = parking_lot::Mutex::new(None);

/// Whether a Windows high-contrast scheme is in force, so a surface that has
/// its own fixed palette (the page scrollbar) can take the scheme's colours
/// instead.
pub fn high_contrast() -> bool {
    HIGH_CONTRAST.lock().is_some()
}

/// Stores the high-contrast scheme's colours, or clears them.
///
/// The shell calls this when Windows reports a setting change and at startup;
/// callers refresh the windows so the new palette paints.
pub fn set_high_contrast(colours: Option<[u32; 5]>) {
    *HIGH_CONTRAST.lock() = colours;
}

/// A scheme's five colours from the classic four — window, text, highlight and
/// highlight text — with the button face following the window colour. Tests
/// that model only the visible surfaces build their scheme with it; the runtime
/// read supplies the machine's own button face.
#[cfg(test)]
pub fn scheme_colours(window: u32, text: u32, highlight: u32, highlight_text: u32) -> [u32; 5] {
    [window, text, highlight, highlight_text, window]
}

/// Maps a palette onto a Windows high-contrast scheme.
///
/// `colors` holds the scheme's window, text, highlight, highlight-text and
/// button-face colours as COLORREFs. Every surface becomes the window colour,
/// every ink and hairline the text colour, every accent (links, the selected
/// pill, the unread dot, like/repost) the highlight, and the button face
/// keeps its own colour (a forced-colours scrollbar's track). Roles a scheme
/// has no equivalent for keep the theme's value, so nothing goes invisible.
pub fn high_contrast_pal(colors: [u32; 5]) -> Pal {
    let window = colour(colors[0]);
    let text = colour(colors[1]);
    let highlight = colour(colors[2]);
    let button_face = colour(colors[4]);
    Pal {
        bg: window,
        bg_secondary: window,
        bg_tertiary: window,
        input: window,
        button_face,
        fg: text,
        fg_secondary: text,
        fg_tertiary: text,
        placeholder: text,
        border: text,
        divider: text,
        hover: fade(text, 0.15),
        row_hover: fade(text, 0.08),
        row_pressed: fade(text, 0.15),
        inverted: text,
        inverted_hover: text,
        inverted_pressed: text,
        accent: highlight,
        accent_hover: highlight,
        on_accent: colour(colors[3]),
        switch_track: text,
        switch_knob: window,
        identity_tint: window,
        default_banner: window,
        modal_scrim: fade(window, 0.6),
        like: highlight,
        repost: highlight,
        destructive: highlight,
    }
}

/// A COLORREF (0x00BBGGRR) as an opaque `Rgba`.
fn colour(value: u32) -> Rgba {
    rgba(
        ((value & 0xFF) << 24)
            | (((value >> 8) & 0xFF) << 16)
            | (((value >> 16) & 0xFF) << 8)
            | 0xFF,
    )
}

/// The same colour at `alpha`.
fn fade(colour: Rgba, alpha: f32) -> Rgba {
    Rgba { a: alpha, ..colour }
}

/// The dropdown menu's surface: x-web's live trend menu is white on the light
/// theme, rgb(20, 20, 20) in lights-out, and Dim rises to its card grey.
///
/// A high-contrast scheme paints its window colour instead, so a menu cannot
/// stay near-black under black text.
pub fn menu_bg(kind: ThemeKind) -> Rgba {
    menu_bg_for(kind, *HIGH_CONTRAST.lock())
}

/// [`menu_bg`] for an explicit scheme (None when high contrast is off).
pub fn menu_bg_for(kind: ThemeKind, high_contrast: Option<[u32; 5]>) -> Rgba {
    if let Some(colours) = high_contrast {
        return colour(colours[0]);
    }
    match kind {
        ThemeKind::Light => Pal::light().bg,
        ThemeKind::Dark => rgba(0x141414ff),
        ThemeKind::Dim => Pal::dim().bg_secondary,
    }
}

/// The theme in force.
pub fn kind(cx: &App) -> ThemeKind {
    cx.try_global::<Theme>()
        .map_or(ThemeKind::Dark, |theme| theme.kind)
}

/// Switches the theme and repaints. The preference store wraps this with its
/// own helper, which also remembers the choice for the next launch.
pub fn set_kind(cx: &mut App, kind: ThemeKind) {
    cx.set_global(Theme {
        kind,
        pal: kind.pal(),
    });
    // Keep the native frame (titlebar, DWM border) on the same side of the
    // light/dark line as the palette, and the window's own background colour
    // close to the page colour so the first painted frame does not flash.
    cx.set_window_appearance(Some(if kind.is_dark() {
        gpui::WindowAppearance::Dark
    } else {
        gpui::WindowAppearance::Light
    }));
    cx.refresh_windows();
}

/// Switches between the light and lights-out palettes, for callers that only
/// know whether they want a dark interface.
#[expect(
    dead_code,
    reason = "the two-way switch stays for callers that do not pick a palette yet"
)]
pub fn set_dark(cx: &mut App, dark: bool) {
    set_kind(
        cx,
        if dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        },
    );
}

#[cfg(test)]
mod tests {
    use gpui::rgba;

    #[test]
    fn a_menu_follows_its_scheme_in_high_contrast() {
        // The dropdown surface is the theme's own grey normally; under a
        // scheme it is that scheme's window colour, so black text shows.
        use super::ThemeKind;
        let classic = [0xFFFFFF, 0x000000, 0x0000FF, 0xFFFFFF, 0xF0F0F0];
        assert_eq!(
            super::menu_bg_for(ThemeKind::Dark, Some(classic)),
            rgba(0xffffffff)
        );
        assert_eq!(super::menu_bg_for(ThemeKind::Dark, None), rgba(0x141414ff));
        assert_eq!(
            super::menu_bg_for(ThemeKind::Light, Some(classic)),
            rgba(0xffffffff)
        );
    }

    #[test]
    fn the_device_setting_choice_follows_windows() {
        // "Use device setting" is Light when Windows' app theme is light and
        // lights-out when it is not; the pinned choices never consult it.
        assert_eq!(
            super::ThemeChoice::System.resolve(true),
            super::ThemeKind::Light
        );
        assert_eq!(
            super::ThemeChoice::System.resolve(false),
            super::ThemeKind::Dark
        );
        for light in [false, true] {
            assert_eq!(
                super::ThemeChoice::Light.resolve(light),
                super::ThemeKind::Light
            );
            assert_eq!(
                super::ThemeChoice::Dim.resolve(light),
                super::ThemeKind::Dim
            );
            assert_eq!(
                super::ThemeChoice::Dark.resolve(light),
                super::ThemeKind::Dark
            );
        }
        // The shortcut cycles every choice, System included.
        assert_eq!(super::ThemeChoice::System.next(), super::ThemeChoice::Dark);
        assert_eq!(super::ThemeChoice::Light.next(), super::ThemeChoice::System);
        assert_eq!(super::ThemeChoice::ALL.len(), 4);
    }

    #[test]
    fn a_high_contrast_scheme_maps_every_role_onto_its_colours() {
        // Window black, text white, highlight lime: surfaces and ink become
        // the scheme's window/text, and every accent its highlight.
        // ...and the button face grey, which keeps its own role.
        let pal = super::high_contrast_pal([0x000000, 0xFFFFFF, 0x00FF00, 0x000000, 0xF0F0F0]);
        assert_eq!(pal.bg, rgba(0x000000ff));
        assert_eq!(pal.bg_secondary, rgba(0x000000ff));
        assert_eq!(pal.fg, rgba(0xffffffff));
        assert_eq!(pal.fg_secondary, rgba(0xffffffff));
        assert_eq!(pal.border, rgba(0xffffffff));
        assert_eq!(pal.accent, rgba(0x00ff00ff));
        assert_eq!(pal.on_accent, rgba(0x000000ff));
        // The button face is the scheme's own colour, not the window.
        assert_eq!(pal.button_face, rgba(0xf0f0f0ff));
        assert_ne!(pal.button_face, pal.bg);
        assert_eq!(pal.like, rgba(0x00ff00ff));
        // The washes keep the ink colour at a fraction of its alpha.
        assert_eq!(pal.hover.r, 1.0);
        assert!((pal.hover.a - 0.15).abs() < 0.01);
        assert!((pal.modal_scrim.a - 0.6).abs() < 0.01);
    }
}
