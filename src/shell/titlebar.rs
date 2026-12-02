//! Client-side window decorations: the drag strip and caption buttons.
//!
//! The window is created with a transparent titlebar (`appears_transparent` in
//! `main.rs`), so Windows draws no caption of its own. This strip supplies one:
//! a drag surface plus minimize, maximize/restore and close buttons. Each area
//! is marked with a [`WindowControlArea`], which the platform maps to a
//! `WM_NCHITTEST` result, so dragging, snapping, double-click maximize and the
//! three buttons stay native behaviour rather than app listeners.

use crate::ui::{
    icons::{Icon, icon_el},
    theme::Pal,
    tokens,
};
use gpui::{
    IntoElement, ParentElement, Styled, Window, WindowControlArea, div,
    prelude::{FluentBuilder, InteractiveElement, StatefulInteractiveElement},
};

/// Group that carries the close button's red hover wash to its glyph.
const CLOSE_GROUP: &str = "titlebar-close";

/// A caption button: its stable id, glyph and platform control area.
#[derive(Clone, Copy)]
struct Caption {
    id: &'static str,
    icon: Icon,
    area: WindowControlArea,
    is_close: bool,
}

/// # Zoom
///
/// The strip and its buttons are token-sized, so at any page zoom the hit areas
/// scale with the UI: the drag area takes the leftover width, each caption
/// button is `CAPTION_BUTTON` wide by `TITLEBAR` tall, and Windows maps the
/// attached `WindowControlArea`s to `HTCAPTION`/`HTMINBUTTON`/`HTMAXBUTTON`/
/// `HTCLOSE` (gpui-pre-windows `events.rs:987-995`). Drag, snap,
/// double-click maximize and the three buttons therefore need no zoom maths of
/// their own; verified at 80% and 150%, where the caption glyph pitch measures
/// the scaled 46px `CAPTION_BUTTON` (37 and 69 px) and the buttons stay flush
/// with the window's right edge.
///
/// Draws the titlebar strip across the top of the shell.
///
/// The strip is painted at the app background colour and splits into a drag
/// area that fills the free width plus the three buttons, so the buttons are
/// siblings of the drag area rather than nested inside it: the platform returns
/// the first control area under the pointer, and a nested button would never
/// win over the strip that contains it.
pub fn titlebar(pal: Pal, window: &Window) -> impl IntoElement {
    div()
        .id("titlebar")
        .w_full()
        .h(tokens::size::TITLEBAR())
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .bg(pal.bg)
        .child(drag_area())
        .children(captions(window.is_maximized()).map(|caption| caption_button(caption, pal)))
}

fn captions(maximized: bool) -> [Caption; 3] {
    [minimize(), maximize(maximized), close()]
}

/// The empty part of the strip; the OS turns it into `HTCAPTION`.
fn drag_area() -> impl IntoElement {
    div()
        .id("titlebar-drag")
        .flex_1()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
}

fn minimize() -> Caption {
    Caption {
        id: "titlebar-minimize",
        icon: Icon::WindowMinimize,
        area: WindowControlArea::Min,
        is_close: false,
    }
}

fn maximize(is_maximized: bool) -> Caption {
    Caption {
        id: "titlebar-maximize",
        icon: if is_maximized {
            Icon::WindowRestore
        } else {
            Icon::WindowMaximize
        },
        area: WindowControlArea::Max,
        is_close: false,
    }
}

fn close() -> Caption {
    Caption {
        id: "titlebar-close",
        icon: Icon::WindowClose,
        area: WindowControlArea::Close,
        is_close: true,
    }
}

/// One caption button: its platform area and the glyph sitting on top.
///
/// The fills follow Windows 11: the minimize/maximize buttons take the theme's
/// hover wash and a darker press, while close turns Windows' red (#C42B1C) on
/// hover and a darker red (#8B1B12) while pressed, with the glyph going white.
fn caption_button(caption: Caption, pal: Pal) -> impl IntoElement {
    let press = tokens::with_alpha(pal.fg, tokens::alpha::WASH);
    // Windows owns the click on a caption area, so the pressed fill only shows
    // while gpui still sees the pointer down.
    let mut button = div()
        .id(caption.id)
        .w(tokens::size::CAPTION_BUTTON())
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(caption.area);
    button = if caption.is_close {
        button
            .group(CLOSE_GROUP)
            .hover(move |style| style.bg(tokens::color::CAPTION_CLOSE_HOVER))
            .active(move |style| style.bg(tokens::color::CAPTION_CLOSE_PRESSED))
    } else {
        button
            .hover(move |style| style.bg(pal.hover))
            .active(move |style| style.bg(press))
    };
    button.child(caption_glyph(caption, pal))
}

fn caption_glyph(caption: Caption, pal: Pal) -> impl IntoElement {
    icon_el(caption.icon, pal.fg, tokens::icon::CAPTION()).when(caption.is_close, |el| {
        el.group_hover(CLOSE_GROUP, |style| {
            style.text_color(tokens::color::ON_ACCENT)
        })
    })
}

