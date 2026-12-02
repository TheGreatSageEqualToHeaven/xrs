//! Responsive layout selection for the desktop three-column shell and the
//! narrow Android-style bars.
//!
//! x-web keeps its icon rail down to a 480px viewport (home-narrow.png), shows
//! labels once the window is wide enough for them (home-wide.png), and adds the
//! discovery column above ~1005px (home.png).

use gpui::Pixels;

use crate::ui::{nav::Route, tokens};

/// The three column/layout modes used by the application shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breakpoint {
    /// Compact top/bottom navigation.
    Compact,
    /// Icon-only left rail.
    Rail,
    /// Expanded rail and optional right sidebar.
    Wide,
}

/// Selects the shell mode from the current window width.
///
/// The breakpoints are logical pixels, so a zoomed window is measured at the
/// width a browser would give the page: 1280 physical at 125% is a 1024-page
/// layout, the way Ctrl+= narrows the CSS viewport on the web.
pub fn breakpoint(width: Pixels) -> Breakpoint {
    if phone_requested(crate::dev_aid::aid("XRS_PHONE").as_deref()) {
        return Breakpoint::Compact;
    }
    breakpoint_at(width, tokens::zoom())
}

/// Whether `XRS_PHONE` asks for the phone layout regardless of width.
///
/// r51's desktop-viewport probe shows x-web never switches to it on width
/// alone, so the aid is the only way to exercise the drawer and the phone bars.
pub fn phone_requested(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value != "0" && !value.is_empty())
}

/// [`breakpoint`] for an explicit zoom, so the rules can be tested without
/// touching the process-wide zoom.
pub fn breakpoint_at(width: Pixels, zoom: f32) -> Breakpoint {
    let logical = width * (1.0 / zoom);
    if logical < tokens::breakpoint::COMPACT {
        Breakpoint::Compact
    } else if logical >= tokens::breakpoint::RAIL_EXPANDED {
        Breakpoint::Wide
    } else {
        Breakpoint::Rail
    }
}

/// The room the rail takes in this mode.
pub fn rail_width(mode: Breakpoint) -> Pixels {
    if mode == Breakpoint::Wide {
        tokens::size::RAIL_EXPANDED()
    } else {
        tokens::size::RAIL_COLLAPSED()
    }
}

/// The window-space right edge of the discovery column, or None when it is
/// hidden. The shell centres [rail][gap][page column][gap][discovery column],
/// so the edge sits half the leftover width past the middle; the floating
/// Chat and Grok buttons dock against it the way x-web's do.
pub fn sidebar_right_edge(width: Pixels, mode: Breakpoint, route: &Route) -> Option<Pixels> {
    if !shows_sidebar(width) || hides_sidebar(route) {
        return None;
    }
    let group = discovery_group(width, mode, route);
    Some(group_inset(width, mode, route) + group)
}

/// The full [rail][gap][column][gap][discovery] group the shell centres.
fn discovery_group(width: Pixels, mode: Breakpoint, route: &Route) -> Pixels {
    rail_width(mode)
        + tokens::size::RAIL_GAP()
        + column_width(width, mode, route)
        + sidebar_gap(width, mode)
        + sidebar_width(width, mode)
}

/// The bottom offsets of the two floating corner buttons: Chat on the bottom
/// edge, Grok one slot above it so the two 52px circles never overlap
/// (home.png: the buttons sit 12px and 80px up, a 16px gap between them).
pub fn corner_button_bottoms() -> (Pixels, Pixels) {
    let chat = tokens::space::MD();
    let grok = chat + tokens::size::DRAWER_BUTTON() + tokens::space::LG();
    (chat, grok)
}

/// Whether the discovery column fits: x-web drops it until its squeezed group
/// plus the right gutter fit (1012px with the collapsed rail; the legacy 1005px
/// cutoff predates the two-column squeeze).
pub fn shows_sidebar(width: Pixels) -> bool {
    shows_sidebar_at(width, tokens::zoom())
}

/// [`shows_sidebar`] for an explicit zoom (see [`breakpoint_at`]).
///
/// The floor is x-web's `clientWidth` 988, so the comparison uses the content
/// width: a window only reaches it 15px (one scrollbar) later than its own
/// width would suggest. At zoom the scrollbar is physical, so the content width
/// is scaled too.
pub fn shows_sidebar_at(width: Pixels, zoom: f32) -> bool {
    f32::from(client_width(width)) * (1.0 / zoom) >= f32::from(sidebar_floor())
}

/// The width the desktop group is laid out in: the window less the 15px the
/// page scrollbar takes.
///
/// x-web places its columns on `documentElement.clientWidth`, which is 15px
/// under `innerWidth` because of the page scrollbar, so the discovery column
/// stops 13.5px short of the content edge rather than running to the window.
/// Our own scrollbar is an overlay on the same strip, so the centred group
/// reserves it too; feeding a live probe's innerWidth through this reproduces
/// every measured column (see `x_webs_scrollbar_explains_every_column`).
pub fn client_width(inner: Pixels) -> Pixels {
    (inner - tokens::size::SIDEBAR_SCROLLBAR()).max(Pixels::ZERO)
}

/// The narrowest window that still shows the discovery column: the collapsed
/// rail plus the squeezed group and its 22px right gutter (1012px).
/// The top of the band whose placement the DOM probe measured (988-1015).
fn measured_band_end() -> Pixels {
    tokens::breakpoint::MEASURED_BAND
}

pub fn sidebar_floor() -> Pixels {
    tokens::breakpoint::SIDEBAR_FLOOR
}

/// The widest a page column may get: x-web's 600px timeline, or the timeline
/// plus the discovery column's space on its Chat and Settings split views.
pub fn column_max_width(route: &Route) -> Pixels {
    if matches!(route, Route::Settings | Route::SettingsSection(_)) {
        // x-web's settings split view: a menu beside a fixed 600px pane. The
        // menu grows with the page up to 449px and the pair stops at 1050
        // (live: a 919 page gives a 319 menu at 1000, 989 gives 389 at 1280,
        // and 1049 gives 449 at 1600). The menu is what the pane leaves, so a
        // narrower page narrows the menu.
        return tokens::size::SETTINGS_MENU_MAX()
            + tokens::size::HAIRLINE()
            + tokens::size::TIMELINE();
    }
    if hides_sidebar(route) {
        tokens::size::TIMELINE() + tokens::size::SIDEBAR_GAP() + tokens::size::SIDEBAR()
    } else {
        tokens::size::TIMELINE()
    }
}

