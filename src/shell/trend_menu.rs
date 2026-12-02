//! The trend overflow (⋯) menu: the feedback choices x-web lists for a trend
//! ("The associated content is not relevant", "This trend is spam", …).
//!
//! The rows are the feedback choices the Explore payload attached to the row,
//! not a fixed list: each trend carries the prompts, the endpoint its write
//! goes to and the metadata blob that write echoes back, so the menu is built
//! from what X served for that row. Only the two choices x-web puts in this
//! menu are shown (the payload also carries duplicate/spam/irrelevant
//! variants).
//!
//! A choice posts to its own endpoint; once X records it the trend is hidden
//! from every list and the choice's confirmation is toasted, which is x-web's
//! "Thanks. Refresh this page to update these trends." A failure leaves the row
//! in place and says so.

use std::time::Duration;

use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, Bounds, BoxShadow, Context, ElementId,
    Entity, FocusHandle, Global, Pixels, Point, Render, Window, anchored, deferred, div,
    ease_out_quint, point, prelude::*,
};
use log::warn;

use crate::data::{Trend, TrendFeedback};
use crate::service;
use crate::shell::toast;
use crate::ui::components::row_state::{self, RowState};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::theme::{self, Pal, ThemeKind};
use crate::ui::tokens::{
    WithTextStyle, icon as icon_size, radius, shadow, size, space, type_scale,
};

/// What a failed write tells the viewer; x-web's own sentence for a refused
/// feedback call.
const FAILED: &str = "Something went wrong. Please try again.";

/// One row of the open menu: the prompt, the write it performs and the
/// confirmation it shows.
#[derive(Debug, Clone)]
struct Row {
    label: String,
    endpoint: String,
    feedback_type: String,
    metadata: Option<String>,
    confirmation: String,
}

impl Row {
    /// The row for one of the row's feedback choices.
    fn new(choice: &TrendFeedback, metadata: Option<&str>) -> Self {
        Self {
            label: choice.prompt.clone(),
            endpoint: choice.endpoint.clone(),
            feedback_type: choice.feedback_type.clone(),
            metadata: metadata.map(str::to_owned),
            confirmation: choice.confirmation.clone(),
        }
    }
}

/// The open menu: the trend it belongs to, its rows and the position of its ⋯
/// button.
struct Open {
    /// The ⋯ button's box when the click carried one: the card hangs from its
    /// top-right corner, as x-web's does.
    anchor: Option<Bounds<Pixels>>,
    position: Point<Pixels>,
    id: ElementId,
    name: String,
    rows: Vec<Row>,
}

/// The floating trend menu; installed once by the shell.
pub struct TrendMenu {
    open: Option<Open>,
    highlight: usize,
    /// Held so the panel can claim focus while it is open; Escape then reaches
    /// [`dismiss`] through the shell's Dismiss chain.
    focus: FocusHandle,
}

impl TrendMenu {
    /// A closed menu with a focus handle to claim when it opens.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut menu = Self {
            open: None,
            highlight: 0,
            focus: cx.focus_handle(),
        };
        // `XRS_TREND_MENU=1` opens the menu on the fixture's first trend so a
        // run can capture it: a run has no pointer to click a ⋯.
        if crate::dev_aid::value("XRS_TREND_MENU").is_some_and(|value| value.trim() == "1") {
            menu.open_sample();
        }
        menu
    }

    /// The `XRS_TREND_MENU` aid: the first fixture trend that carries feedback.
    fn open_sample(&mut self) {
        let timeline = crate::data::fixtures::sample_explore(crate::data::ExploreTab::ForYou);
        let trend = timeline.items.iter().find_map(|entry| match entry {
            crate::data::ExploreEntry::Trend(trend) if !trend.feedback.is_empty() => {
                Some(trend.clone())
            }
            _ => None,
        });
        if let Some(trend) = trend {
            self.show(
                &trend,
                None,
                point(size::MENU_AID_ANCHOR_X(), size::MENU_AID_ANCHOR_Y()),
            );
        }
    }

    /// Opens the menu for a trend at the ⋯ button's position.
    fn show(&mut self, trend: &Trend, anchor: Option<Bounds<Pixels>>, position: Point<Pixels>) {
        let rows = menu_rows(trend);
        if rows.is_empty() {
            return;
        }
        let id = ElementId::Name(format!("trend-menu-{}", trend.name).into());
        self.open = Some(Open {
            anchor,
            position,
            id,
            name: trend.name.clone(),
            rows,
        });
        self.highlight = 0;
    }

    /// Closes the menu.
    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = None;
        cx.notify();
    }
}