#[cfg(test)]
mod tests {
    use crate::ui::icons::Icon;
    use crate::ui::tokens::size::{CAPTION_BUTTON_DIP, TITLEBAR_DIP};
    use gpui::WindowControlArea;

    use super::{captions, maximize, minimize};

    #[derive(Debug, PartialEq, Eq)]
    enum Hit {
        Resize(i8, i8),
        Caption(WindowControlArea),
        Client,
    }

    // Model the handoff at 100% app zoom: GPUI gives its top resize band
    // priority over the titlebar; the other outer edges belong to Windows.
    // The client coordinates begin after the side frame, but at the outer top.
    fn hit((x, y): (i32, i32), dpi: i32, frame: i32, maximized: bool) -> Hit {
        let device = |dip| dip * dpi / 96;
        let (width, height) = (device(800), device(600));
        if !maximized {
            let edge_x = if x <= 0 { -1 } else { i8::from(x >= width - 1) };
            let edge_y = if y <= frame {
                -1
            } else {
                i8::from(y >= height)
            };
            if edge_x != 0 || edge_y != 0 {
                return Hit::Resize(edge_x, edge_y);
            }
        }
        if y >= device(TITLEBAR_DIP) {
            return Hit::Client;
        }
        let from_right = (width - 1 - x) / device(CAPTION_BUTTON_DIP);
        Hit::Caption(match from_right {
            0 => captions(maximized)[2].area,
            1 => captions(maximized)[1].area,
            2 => captions(maximized)[0].area,
            _ => WindowControlArea::Drag,
        })
    }

    #[test]
    fn caption_controls_and_resize_borders_keep_their_hit_regions_at_both_dpis() {
        use Hit::{Caption, Client, Resize};
        use WindowControlArea::{Close, Drag, Max, Min};

        for (dpi, frame, width, height, caption_y, first_button) in
            [(96, 8, 800, 600, 16, 662), (144, 12, 1200, 900, 24, 993)]
        {
            let middle = width / 2;
            let button = (width - first_button) / 3;
            for (point, expected) in [
                ((0, 0), Resize(-1, -1)),
                ((middle, frame), Resize(0, -1)),
                ((width - 1, 0), Resize(1, -1)),
                ((-1, height / 2), Resize(-1, 0)),
                ((width, height / 2), Resize(1, 0)),
                ((-1, height), Resize(-1, 1)),
                ((middle, height), Resize(0, 1)),
                ((width, height), Resize(1, 1)),
                ((first_button - 1, caption_y), Caption(Drag)),
                ((first_button, caption_y), Caption(Min)),
                ((first_button + button, caption_y), Caption(Max)),
                ((first_button + 2 * button, caption_y), Caption(Close)),
                ((middle, 2 * caption_y), Client),
            ] {
                assert_eq!(
                    hit(point, dpi, frame, false),
                    expected,
                    "{dpi} DPI at {point:?}"
                );
            }
            assert_eq!(hit((middle, frame), dpi, frame, true), Caption(Drag));
            assert_eq!(
                hit((first_button + button, 0), dpi, frame, true),
                Caption(Max)
            );
        }
    }

    #[test]
    fn hover_and_release_hit_the_same_caption_button_after_a_scale_change() {
        use Hit::{Caption, Resize};
        use WindowControlArea::{Close, Max, Min};

        // The Windows backend acts only when the button pressed and released
        // is the same. Recompute both hit tests using the new device geometry.
        let click = |down, up| match (down, up) {
            (Caption(pressed), Caption(released @ (Min | Max | Close))) if pressed == released => {
                Some(released)
            }
            _ => None,
        };
        for (dpi, frame, y, targets) in [
            (96, 8, 16, [685, 731, 777]),
            (144, 12, 24, [1027, 1096, 1165]),
            (96, 8, 16, [685, 731, 777]),
        ] {
            for (x, button) in targets.into_iter().zip([Min, Max, Close]) {
                let probe = |point| hit(point, dpi, frame, false);
                assert_eq!(probe((x, y)), Caption(button), "hover at {dpi} DPI");
                assert_eq!(click(probe((x, y)), probe((x + 1, y))), Some(button));
                assert_eq!(probe((x, frame)), Resize(0, -1));
                assert_eq!(click(probe((x, y)), probe((x, frame))), None);
            }
        }
    }

    #[test]
    fn the_maximize_and_restore_glyphs_both_keep_the_native_snap_target() {
        let normal = maximize(false);
        let maximized = maximize(true);
        assert!(matches!(normal.icon, Icon::WindowMaximize));
        assert!(matches!(maximized.icon, Icon::WindowRestore));
        assert!(matches!(normal.area, WindowControlArea::Max));
        assert!(matches!(maximized.area, WindowControlArea::Max));
        assert!(matches!(minimize().area, WindowControlArea::Min));
    }
}