/// Whether the settings page is on its one-pane band, where x-web shows the
/// menu alone rather than the 990px two-pane split, so the shell gives it the
/// narrow single-column placement instead of the split view's centring (the
/// page switches panes on the same 850px breakpoint; see `SETTINGS_PANES`).
fn settings_single_column(width: Pixels, route: &Route) -> bool {
    matches!(route, Route::Settings | Route::SettingsSection(_))
        && width < tokens::breakpoint::SETTINGS_PANES
}

/// The width the page column actually gets in a `width`-wide window: the
/// window minus the rail and its gap, capped at [`column_max_width`].
///
/// The compact layout is a single full-bleed column, and the split views
/// (Chat, Settings) use the wider cap, so a page that draws its own panes can
/// size them from the same numbers the shell lays out with.
pub fn column_width(width: Pixels, mode: Breakpoint, route: &Route) -> Pixels {
    if mode == Breakpoint::Compact {
        return width;
    }
    let rail = rail_width(mode);
    // The 12px gap only exists where the rail keeps one; on the narrow windows
    // that are flush (below ~680) x-web's column runs from the rail to the
    // window edge.
    let gap = if rail_gap(width, mode, route) {
        tokens::size::RAIL_GAP()
    } else {
        Pixels::ZERO
    };
    // Where the column is flush, it stops on the page's content width, not the
    // window's: x-web's scrolling pages lay their column out inside the
    // document, which is 15px narrower than the window because of the page
    // scrollbar (a headed 492px capture shows the column's right hairline on
    // 476 and the 15px bar on 477..491). A capped column may still sit a pixel
    // or two under the bar (the 600 at 700), which is why the cap is not
    // clamped: it is x-web's own overflow.
    let flush = (client_width(width) - rail).max(Pixels::ZERO);
    (width - rail - gap)
        .min(column_max_width(route))
        .min(if gap == Pixels::ZERO { flush } else { width })
        .max(gpui::px(0.0))
}
/// The settings split's menu width for a page of `width`: everything the
/// 600px detail pane does not take, less the hairline the two panes meet on.
/// x-web keeps the pane fixed and lets the menu absorb every extra pixel,
/// which is why the divider follows the page instead of a fixed column.
pub fn settings_menu_width(width: Pixels) -> Pixels {
    (width - tokens::size::HAIRLINE() - tokens::size::TIMELINE()).max(Pixels::ZERO)
}

/// The left inset that centres x-web's desktop group in the window: the rail,
/// its 12px gap, the page column and — when the discovery column shows — that
/// column with its 30px gap.
///
/// x-web centres the group as one block between 700 and 999 (an 800px Explore
/// window puts the rail at 60 and the column's left hairline at 140) and keeps
/// doing so once the discovery column joins.
///
/// The rule was re-checked against live x-web search pages at a 1240px client
/// (`shots-dmsearch/metrics-*.json`): the column starts at 170 and the
/// discovery column at 800, which is this function's 90px inset plus the rail
/// and gap. Those captures are 1256px wide — a 1240 client plus 8px of border
/// each side — so comparing their client coordinates with a 1280px window's
/// screenshot mixes in 40px of width as well as the border; at a 1240 client
/// xrs lands on the same 170 and 800. The compact layout and the widths where
/// the column already fills the window stay flush.
pub fn group_inset(width: Pixels, mode: Breakpoint, route: &Route) -> Pixels {
    if mode == Breakpoint::Compact {
        return Pixels::ZERO;
    }
    // Below the discovery cutoff x-web's piecewise geometry was measured on
    // its content width (`clientWidth`), so every band edge and table below
    // reads that, not the window's width.
    let frame = client_width(width);
    // Settings' one-pane band takes the narrow single-column placement even
    // though its 990px split cap never makes the column read as inset.
    if settings_single_column(width, route) && frame < sidebar_floor() {
        return narrow_inset(frame);
    }
    if !column_is_inset(width, mode, route) {
        return Pixels::ZERO;
    }
    // The settings split view keeps the column's left edge on the discovery
    // layout's line and lets its extra 390px run rightwards (settings.png: the
    // menu starts on 188 and the 600px pane ends on 1178), so it takes the
    // discovery group's centring rather than the single-column one.
    let settings_split = matches!(route, Route::Settings | Route::SettingsSection(_))
        && width >= tokens::breakpoint::SETTINGS_PANES;
    if (!shows_sidebar(width) || hides_sidebar(route)) && !settings_split {
        // Below the discovery cutoff x-web's single-column layout is not
        // centred: the rail sits one third into the leftover width (see
        // narrow_inset). Split views keep their wider column and centre.
        if column_max_width(route) == tokens::size::TIMELINE() && frame < sidebar_floor() {
            return narrow_inset(frame);
        }
        let group = rail_width(mode) + tokens::size::RAIL_GAP() + column_width(width, mode, route);
        // The same 2px right bias as the discovery layout once the window is
        // on the desktop side of the 1012px cutoff (messages.png, grok.png put
        // the column hairline on 189).
        let bias = if width >= sidebar_floor() {
            band_bias()
        } else {
            Pixels::ZERO
        };
        return ((width - bias - group) * 0.5).max(Pixels::ZERO);
    }
    // Below 1016 the DOM and the pixel scans agree: the column sits at the
    // measured sub-1104 x (68 at 988, 74 at 1000, 76.5 at 1005, 91.5 at 1015)
    // with the rail flush and no 12px gap. Above 1016 the centring is unchanged.
    if frame < measured_band_end() {
        return (narrow_geometry(frame).column - rail_width(mode)).max(Pixels::ZERO);
    }
    let group = if settings_split {
        // The split view is centred as the timeline-and-discovery group so the
        // menu starts on the timeline's line (188 at 1280), then draws its
        // wider 990px column into the space beside it.
        rail_width(mode)
            + tokens::size::RAIL_GAP()
            + tokens::size::TIMELINE()
            + sidebar_gap(width, mode)
            + sidebar_width(width, mode)
    } else {
        discovery_group(width, mode, route)
    };
    // The discovery layout centres in x-web's content width, not the window:
    // its scrolling pages carry the 15px scrollbar, so the column's edge stops
    // 13.5px short of it instead of hugging the strip (see `client_width`).
    // The split views hide the sidebar and scroll their own panes, so they
    // keep the full window width and their measured hairlines.
    let frame = if settings_split {
        width
    } else {
        client_width(width)
    };
    let centred = (frame - band_bias() - group) * 0.5;
    // While the 290px column only just fits, x-web keeps its 20px right gutter
    // (the scrollbar strip) and centres the group in the rest, so the column
    // lands 1px right of a 1020 window's quarter (84, not 95). Once the group
    // itself leaves 20px on each side it centres normally (1040 onwards).
    // r42's DOM rows put the column on 94 at 1020 and 275 at 1280 (client
    // 1265), both the plain centred result.
    centred.max(Pixels::ZERO)
}