/// The rows to draw: every choice the payload attached to the row, in its
/// order — x-web's live menu lists all six ("The associated content is not
/// relevant", "This trend is spam", "This trend is abusive or harmful", "Not
/// interested in this", "This trend is a duplicate", "This trend is harmful or
/// spammy"), each 44 rows tall.
fn menu_rows(trend: &Trend) -> Vec<Row> {
    trend
        .feedback
        .iter()
        .filter(|choice| !choice.endpoint.is_empty())
        .map(|choice| Row::new(choice, trend.feedback_metadata.as_deref()))
        .collect()
}

impl Render for TrendMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(open) = self.open.as_ref() else {
            if self.focus.is_focused(window) {
                window.blur(cx);
            }
            return div().into_any_element();
        };
        // The panel takes focus so a click inside it is not treated as a click
        // outside, and so Escape can reach the shell's dismiss chain.
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let position = open.position;
        let anchor = open.anchor;
        let menu_id = open.id.clone();
        let highlight = self.highlight;
        let rows = open.rows.clone();
        let name = open.name.clone();
        let focus = self.focus.clone();
        let pal = theme::pal(cx);
        // x-web hangs the card from the ⋯ button's top-right corner (live
        // DOM: the card 528..865.5 by 297..561 against a button 846.8..865.6
        // by 297..317). A click without a recorded box — a keyboard activation
        // — falls back to the point, a step inside it.
        let anchored = match anchor {
            Some(bounds) => anchored()
                .anchor(Anchor::TopRight)
                .attach(bounds, Anchor::TopRight),
            None => anchored()
                .anchor(Anchor::TopRight)
                .position(position)
                .offset(point(space::XS(), space::XS())),
        };
        deferred(
            anchored
                .snap_to_window_with_margin(space::SM())
                .child(panel(menu_id, name, rows, pal, highlight, &focus, cx)),
        )
        .priority(crate::shell::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

/// The menu card: the post menu's bordered, shadowed column of rows.
#[expect(
    clippy::too_many_arguments,
    reason = "a floating panel needs its rows, palette, focus and owner"
)]
fn panel(
    id: ElementId,
    name: String,
    rows: Vec<Row>,
    pal: Pal,
    highlight: usize,
    focus: &FocusHandle,
    cx: &mut Context<'_, TrendMenu>,
) -> AnyElement {
    let kind = theme::kind(cx);
    let mut card = div()
        .id("trend-menu")
        .track_focus(focus)
        // x-web's card is a fixed 337.5 wide whatever its labels are, and it
        // has no border: only the shadow lifts it off the page.
        .w(size::MENU_TREND_WIDTH())
        .flex()
        .flex_col()
        .rounded(radius::MENU())
        .bg(theme::menu_bg(kind))
        .when(theme::high_contrast(), |el| {
            el.border_1().border_color(pal.border)
        })
        .shadow(if theme::high_contrast() {
            Vec::new()
        } else {
            menu_shadow(kind)
        })
        .overflow_hidden()
        .text_color(pal.fg)
        // A floating layer sits beside the page, so it claims the pointer:
        // otherwise the click that picks a row would also open the trend.
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)));
    for (index, row) in rows.into_iter().enumerate() {
        let highlighted = index == highlight;
        card = card.child(item(index, row, &name, highlighted, pal, cx));
    }
    card.with_animation(id, entrance(), Styled::opacity)
        .into_any_element()
}

/// The entrance animation; `with_animation` paints the end state without
/// scheduling frames when reduce motion is on.
fn entrance() -> Animation {
    Animation::new(Duration::from_millis(crate::ui::tokens::motion::FAST_MS))
        .with_easing(ease_out_quint())
}

/// x-web's dropdown shadow: in light two soft 101,119,134 layers; in the dark
/// themes a black drop 4 rows down (live DOM: rgba(0,0,0,0.5) 0 4px 12px plus
/// rgba(0,0,0,0.35) 0 0 2px).
fn menu_shadow(kind: ThemeKind) -> Vec<BoxShadow> {
    match kind {
        ThemeKind::Light => vec![
            BoxShadow::new(
                shadow::MENU_OFFSET(),
                shadow::MENU_OFFSET(),
                shadow::MENU_COLOR.into(),
            )
            .blur_radius(shadow::MENU_BLUR()),
            BoxShadow::new(
                shadow::MENU_OFFSET(),
                shadow::MENU_OFFSET(),
                shadow::MENU_SOFT_COLOR.into(),
            )
            .blur_radius(shadow::MENU_CONTACT_BLUR()),
        ],
        ThemeKind::Dark | ThemeKind::Dim => vec![
            BoxShadow::new(
                shadow::MENU_DARK_OFFSET(),
                shadow::MENU_DARK_OFFSET(),
                shadow::MENU_DARK_COLOR.into(),
            )
            .blur_radius(shadow::MENU_DARK_BLUR()),
            BoxShadow::new(
                shadow::MENU_OFFSET(),
                shadow::MENU_OFFSET(),
                shadow::MENU_DARK_SOFT_COLOR.into(),
            )
            .blur_radius(shadow::MENU_DARK_CONTACT_BLUR()),
        ],
    }
}

