//! Keyboard stops for settings sections and the controls handled in xrs.

use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Div, FocusHandle, KeyBinding, Pixels, ScrollHandle, Stateful, Window,
    actions, canvas, prelude::*,
};

use crate::ui::{focus, focus_visible, theme::Pal, tokens};

use super::SettingsPage;

const CONTROL_CONTEXT: &str = "local-settings-control";

actions!(local_settings, [Activate, NextStop, PreviousStop]);

/// The order of the section menu and native settings controls.
#[derive(Clone, Copy)]
pub(super) enum Stop {
    Section(usize),
    Back,
    SignOut,
    DesktopNotifications,
    ConfirmationToasts,
    ReduceMotion,
    Autoplay,
    Theme(usize),
    Zoom(usize),
    Links,
}

impl Stop {
    fn index(self) -> isize {
        match self {
            Self::Section(index) => 100 + index.cast_signed(),
            Self::Back => 110,
            Self::SignOut => 120,
            Self::DesktopNotifications => 121,
            Self::ConfirmationToasts => 122,
            Self::ReduceMotion => 123,
            Self::Autoplay => 124,
            Self::Theme(index) => 125 + index.cast_signed(),
            Self::Zoom(index) => 129 + index.cast_signed(),
            Self::Links => 134,
        }
    }

    pub(super) fn focus(self, cx: &mut App) -> FocusHandle {
        let index = self.index();
        focus::handle(cx, &format!("local-settings-{index}"), index)
    }

    pub(super) fn for_toggle(id: &str) -> Option<Self> {
        match id {
            "notify-desktop" => Some(Self::DesktopNotifications),
            "show-toasts" => Some(Self::ConfirmationToasts),
            "reduce-motion" => Some(Self::ReduceMotion),
            "autoplay-videos" => Some(Self::Autoplay),
            "settings-open-links" => Some(Self::Links),
            _ => None,
        }
    }
}

/// A row's Enter, Space and pointer action share one handler.
pub(super) fn control(
    element: Stateful<Div>,
    stop: Stop,
    pal: Pal,
    pane: Option<&ScrollHandle>,
    cx: &mut Context<'_, SettingsPage>,
    activate: impl Fn(&mut SettingsPage, &mut Window, &mut Context<'_, SettingsPage>) + 'static,
) -> Stateful<Div> {
    let handle = stop.focus(cx);
    let activate = Rc::new(activate);
    let click = Rc::clone(&activate);
    let ring = tokens::shadow::inset_focus_ring(tokens::ring_color(pal.fg));
    element
        .relative()
        .track_focus(&handle)
        .key_context(CONTROL_CONTEXT)
        .focus_visible(move |style| style.shadow(ring))
        .on_click(cx.listener(move |page, _, window, cx| click(page, window, cx)))
        .on_action(cx.listener(move |page, _: &Activate, window, cx| {
            activate(page, window, cx);
            cx.stop_propagation();
        }))
        .on_action(|_: &NextStop, window, cx| step(window, cx, true))
        .on_action(|_: &PreviousStop, window, cx| step(window, cx, false))
        .when_some(pane.cloned(), |el, pane| el.child(reveal(handle, pane)))
}

fn step(window: &mut Window, cx: &mut App, forward: bool) {
    focus_visible::note_keyboard();
    if forward {
        window.focus_next(cx);
    } else {
        window.focus_prev(cx);
    }
    cx.stop_propagation();
}

fn reveal(focus: FocusHandle, scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if !focus.is_focused(window) || !focus_visible::ring_paints() {
                return;
            }
            let mut offset = scroll.offset();
            offset.y = (offset.y + reveal_delta(bounds, scroll.bounds()))
                .clamp(-scroll.max_offset().y, Pixels::ZERO);
            if offset != scroll.offset() {
                scroll.set_offset(offset);
                window.refresh();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}

fn reveal_delta(row: Bounds<Pixels>, pane: Bounds<Pixels>) -> Pixels {
    if row.top() < pane.top() {
        pane.top() - row.top()
    } else if row.bottom() > pane.bottom() {
        pane.bottom() - row.bottom()
    } else {
        Pixels::ZERO
    }
}

/// Settings controls claim these keys before Home's scroll actions.
pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Activate, Some(CONTROL_CONTEXT)),
        KeyBinding::new("space", Activate, Some(CONTROL_CONTEXT)),
        KeyBinding::new("tab", NextStop, Some(CONTROL_CONTEXT)),
        KeyBinding::new("shift-tab", PreviousStop, Some(CONTROL_CONTEXT)),
    ]);
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};

    use super::{Stop, reveal_delta};

    #[test]
    fn sections_back_and_local_settings_take_ordered_stops() {
        let order = [
            Stop::Section(0),
            Stop::Section(9),
            Stop::Back,
            Stop::SignOut,
            Stop::DesktopNotifications,
            Stop::ConfirmationToasts,
            Stop::ReduceMotion,
            Stop::Autoplay,
            Stop::Theme(0),
            Stop::Theme(3),
            Stop::Zoom(0),
            Stop::Zoom(4),
            Stop::Links,
        ];
        assert!(
            order
                .windows(2)
                .all(|pair| pair[0].index() < pair[1].index())
        );
    }

    #[test]
    fn keyboard_scrolls_just_enough_to_reveal_a_control() {
        let rect = |y| Bounds {
            origin: point(px(0.0), px(y)),
            size: size(px(80.0), px(40.0)),
        };
        let pane = Bounds {
            origin: point(px(0.0), px(100.0)),
            size: size(px(100.0), px(200.0)),
        };
        assert_eq!(reveal_delta(rect(85.0), pane), px(15.0));
        assert_eq!(reveal_delta(rect(130.0), pane), px(0.0));
        assert_eq!(reveal_delta(rect(290.0), pane), px(-30.0));
    }
}