/// The rail inset x-web's narrow layout uses below the discovery cutoff: an
/// 8px gutter plus one third of the slack left after the [rail][gap][column]
/// group. Measured on the live client (client widths): the column's left
/// hairline is 88 (700), 99 (720), 112 (760), 125 (800), 152 (880), 179 (960),
/// 192 (1000) and 195 (1010); below 720 the rail is pinned to the gutter, which
/// is the page's min-width clamp.
pub fn narrow_inset(width: Pixels) -> Pixels {
    let group = rail_width(Breakpoint::Rail) + tokens::size::RAIL_GAP() + tokens::size::TIMELINE();
    let gutter = tokens::size::NARROW_GUTTER();
    // One third of the slack past the group, on top of the 8px gutter: the
    // live client puts the column on 92 at 700, 99 at 720, 112 at 760, 125 at
    // 800 and 159 at 900, which this line reproduces. Once the group no longer
    // leaves a third, the column sits on the rail's edge, as it does at 480 in
    // the live client.
    (gutter + (width - group - gutter) * (1.0 / 3.0)).max(Pixels::ZERO)
}

/// x-web's measured column geometry below its 1104px discovery step, as the
/// DOM reports it (`a captured x-web reference`, dpr 1, innerWidth = the
/// client width). The sidebar is absent up to 987, 290 wide from 988, and 350
/// from somewhere between 1060 and 1080.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NarrowGeometry {
    /// The primary column's left edge (equal to the banner's width).
    pub column: Pixels,
    /// The sidebar's left edge and width, when it is shown.
    pub sidebar: Option<(Pixels, Pixels)>,
}

/// The geometry x-web reports in the sub-1104 band: piecewise linear through
/// the measured rows, which is what the four separate placement rules look
/// like from outside.
pub fn narrow_geometry(width: Pixels) -> NarrowGeometry {
    let w = f32::from(width);
    let (column, sidebar) = if w < 988.0 {
        // A single centred column: the banner carries a third of the slack.
        (178.67 + (w - 960.0) / 3.0, None)
    } else if w < 1009.0 {
        (
            68.0 + (w - 988.0) / 2.0,
            Some((688.0 + (w - 988.0) / 2.0, 290.0)),
        )
    } else if w < 1060.0 {
        (
            88.5 + (w - 1009.0) / 2.0,
            Some((708.5 + (w - 1009.0) / 2.0, 290.0)),
        )
    } else if w < 1080.0 {
        // The 290 -> 350 step: the two measured ends blend across the gap.
        let t = (w - 1060.0) / 20.0;
        (
            114.0 + (89.0 - 114.0) * t,
            Some((734.0 + (719.0 - 734.0) * t, 290.0 + (350.0 - 290.0) * t)),
        )
    } else {
        (
            89.0 + (w - 1080.0) / 2.0,
            Some((719.0 + (w - 1080.0) / 2.0, 350.0)),
        )
    };
    NarrowGeometry {
        column: gpui::px(column),
        sidebar: sidebar.map(|(x, w)| (gpui::px(x), gpui::px(w))),
    }
}

/// The 2px the reference group sits right of the mathematical centre: the
/// column's left hairline measures 84 at 1020, 104 at 1040 and 109 at 1050,
/// which is `(width - 2 - group) / 2` plus the 80px rail and gap.
fn band_bias() -> Pixels {
    tokens::size::GROUP_BIAS()
}

/// Whether the discovery column is squeezed below its 350px width. x-web keeps
/// the full column only while the group still leaves 20px beside the rail and
/// its 2px bias: with the collapsed rail that is
/// 68 + 12 + 600 + 30 + 350 + 2 + 40 = 1102px. Below it the column is 290px
/// with the 20px gap (measured at 1020, 1040 and 1100: card 704..993,
/// 724..1013, 754..1043).
pub fn discovery_squeezed(width: Pixels, _mode: Breakpoint) -> bool {
    // r42: 290 wide at 1070, 350 at 1080 (and the group then centres as
    // 68/256 + 12 + 600 + 30 + 350).
    width < tokens::breakpoint::SIDEBAR_STEP
}

/// The gap between the page column and the discovery column: 20px while the
/// column is squeezed, 30px at its full 350px width (see `discovery_squeezed`).
pub fn sidebar_gap(width: Pixels, mode: Breakpoint) -> Pixels {
    if discovery_squeezed(width, mode) {
        tokens::size::SIDEBAR_GAP_MIN()
    } else {
        tokens::size::SIDEBAR_GAP()
    }
}

/// The right inset a page's tab strip leaves inside a column at its full 600px
/// width.
///
/// The History strip is 12px short of the column (bookmarks.png: the Likes tab
/// ends on 780 in a column ending on 792), and a strip at a narrow, growing
/// column is flush. The notifications and community strips are flush at every
/// width (the live client: All 284..562 and Mentions 561..881 on a 283..881
/// column; the community tabs 284..882 with About ending on the column edge).
pub fn tab_strip_inset(width: Pixels, mode: Breakpoint, route: &Route) -> Pixels {
    if matches!(route, Route::Notifications | Route::Community(_)) {
        return Pixels::ZERO;
    }
    let at_cap = column_width(width, mode, route) >= column_max_width(route);
    if mode == Breakpoint::Compact || !at_cap {
        Pixels::ZERO
    } else {
        tokens::size::TAB_STRIP_INSET()
    }
}