/// One row: a leading glyph, a 15px label, hover-washed with the 3% row tint;
/// clicking it sends the choice.
fn item(
    index: usize,
    row: Row,
    name: &str,
    highlighted: bool,
    pal: Pal,
    cx: &mut Context<'_, TrendMenu>,
) -> AnyElement {
    let trend_name = name.to_owned();
    let label = row.label.clone();
    // A run has no pointer, so `XRS_TREND_MENU_STATE` pins the first row's
    // hover or held wash for a capture.
    let forced = match crate::dev_aid::value("XRS_TREND_MENU_STATE")
        .as_deref()
        .map(str::trim)
    {
        Some("hover") => Some(RowState::Hover),
        Some("pressed") => Some(RowState::Pressed),
        _ => None,
    }
    .filter(|_| index == 0);
    let high_contrast = theme::high_contrast();
    let row_ink = if highlighted && high_contrast {
        pal.on_accent
    } else {
        pal.fg
    };
    div()
        .id(ElementId::Name(format!("trend-menu-row-{index}").into()))
        .h(size::MENU_ITEM())
        .w_full()
        .flex()
        .items_center()
        // x-web: 16px padding, then an 18.8 glyph, a 12 gap and the label.
        .gap(space::MD())
        .px(space::LG())
        .cursor_pointer()
        .with_text(type_scale::BODY())
        .text_color(row_ink)
        .when(highlighted, |el| {
            el.bg(if high_contrast {
                pal.accent
            } else {
                row_state::fill(pal, RowState::Hover)
            })
        })
        // x-web's menu rows are cells like any other: they deepen to the 7%
        // held wash while the pointer is down.
        .active(move |style| {
            style.bg(if high_contrast {
                pal.accent
            } else {
                row_state::fill(pal, RowState::Pressed)
            })
        })
        .when_some(forced, |el, state| {
            el.bg(if high_contrast {
                pal.accent
            } else {
                row_state::fill(pal, state)
            })
        })
        .on_hover(
            cx.listener(move |this: &mut TrendMenu, hovered: &bool, _, cx| {
                if *hovered && this.highlight != index {
                    this.highlight = index;
                    cx.notify();
                }
            }),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.close(cx);
            send(cx, &trend_name, row.clone());
        }))
        .child(icon_el(Icon::TrendFeedback, row_ink, icon_size::MENU()))
        .child(div().truncate().child(label))
        .into_any_element()
}

/// Sends the choice and, once X records it, hides the trend everywhere and
/// toasts the choice's own confirmation.
fn send(cx: &mut App, name: &str, row: Row) {
    let name = name.to_owned();
    let task = service::send_trend_feedback(row.endpoint, row.feedback_type, row.metadata, cx);
    cx.spawn(async move |cx| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(()) => {
                service::trend_store::hide(&name, cx);
                service::emit_trend_feedback(cx, &name, true);
                toast::show_message(cx, &row.confirmation);
            }
            Err(error) => {
                warn!("trend feedback failed: {error}");
                service::emit_trend_feedback(cx, &name, false);
                toast::show_message(cx, FAILED);
            }
        });
    })
    .detach();
}

/// Global handle to the menu entity, installed by the shell.
pub struct TrendMenuHandle(pub Entity<TrendMenu>);

impl Global for TrendMenuHandle {}

/// Opens the menu for a trend; a no-op before the shell installs it.
pub fn open(trend: &Trend, anchor: Option<Bounds<Pixels>>, position: Point<Pixels>, cx: &mut App) {
    let Some(menu) = cx
        .try_global::<TrendMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    menu.update(cx, |menu, cx| {
        menu.show(trend, anchor, position);
        cx.notify();
    });
}

/// Closes the menu if it is open; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(menu) = cx
        .try_global::<TrendMenuHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if menu.read(cx).open.is_none() {
        return false;
    }
    menu.update(cx, TrendMenu::close);
    true
}