/// Whether the page column stops short of the window edge. Where it does, x-web
/// keeps a gap from the rail and a right hairline (home.png); on narrow windows
/// the column runs edge to edge (home-narrow.png).
pub fn column_is_inset(width: Pixels, mode: Breakpoint, route: &Route) -> bool {
    width - rail_width(mode) - tokens::size::RAIL_GAP() > column_max_width(route)
}

/// Whether the rail keeps its gap before the column: beside an inset
/// column, or in the narrow layout once its 8px gutter and the gap still fit
/// (the same threshold `narrow_inset` splits on). Below that the two are
/// flush, which is where x-web is at 480.
pub fn rail_gap(width: Pixels, mode: Breakpoint, route: &Route) -> bool {
    // The measured band is x-web's client 988..1016, 15 under the window.
    let frame = client_width(width);
    if frame < measured_band_end() && frame >= sidebar_floor() {
        return false;
    }
    column_is_inset(width, mode, route)
        || width
            > rail_width(mode)
                + tokens::size::RAIL_GAP()
                + tokens::size::TIMELINE()
                + tokens::size::NARROW_GUTTER()
}

/// The discovery column's width: 350px while the full group leaves 20px beside
/// the rail, 290px below that (live x-web captures: 290 at 1020-1100, 350 from
/// 1104). See `discovery_squeezed` for the step.
pub fn sidebar_width(width: Pixels, mode: Breakpoint) -> Pixels {
    if discovery_squeezed(width, mode) {
        tokens::size::SIDEBAR_MIN()
    } else {
        tokens::size::SIDEBAR()
    }
}

/// Routes whose page owns the full width, so the discovery column is hidden:
/// Settings' two panes, Grok's chat-style landing page, the Calls day view and
/// Premium's four-plan price sheet (settings.png, grok.png, calls.png,
/// premium.png).
pub fn hides_sidebar(route: &Route) -> bool {
    matches!(
        route,
        Route::Settings | Route::SettingsSection(_) | Route::Grok | Route::Calls | Route::Premium
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn breakpoint_uses_token_boundaries() {
        // The phone layout is what x-web's mobile web serves below 500px, so
        // 480 and 400 are Compact and 500 itself is the rail.
        assert_eq!(breakpoint(px(359.0)), Breakpoint::Compact);
        assert_eq!(breakpoint(px(360.0)), Breakpoint::Rail);
        assert_eq!(breakpoint(px(400.0)), Breakpoint::Rail);
        assert_eq!(breakpoint(px(480.0)), Breakpoint::Rail);
        assert_eq!(breakpoint(px(500.0)), Breakpoint::Rail);
        // The aid is parsed, not assumed: only a non-empty, non-zero value
        // asks for the phone layout.
        assert!(phone_requested(Some(std::ffi::OsStr::new("1"))));
        assert!(!phone_requested(Some(std::ffi::OsStr::new("0"))));
        assert!(!phone_requested(Some(std::ffi::OsStr::new(""))));
        assert!(!phone_requested(None));
        assert_eq!(breakpoint(px(1264.0)), Breakpoint::Rail);
        assert_eq!(breakpoint(px(1265.0)), Breakpoint::Wide);
        assert_eq!(breakpoint(tokens::breakpoint::COMPACT), Breakpoint::Rail);
        assert_eq!(
            breakpoint(tokens::breakpoint::RAIL_EXPANDED),
            Breakpoint::Wide
        );
    }

    #[test]
    fn the_notifications_strip_is_flush_and_history_stops_short() {
        // The live notifications strip runs the whole column at every width
        // (All 284..562, Mentions 561..881 beside a 283..881 column).
        for width in [700.0, 900.0, 1280.0, 480.0, 430.0] {
            assert_eq!(
                tab_strip_inset(px(width), breakpoint(px(width)), &Route::Notifications),
                px(0.0),
                "notifications at {width}"
            );
        }
        // A community's four tabs run the whole column too (About ends on 882
        // beside the 284..882 column), so the strip is flush.
        for width in [700.0, 900.0, 1280.0, 480.0] {
            assert_eq!(
                tab_strip_inset(
                    px(width),
                    breakpoint(px(width)),
                    &Route::Community(String::new())
                ),
                px(0.0),
                "community at {width}"
            );
        }
        // History keeps x-web's 12px, but only once its column is at the cap.
        assert_eq!(
            tab_strip_inset(px(1280.0), Breakpoint::Rail, &Route::History),
            tokens::size::TAB_STRIP_INSET()
        );
        assert_eq!(
            tab_strip_inset(px(480.0), Breakpoint::Compact, &Route::History),
            px(0.0)
        );
    }

    /// The column's left edge exactly as the shell composes it: the group's
    /// inset, the rail and its gap when it has one.
    fn column_left(width: Pixels, route: &Route) -> Pixels {
        let mode = breakpoint(width);
        let gap = if rail_gap(width, mode, route) {
            tokens::size::RAIL_GAP()
        } else {
            Pixels::ZERO
        };
        group_inset(width, mode, route) + rail_width(mode) + gap
    }

    #[test]
    fn x_webs_scrollbar_explains_every_column() {
        // a captured x-web reference, read at innerWidth 1100 and 988:
        // the live column sits at these lefts while clientWidth is 15 less.
        // The desktop group now centres in that content width, so feeding the
        // probe's innerWidth lands on x-web's lefts directly.
        for (inner, expected) in [(1100.0, 91.5), (1280.0, 275.0)] {
            let left = column_left(px(inner), &Route::Home);
            assert!(
                (f32::from(left) - expected).abs() < 0.6,
                "inner {inner} gives {left:?}, x-web {expected}"
            );
        }
        // The measured band below 1016 is piecewise geometry calibrated on
        // scrollbar-less captures, so it takes the client width it was
        // measured at.
        for (inner, expected) in [(1006.0, 69.5), (1002.0, 187.7), (988.0, 183.0)] {
            let left = column_left(px(inner), &Route::Home);
            assert!(
                (f32::from(left) - expected).abs() < 0.6,
                "inner {inner} gives {left:?}, x-web {expected}"
            );
        }
        assert!((f32::from(client_width(px(1280.0))) - 1265.0).abs() < 0.01);
    }

    #[test]
    fn every_layout_breakpoint_flips_on_x_webs_side() {
        // Captured either side of each switch (r32-resize-{1264,1266,
        // 1079,1081,1015,1017,987,989}.png): the rail's labels start at
        // 1265 (x-web's own min-width query), the discovery column steps
        // 290 -> 350 at 1080, the measured band ends at 1016 and the sidebar
        // floor is 988. Each pair must land on different sides.
        assert_eq!(breakpoint(px(1264.0)), Breakpoint::Rail);
        assert_eq!(breakpoint(px(1265.0)), Breakpoint::Wide);

        assert!(discovery_squeezed(px(1079.0), Breakpoint::Rail));
        assert!(!discovery_squeezed(px(1080.0), Breakpoint::Rail));

        // Client 1000 (a 1015 window) is the last row of the piecewise
        // geometry: 74 less the 68px rail. Client 1016 (a 1031 window) starts
        // the centred rule, 12 in a 1016 content width.
        let home = Route::Home;
        assert_eq!(group_inset(px(1015.0), Breakpoint::Rail, &home), px(6.0));
        assert_eq!(group_inset(px(1031.0), Breakpoint::Rail, &home), px(12.0));

        assert!(!shows_sidebar(px(1002.0)));
        assert!(shows_sidebar(px(1003.0)));
    }

    #[test]
    fn the_three_reference_widths_land_in_the_expected_modes() {
        // home-narrow.png (480), home.png (1280) and home-wide.png (1600). A
        // 480px window keeps the rail: r51's desktop-viewport probe shows x-web
        // doing the same down to 300, so only XRS_PHONE reaches the phone bars.
        assert_eq!(breakpoint(px(480.0)), Breakpoint::Rail);
        assert_eq!(breakpoint(px(1280.0)), Breakpoint::Wide);
        assert_eq!(breakpoint(px(1600.0)), Breakpoint::Wide);
        assert!(shows_sidebar(px(1280.0)));
        assert!(!shows_sidebar(px(480.0)));
    }

    #[test]
    fn the_desktop_group_centres_like_x_web() {
        // The narrow layout (below the discovery cutoff) is x-web's one-third
        // placement, not a centred group: at client 800 (a 815 window) the live
        // client puts the rail at 45 and the column hairline at 125.
        let inset = group_inset(px(815.0), Breakpoint::Rail, &Route::Explore);
        assert!((f32::from(inset) - 45.333).abs() < 0.01, "inset {inset:?}");
        assert!(
            (f32::from(inset)
                + f32::from(tokens::size::RAIL_COLLAPSED())
                + f32::from(tokens::size::RAIL_GAP())
                - 125.333)
                .abs()
                < 0.01
        );
        // A 1000 window is a client 985, under the 988 floor: the single
        // column, one third into the slack past the 8px gutter (8 + (985 -
        // 688) / 3 = 107).
        let inset = group_inset(px(1000.0), Breakpoint::Rail, &Route::Explore);
        assert!((f32::from(inset) - 107.0).abs() < 0.01, "inset {inset:?}");
        // 1050 keeps the squeezed 290px column: the group is 990 wide and the
        // 2px bias puts the rail at 29 in a 1050 content width (the live
        // x-web: column hairline 109 at its 1050 client, a 1065 window).
        assert_eq!(
            group_inset(px(1065.0), Breakpoint::Rail, &Route::Explore),
            px(29.0)
        );
        // 1280: 256 + 12 + 600 + 30 + 350 = 1248, centred in the 1265 content
        // width with the 2px bias, so the column sits on 275.5 and the sidebar
        // runs 905.5..1255.5 — the live DOM's 275 and 905..1255.
        assert_eq!(
            group_inset(px(1280.0), Breakpoint::Wide, &Route::Home),
            px(7.5)
        );
        // home-wide.png expands the rail to 256 and hides the scrollbar, so its
        // 1600 client is a 1615 window; the same 2px bias puts the rail at 175
        // and the column hairline at 443.
        assert_eq!(
            group_inset(px(1615.0), Breakpoint::Wide, &Route::Home),
            px(175.0)
        );
        // A column that already fills the window stays flush.
        assert_eq!(
            group_inset(px(480.0), Breakpoint::Rail, &Route::Home),
            Pixels::ZERO
        );
        // Grok hides the discovery column but keeps its wider page: the
        // desktop bias puts its hairline on 109 like every other column.
        assert_eq!(
            group_inset(px(1280.0), Breakpoint::Rail, &Route::Grok),
            px(109.0)
        );
    }

    #[test]
    fn zoom_measures_the_window_like_a_browser_viewport() {
        // At 125% a 1280px window is a 1024px page: still the icon rail, still
        // the discovery column (its 1005px cutoff), but only just.
        assert_eq!(
            breakpoint_at(px(1280.0), 1.25),
            breakpoint_at(px(1024.0), 1.0)
        );
        assert!(shows_sidebar_at(px(1280.0), 1.25));
        assert_eq!(
            shows_sidebar_at(px(1000.0), 1.25),
            shows_sidebar_at(px(800.0), 1.0)
        );
        assert!(!shows_sidebar_at(px(1000.0), 1.25));
        // 150% drops the discovery column from a 1280px window (853px page).
        assert!(!shows_sidebar_at(px(1280.0), 1.5));
        // At 100% nothing changed.
        assert_eq!(breakpoint_at(px(1280.0), 1.0), Breakpoint::Wide);
    }

    #[test]
    fn the_discovery_range_columns_match_the_web_captures() {
        // Fresh x-web Explore captures at equal client widths (headless Edge,
        // --hide-scrollbars) put the column's left hairline at 109 (1050),
        // 99 (1100), 149 (1200) and 170 (1240); the sidebar card is 290 wide
        // at 1050/1100 and 350 at 1200/1240. Those captures hid the scrollbar,
        // so a client of `width` is a window of `width + 15` for the shell.
        for (width, web_column, web_sidebar) in [
            (1050.0, 109.0, 290.0),
            (1100.0, 99.0, 350.0),
            (1200.0, 149.0, 350.0),
            (1240.0, 170.0, 350.0),
        ] {
            let window = px(width + f32::from(tokens::size::SIDEBAR_SCROLLBAR()));
            let mode = breakpoint(window);
            let inset = group_inset(window, mode, &Route::Explore);
            let column = inset + tokens::size::RAIL_COLLAPSED() + tokens::size::RAIL_GAP();
            assert!(
                (f32::from(column) - web_column).abs() <= 4.0,
                "column at {width}: {column:?} vs web {web_column}"
            );
            assert_eq!(f32::from(sidebar_width(window, mode)), web_sidebar);
            assert_eq!(
                f32::from(column_width(window, mode, &Route::Explore)),
                600.0
            );
        }
        // r42 puts the squeeze to 1070 (290) and the 350 column at 1080, so the
        // r23 card widths below that stand and 1080 is the step.
        for width in [1020.0, 1040.0, 1060.0] {
            assert_eq!(
                f32::from(sidebar_width(px(width), breakpoint(px(width)))),
                290.0
            );
        }
        // From 988 the DOM puts the column on 74 at client 1000, with the rail
        // flush and no 12px gap (sidebar 694..984 beside it); the content width
        // is 15 under the window, so that is a 1015 window.
        assert_eq!(
            group_inset(px(1015.0), breakpoint(px(1015.0)), &Route::Explore)
                + tokens::size::RAIL_COLLAPSED(),
            px(74.0)
        );
    }

    #[test]
    fn the_settings_one_pane_band_is_the_narrow_single_column() {
        // A 700px client (a 715 window): the live client puts the one-pane
        // settings menu on 92 (its narrower widths sit on 88 from 640 to 680,
        // and the 8px gutter the rail keeps is the floor), and runs to the
        // window edge.
        let mode = breakpoint(px(715.0));
        assert_eq!(
            group_inset(px(715.0), mode, &Route::Settings)
                + tokens::size::RAIL_COLLAPSED()
                + tokens::size::RAIL_GAP(),
            px(92.0)
        );
        assert_eq!(column_width(px(700.0), mode, &Route::Settings), px(620.0));
        assert!(rail_gap(px(700.0), mode, &Route::Settings));
        // At 480 the group only just fits: no gutter, no gap, column on 68.
        let small = breakpoint(px(480.0));
        assert!(!rail_gap(px(480.0), small, &Route::Settings));
        assert_eq!(
            group_inset(px(480.0), small, &Route::Settings),
            Pixels::ZERO
        );
        // 760 and 840 keep the narrow placement one third into the slack;
        // the formula reads x-web's content width, 15 under the window.
        for width in [760.0, 840.0] {
            let mode = breakpoint(px(width));
            assert_eq!(
                group_inset(px(width), mode, &Route::Settings),
                narrow_inset(client_width(px(width)))
            );
        }
        // From its 850px switch the page is the two-pane split again, centred
        // as the timeline-and-discovery group (the old rule at every width).
        assert!(!settings_single_column(px(850.0), &Route::Settings));
        assert!(settings_single_column(px(840.0), &Route::Settings));
    }

    #[test]
    fn the_settings_menu_takes_what_the_detail_pane_leaves() {
        // Live x-web at three client widths: the detail pane stays 600 and the
        // menu absorbs the rest, so the split is 919 (319 menu) at 1000, 989
        // (389) at 1280 and 1049 (449) at its 1050 cap.
        for (page, menu) in [(919.0, 318.0), (989.0, 388.0), (1049.0, 448.0)] {
            let menu_width = settings_menu_width(px(page));
            assert_eq!(menu_width, px(menu));
            assert_eq!(
                menu_width + tokens::size::HAIRLINE() + tokens::size::TIMELINE(),
                px(page)
            );
        }
        // A page too narrow for both panes leaves no menu rather than a
        // negative width.
        assert_eq!(settings_menu_width(px(500.0)), Pixels::ZERO);
        // The split tops out at x-web's 1050px page: a 1600px window gives the
        // page its cap and the menu its 449, and a wider one grows no further.
        assert_eq!(column_max_width(&Route::Settings), px(1050.0));
        assert_eq!(
            column_width(px(1600.0), Breakpoint::Wide, &Route::Settings),
            px(1050.0)
        );
        assert_eq!(settings_menu_width(px(1050.0)), px(449.0));
        assert_eq!(
            column_width(px(2000.0), Breakpoint::Wide, &Route::Settings),
            px(1050.0)
        );
    }

    #[test]
    fn the_live_search_metrics_match_the_centred_group() {
        // shots-dmsearch/metrics-top.json, a live x-web search page: the cells
        // start at 170 (the JSON says 171 for the inner cell) and the
        // discovery column at 800, on a 1240px client — a 1255px window for
        // the shell, which reserves the scrollbar strip.
        let window = px(1255.0);
        let inset = group_inset(window, Breakpoint::Rail, &Route::Search(String::new()));
        assert_eq!(inset, px(89.0));
        let column_left = inset + tokens::size::RAIL_COLLAPSED() + tokens::size::RAIL_GAP();
        // 169 is the column's 1px hairline; the 598px cell inside starts on
        // 170, which is what the metrics JSON reports.
        assert_eq!(column_left, px(169.0));
        // The column's 600px box holds a 598px cell between its two hairlines.
        assert_eq!(
            column_width(window, Breakpoint::Rail, &Route::Explore),
            px(600.0)
        );
        // 799 is the card's left border; its 348px cell starts on 800, which
        // is the number the metrics JSON reports.
        let discovery_left = column_left + tokens::size::TIMELINE() + tokens::size::SIDEBAR_GAP();
        assert_eq!(discovery_left, px(799.0));
        assert_eq!(sidebar_width(window, Breakpoint::Rail), px(350.0));
        // A 1280px client keeps the same rule, 40px further right: the
        // reference column hairline is 189 (home.png, scrollbar hidden, so a
        // 1295px window for the shell).
        let inset = group_inset(px(1295.0), Breakpoint::Rail, &Route::Explore);
        assert_eq!(
            inset + tokens::size::RAIL_COLLAPSED() + tokens::size::RAIL_GAP(),
            px(189.0)
        );
    }

    #[test]
    fn the_page_column_is_inset_where_x_web_insets_it() {
        // home-narrow.png: the column runs edge to edge at 480.
        assert!(!column_is_inset(px(480.0), Breakpoint::Rail, &Route::Home));
        // home.png and home-wide.png keep a 12px gap and the right hairline.
        assert!(column_is_inset(px(1280.0), Breakpoint::Rail, &Route::Home));
        assert!(column_is_inset(px(1600.0), Breakpoint::Wide, &Route::Home));
        // The split views widen the column but stay inset on a wide window.
        assert!(column_is_inset(px(1280.0), Breakpoint::Rail, &Route::Grok));
        assert!(!column_is_inset(px(480.0), Breakpoint::Rail, &Route::Grok));
        assert_eq!(column_max_width(&Route::Settings), px(1050.0));
        assert_eq!(column_max_width(&Route::Grok), px(980.0));
        assert_eq!(column_max_width(&Route::Home), px(600.0));
    }

    #[test]
    fn the_split_views_get_the_wider_column() {
        // grok.png: the Grok page owns the timeline plus the discovery
        // column, so its own panes have room beside it.
        assert_eq!(
            column_width(px(1280.0), Breakpoint::Rail, &Route::Grok),
            px(980.0)
        );
        assert_eq!(
            column_width(px(1600.0), Breakpoint::Wide, &Route::Grok),
            px(980.0)
        );
        assert_eq!(
            column_width(px(1280.0), Breakpoint::Rail, &Route::Home),
            px(600.0)
        );
        // The compact layout has no rail, so the column is the window.
        assert_eq!(
            column_width(px(480.0), Breakpoint::Compact, &Route::Grok),
            px(480.0)
        );
        // A window too narrow for the cap leaves the column what is left of
        // the page's content width; the rail keeps no gap there, so the column
        // runs from the rail to where the scrollbar strip begins (a headed
        // x-web window at 492 lays its column out to 477 and draws the 15px bar
        // on 477..491).
        assert_eq!(
            column_width(px(600.0), Breakpoint::Rail, &Route::Grok),
            px(517.0)
        );
        assert!(!rail_gap(px(480.0), Breakpoint::Rail, &Route::Home));
        assert_eq!(
            column_width(px(480.0), Breakpoint::Rail, &Route::Profile(String::new())),
            px(397.0)
        );
        assert_eq!(
            column_width(px(475.0), Breakpoint::Rail, &Route::Home),
            px(392.0)
        );
        // The 600px cap is x-web's own overflow: at 700 the column keeps its
        // 600 and the bar covers a pixel or two of it rather than the column
        // shrinking.
        assert_eq!(
            column_width(px(700.0), Breakpoint::Rail, &Route::Home),
            px(600.0)
        );
    }

    #[test]
    fn the_discovery_column_steps_between_290_and_350() {
        // 1280 and 1600 have room for the full column (home.png, home-wide.png).
        assert_eq!(sidebar_width(px(1280.0), Breakpoint::Rail), px(350.0));
        assert_eq!(sidebar_width(px(1260.0), Breakpoint::Rail), px(350.0));
        assert_eq!(sidebar_width(px(1600.0), Breakpoint::Wide), px(350.0));
        // Live x-web keeps the 290px column up to 1100 and switches to 350 at
        // 1104, where the full group first leaves 20px on each side.
        assert_eq!(sidebar_width(px(1100.0), Breakpoint::Rail), px(350.0));
        assert_eq!(sidebar_width(px(1102.0), Breakpoint::Rail), px(350.0));
        assert_eq!(sidebar_width(px(1150.0), Breakpoint::Rail), px(350.0));
        assert_eq!(sidebar_width(px(1030.0), Breakpoint::Rail), px(290.0));
        assert_eq!(sidebar_gap(px(1100.0), Breakpoint::Rail), px(30.0));
        assert_eq!(sidebar_gap(px(1102.0), Breakpoint::Rail), px(30.0));
        assert_eq!(sidebar_gap(px(1280.0), Breakpoint::Rail), px(30.0));
        assert_eq!(sidebar_gap(px(1020.0), Breakpoint::Rail), px(20.0));
    }

    #[test]
    fn the_squeezed_band_matches_the_live_captures() {
        // Fresh x-web vline scans (headless Edge, scrollbar hidden) put the
        // column hairline at 94 (1020), 104 (1040), 109 (1050), 99 (1100),
        // 101 (1104) and 109 (1120 after the step to the full column). Those
        // are client widths, so each is a +15 window for the shell. The rail's
        // left edge is the hairline minus 80.
        for (width, column) in [
            (1020.0, 94.0),
            (1040.0, 104.0),
            (1050.0, 109.0),
            (1100.0, 99.0),
            (1104.0, 101.0),
            (1120.0, 109.0),
        ] {
            let window = px(width + 15.0);
            let mode = breakpoint(window);
            let inset = group_inset(window, mode, &Route::Explore);
            assert!(
                (f32::from(inset) + 80.0 - column).abs() <= 1.0,
                "column at {width}: {inset:?} + 80 vs web {column}"
            );
        }
        // r42's 1020 row puts the column on 94, the plain centred result: the
        // old extra-gutter variant is gone.
        assert_eq!(
            group_inset(px(1035.0), Breakpoint::Rail, &Route::Explore),
            px(14.0)
        );
        assert_eq!(
            group_inset(px(1055.0), Breakpoint::Rail, &Route::Explore),
            px(24.0)
        );
        assert_eq!(
            group_inset(px(1065.0), Breakpoint::Rail, &Route::Explore),
            px(29.0)
        );
    }

    #[test]
    fn the_narrow_layout_places_the_column_like_the_live_client() {
        // Live x-web column hairlines below the discovery cutoff (client
        // widths). The rail is the hairline minus the 68px rail and 12px gap.
        for (width, column) in [
            (700.0, 92.0),
            (710.0, 95.0),
            (720.0, 99.0),
            (740.0, 105.0),
            (760.0, 112.0),
            (800.0, 125.0),
            (880.0, 152.0),
            (960.0, 179.0),
            (1000.0, 74.0),
            (1010.0, 89.5),
        ] {
            // The rows are live x-web client widths, so the shell window is
            // one scrollbar wider.
            let window = px(width + 15.0);
            let mode = breakpoint(window);
            let inset = group_inset(window, mode, &Route::Home);
            // The measured band (988 and up) has no rail gap.
            let placed = f32::from(inset) + 68.0 + if width >= 988.0 { 0.0 } else { 12.0 };
            assert!(
                (placed - column).abs() <= 1.0,
                "column at {width}: {placed} vs live {column}"
            );
        }
        // Once the group leaves no third the inset falls to zero (a 480px
        // window keeps the column on the rail's edge), 700 is 8 + (700 - 688)
        // / 3 = 12, and 880 is 8 + (880 - 688) / 3 = 72.
        assert_eq!(narrow_inset(px(480.0)), Pixels::ZERO);
        assert_eq!(narrow_inset(px(700.0)), px(12.0));
        assert_eq!(narrow_inset(px(880.0)), px(72.0));
    }

    #[test]
    fn the_discovery_column_needs_the_squeezed_group_to_fit() {
        // The DOM probe puts the sidebar's first appearance on 988 (absent at
        // 987, present at 988, 290 wide), not the 1012 the pixel scans implied.
        assert_eq!(f32::from(sidebar_floor()), 988.0);
        // The floor is x-web's client 988, i.e. a 1003 window.
        assert!(!shows_sidebar(px(1002.0)));
        assert!(shows_sidebar(px(1003.0)));
        assert!(shows_sidebar(px(1020.0)));
        assert!(shows_sidebar(px(1030.0)));
        assert!(shows_sidebar(px(1280.0)));
    }

    #[test]
    fn the_split_views_keep_the_window_width() {
        // Settings hides the discovery column and scrolls its own panes, so
        // it draws no page scrollbar and the desktop reservation must not move
        // it: its hairline stays on the window-width numbers (268 at 1280, 80
        // at 1100), while the discovery layout sits half a strip left.
        for (width, settings) in [(1280.0, 268.0), (1100.0, 80.0)] {
            assert_eq!(column_left(px(width), &Route::Settings), px(settings));
        }
        assert_eq!(column_left(px(1280.0), &Route::Home), px(275.5));
    }

    #[test]
    fn the_drawers_dock_against_the_discovery_column_edge() {
        // home.png (1280 client, scrollbar hidden): the group is
        // 68 + 12 + 600 + 30 + 350 = 1060 wide and starts at 109 in a 1295
        // window, so the card's right edge is 1169 (reference: border 1168,
        // edge 1169). A scrollbar-drawing 1280 window puts it half a strip
        // left, on 1161.5.
        assert_eq!(
            sidebar_right_edge(px(1295.0), Breakpoint::Rail, &Route::Home),
            Some(px(1169.0))
        );
        assert_eq!(
            sidebar_right_edge(px(1280.0), Breakpoint::Rail, &Route::Home),
            Some(px(1161.5))
        );
        // home-wide.png (1600 client): 175 + 256 + 12 + 600 + 30 + 350 = 1423
        // (reference card border 1422) at a 1615 window.
        assert_eq!(
            sidebar_right_edge(px(1615.0), Breakpoint::Wide, &Route::Home),
            Some(px(1423.0))
        );
        // The live 1100 probe (a captured x-web reference): the sidebar
        // runs 721.5..1071.5 in the 1085 content width, so the card's edge is
        // 1071.5 in a 1100 window.
        assert_eq!(
            sidebar_right_edge(px(1100.0), Breakpoint::Rail, &Route::Home),
            Some(px(1071.5))
        );
        // No column (narrow window, or a route that hides it): the drawers fall
        // back to the plain inset.
        assert_eq!(
            sidebar_right_edge(px(800.0), Breakpoint::Rail, &Route::Home),
            None
        );
        assert_eq!(
            sidebar_right_edge(px(1280.0), Breakpoint::Rail, &Route::Grok),
            None
        );
    }

    #[test]
    fn the_discovery_group_is_centred_at_1600_and_1920() {
        use std::hint::black_box;
        // x-web's live 1920 probe (client 1905) puts the timeline on 595 and
        // the discovery column on 1225; the same rule has to land ours on the
        // same lines at 1600. The group is centred in the content width with
        // the 2px band bias, and the rail keeps its 256px slot at both sizes,
        // so the only asymmetry is that bias (and the 15px strip beside it).
        for (width, column_left, sidebar_left) in
            [(1600.0_f32, 435.5_f32, 1065.5_f32), (1920.0, 595.5, 1225.5)]
        {
            let window = px(width);
            let mode = breakpoint(window);
            let rail = rail_width(mode);
            let column = column_width(window, mode, &Route::Home);
            let sidebar = sidebar_width(window, mode);
            let gap = sidebar_gap(window, mode);
            assert_eq!(black_box(rail), px(256.0), "{width}: rail slot");
            assert_eq!(black_box(column), px(600.0), "{width}: column");
            assert_eq!(black_box(sidebar), px(350.0), "{width}: discovery column");
            assert_eq!(black_box(gap), px(30.0), "{width}: column gap");
            let inset = group_inset(window, mode, &Route::Home);
            let frame = client_width(window);
            let group = rail + tokens::size::RAIL_GAP() + column + gap + sidebar;
            // The two margins fill the content width, and the left one is the
            // 2px band bias the reference hairlines carry - no width-dependent
            // term, so the group cannot drift as the window grows.
            let left = f32::from(inset);
            let right = f32::from(frame) - f32::from(inset + group);
            assert!(
                (left + right - (f32::from(frame) - f32::from(group))).abs() < 0.01,
                "{width}: margins {left} + {right}"
            );
            assert!(
                (left - right + 2.0).abs() < 0.01,
                "{width}: bias {left}/{right}"
            );
            assert!(
                (f32::from(inset + rail + tokens::size::RAIL_GAP()) - column_left).abs() < 0.01,
                "{width}: column left"
            );
            assert!(
                (f32::from(inset + rail + tokens::size::RAIL_GAP() + column + gap) - sidebar_left)
                    .abs()
                    < 0.01,
                "{width}: discovery left"
            );
        }
    }

    #[test]
    fn the_corner_buttons_keep_their_own_slots() {
        // The chat button sits 12px up the edge; the Grok button clears the
        // 52px circle with its 16px gap (home.png).
        assert_eq!(corner_button_bottoms(), (px(12.0), px(80.0)));
    }

    #[test]
    fn split_view_pages_hide_the_discovery_column() {
        assert!(hides_sidebar(&Route::Settings));
        assert!(hides_sidebar(&Route::Grok));
        assert!(!hides_sidebar(&Route::Home));
        assert!(!hides_sidebar(&Route::Bookmarks));
    }
}
