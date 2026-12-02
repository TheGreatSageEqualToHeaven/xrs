//! The shared modal composer’s poll card, matched to the saved x-web form.

use gpui::{
    Anchor, AnyElement, App, Context, Entity, FocusHandle, Focusable as _, Pixels, Point, Render,
    Styled, Window, anchored, deferred, div, prelude::*,
};

use crate::{
    data::composer::{POLL_CHOICE_MAX_CHARS, POLL_MAX_CHOICES, PollDraft},
    ui::{
        components::track_focus_ring,
        icons::{Icon, icon_el},
        input::TextInput,
        theme::{self, Pal},
        tokens::{self, WithTextStyle, radius, size, space, type_scale},
    },
};

const CHOICE_STOP: isize = super::compose_modal::POST_STOP + 1;
const ADD_STOP: isize = CHOICE_STOP + POLL_MAX_CHOICES.cast_signed();
const LENGTH_STOP: isize = ADD_STOP + 1;
const REMOVE_STOP: isize = LENGTH_STOP + 3;

/// Vertical space a poll needs, including the gap before the card.
pub(super) fn card_height(choices: usize) -> Pixels {
    (size::FIELD() + space::MD()) * choices as f32
        + size::FIELD()
        + size::POLL_REMOVE()
        + type_scale::BODY().line_height
        + space::MD() * 4.0
        + space::XS()
        + size::HAIRLINE() * 4.0
}

/// Choice fields, optional Add, the three selectors, then Remove poll.
pub(super) fn field_stops(count: usize) -> impl Iterator<Item = isize> {
    (CHOICE_STOP..CHOICE_STOP + count.min(POLL_MAX_CHOICES).cast_signed())
        .chain((count < POLL_MAX_CHOICES).then_some(ADD_STOP))
        .chain(LENGTH_STOP..=REMOVE_STOP)
}

#[derive(Clone, Copy)]
enum Unit {
    Days,
    Hours,
    Minutes,
}

const UNITS: [Unit; 3] = [Unit::Days, Unit::Hours, Unit::Minutes];

impl Unit {
    fn label(self) -> &'static str {
        match self {
            Self::Days => "Days",
            Self::Hours => "Hours",
            Self::Minutes => "Minutes",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Days => 0,
            Self::Hours => 1,
            Self::Minutes => 2,
        }
    }

    fn limits(self, [days, hours, _]: [u32; 3]) -> (u32, u32) {
        match self {
            Self::Days => (0, 7),
            Self::Hours => (0, if days == 7 { 0 } else { 23 }),
            Self::Minutes if days == 7 => (0, 0),
            Self::Minutes => (if days == 0 && hours == 0 { 5 } else { 0 }, 59),
        }
    }
}

/// Canonical selector state: days seven disables subfields; zero days and
/// hours raises the minimum minute choice to five.
fn normalize([days, hours, minutes]: [u32; 3]) -> [u32; 3] {
    let days = days.min(7);
    let (_, max_hours) = Unit::Hours.limits([days, hours, minutes]);
    let hours = hours.min(max_hours);
    let (min_minutes, max_minutes) = Unit::Minutes.limits([days, hours, minutes]);
    [days, hours, minutes.clamp(min_minutes, max_minutes)]
}

fn change(mut duration: [u32; 3], unit: Unit, value: u32) -> [u32; 3] {
    let (min, max) = unit.limits(duration);
    duration[unit.index()] = value.clamp(min, max);
    // The web select advances to an hour when turning the default day off
    // would otherwise make all three displayed zero.
    if matches!(unit, Unit::Days) && duration == [0, 0, 0] {
        duration[1] = 1;
    }
    normalize(duration)
}

/// The poll attached to a composer, with independent choices and duration.
pub struct PollEditor {
    open: bool,
    count: usize,
    choices: Vec<Entity<TextInput>>,
    duration: [u32; 3],
    length_focus: [FocusHandle; 3],
    add_focus: FocusHandle,
    remove_focus: FocusHandle,
    menu: Option<(Unit, Point<Pixels>)>,
    return_focus: Option<FocusHandle>,
}

impl PollEditor {
    /// A closed editor with an empty one-day poll.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let choices: Vec<_> = (0..POLL_MAX_CHOICES)
            .map(|index| {
                cx.new(|cx| {
                    TextInput::new(cx, "")
                        .tab_index(CHOICE_STOP + index.cast_signed())
                        .max_len(Some(POLL_CHOICE_MAX_CHARS))
                        .text_style(type_scale::BODY_LARGE())
                })
            })
            .collect();
        for field in &choices {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        Self {
            open: false,
            count: 2,
            choices,
            duration: [1, 0, 0],
            length_focus: std::array::from_fn(|index| {
                crate::ui::components::tab_stop(cx, LENGTH_STOP + index.cast_signed())
            }),
            add_focus: crate::ui::components::tab_stop(cx, ADD_STOP),
            remove_focus: crate::ui::components::tab_stop(cx, REMOVE_STOP),
            menu: None,
            return_focus: None,
        }
    }

    /// Visible choices, or zero when the poll is closed.
    pub fn visible_choices(&self) -> usize {
        if self.open { self.count } else { 0 }
    }

    /// Focuses one of the controls in the poll's Tab band.
    pub fn focus_field(&mut self, stop: isize, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.menu = None;
        if stop == ADD_STOP {
            self.add_focus.focus(window, cx);
        } else if stop == REMOVE_STOP {
            self.remove_focus.focus(window, cx);
        } else if stop >= LENGTH_STOP {
            if let Some(focus) = self.length_focus.get((stop - LENGTH_STOP).cast_unsigned()) {
                focus.focus(window, cx);
            }
        } else if let Some(choice) = self
            .choices
            .get(stop.saturating_sub(CHOICE_STOP).cast_unsigned())
        {
            choice.update(cx, |choice, cx| choice.focus(window, cx));
        }
        cx.notify();
    }

    /// Whether the card is shown.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Starts a new poll.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = true;
        self.return_focus = window.focused(cx);
        self.duration = [1, 0, 0];
        self.count = 2;
        self.menu = None;
        for choice in &self.choices {
            choice.update(cx, |choice, cx| choice.clear(window, cx));
        }
        cx.notify();
    }

    /// Restores text and duration from a fixture draft.
    pub fn restore(&mut self, draft: PollDraft, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open(window, cx);
        self.count = draft.choices.len().clamp(2, POLL_MAX_CHOICES);
        self.duration = normalize([draft.days, draft.hours, draft.minutes]);
        for (choice, text) in self.choices.iter().zip(draft.choices) {
            choice.update(cx, |choice, cx| choice.set_text(text, window, cx));
        }
    }

    /// Removes the poll and returns focus to its toolbar button.
    pub fn remove(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let opener = self.return_focus.take();
        self.close(cx);
        if let Some(focus) = opener {
            focus.focus(window, cx);
        }
    }

    /// Clears the poll attachment.
    pub fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        self.menu = None;
        self.return_focus = None;
        cx.notify();
    }

    /// The bounded poll to publish.
    pub fn draft(&self, cx: &App) -> PollDraft {
        let [days, hours, minutes] = self.duration;
        PollDraft {
            choices: self
                .choices
                .iter()
                .take(self.count)
                .map(|choice| choice.read(cx).text().to_owned())
                .collect(),
            days,
            hours,
            minutes,
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(choice) = self.choices.get(self.count) {
            self.count += 1;
            choice.update(cx, |choice, cx| choice.focus(window, cx));
            cx.notify();
        }
    }

    fn set_duration(
        &mut self,
        unit: Unit,
        value: u32,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.duration = change(self.duration, unit, value);
        self.menu = None;
        self.length_focus[unit.index()].focus(window, cx);
        cx.notify();
    }
}

impl Render for PollEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        div()
            .id("compose-poll")
            .mt(space::MD())
            .rounded(radius::MODAL())
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .pt(space::MD())
            .child(self.choices_row(pal, window, cx))
            .child(self.length_row(pal, window, cx))
            .child(self.remove_link(pal, window, cx))
            .when_some(self.menu, |el, (unit, at)| {
                el.child(self.dropdown(unit, at, pal, cx))
            })
            .into_any_element()
    }
}

impl PollEditor {
    fn choices_row(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let add = track_focus_ring(
            div()
                .id("poll-add-choice")
                .size(size::BUTTON())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)))
                .child(icon_el(Icon::Plus, pal.accent, tokens::icon::CONTEXT())),
            Some(&self.add_focus),
            window,
            pal,
        );
        div()
            .px(space::MD())
            .flex()
            .items_end()
            .gap(space::XS())
            .child(
                div().flex_1().min_w_0().flex().flex_col().children(
                    self.choices
                        .iter()
                        .take(self.count)
                        .enumerate()
                        .map(|(index, field)| choice_field(index, field, pal, window, cx)),
                ),
            )
            .when(self.count < POLL_MAX_CHOICES, |el| {
                el.child(div().mb(space::XL() + space::XS()).child(add))
            })
            .into_any_element()
    }

    fn length_row(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        div()
            .p(space::MD())
            .border_y_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(space::XS())
            .child(div().with_text(type_scale::BODY()).child("Poll length"))
            .child(
                div()
                    .flex()
                    .gap(space::LG() + space::XS())
                    .children(UNITS.map(|unit| self.selector(unit, pal, window, cx))),
            )
            .into_any_element()
    }

    fn selector(
        &self,
        unit: Unit,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let (min, max) = unit.limits(self.duration);
        let value = self.duration[unit.index()];
        let focus = &self.length_focus[unit.index()];
        let focused = focus.is_focused(window);
        track_focus_ring(
            div()
                .id(("poll-select", unit.index()))
                .h(size::FIELD())
                .flex_1()
                .min_w_0()
                .rounded(radius::SM())
                .border_1()
                .border_color(if focused { pal.accent } else { pal.border })
                .flex()
                .items_center()
                .px(space::SM())
                .gap(space::XXS())
                .when(min < max, Styled::cursor_pointer)
                .on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if min < max {
                            focus_selector(this, unit, event.position(), window, cx);
                        }
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(space::XS())
                        .child(
                            div()
                                .with_text(type_scale::MICRO())
                                .text_color(pal.fg_secondary)
                                .child(unit.label()),
                        )
                        .child(
                            div()
                                .with_text(type_scale::BODY_LARGE())
                                .child(value.to_string()),
                        ),
                )
                .child(icon_el(
                    Icon::ChevronDown,
                    pal.fg_secondary,
                    tokens::icon::CONTEXT(),
                )),
            Some(focus),
            window,
            pal,
        )
        .into_any_element()
    }

    fn remove_link(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        track_focus_ring(
            div()
                .id("poll-remove")
                .h(size::POLL_REMOVE())
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .with_text(type_scale::BODY())
                .text_color(pal.destructive)
                .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx)))
                .child("Remove poll"),
            Some(&self.remove_focus),
            window,
            pal,
        )
        .into_any_element()
    }

    fn dropdown(
        &self,
        unit: Unit,
        at: Point<Pixels>,
        pal: Pal,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let (min, max) = unit.limits(self.duration);
        let selected = self.duration[unit.index()];
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(at)
                .snap_to_window_with_margin(space::SM())
                .child(
                    div()
                        .id("poll-length-choices")
                        .w(size::POLL_MENU_WIDTH())
                        .max_h(size::POLL_MENU_HEIGHT())
                        .overflow_y_scroll()
                        .rounded(radius::SM())
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.bg)
                        .occlude()
                        .children((min..=max).map(|value| {
                            div()
                                .id(("poll-length-choice", u64::from(value)))
                                .h(size::ACTION_TARGET())
                                .px(space::MD())
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .with_text(type_scale::BODY())
                                .when(value == selected, |el| el.bg(pal.hover))
                                .hover(move |style| style.bg(pal.hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_duration(unit, value, window, cx);
                                }))
                                .child(value.to_string())
                        })),
                ),
        )
        .with_priority(super::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

fn focus_selector(
    editor: &mut PollEditor,
    unit: Unit,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<'_, PollEditor>,
) {
    editor.length_focus[unit.index()].focus(window, cx);
    editor.menu = Some((unit, at));
    cx.notify();
}

/// Escape dismisses a length selector before its parent composer.
pub(super) fn dismiss_length(cx: &mut App) -> bool {
    let Some(poll) = super::shell_handle(cx).map(|shell| shell.read(cx).poll.clone()) else {
        return false;
    };
    if poll.read(cx).menu.is_none() {
        return false;
    }
    poll.update(cx, |poll, cx| {
        poll.menu = None;
        cx.notify();
    });
    true
}

/// Arrow keys work like the web's native selects, even without a pointer.
pub(super) fn length_key(key: &str, window: &mut Window, cx: &mut App) -> bool {
    if !matches!(key, "up" | "down" | "home" | "end") {
        return false;
    }
    let Some(poll) = super::shell_handle(cx).map(|shell| shell.read(cx).poll.clone()) else {
        return false;
    };
    let editor = poll.read(cx);
    if !editor.open {
        return false;
    }
    let Some(unit) = UNITS
        .into_iter()
        .find(|unit| editor.length_focus[unit.index()].is_focused(window))
    else {
        return false;
    };
    let (min, max) = unit.limits(editor.duration);
    let value = editor.duration[unit.index()];
    let selection = match key {
        "up" => value.saturating_sub(1),
        "down" => value.saturating_add(1),
        "home" => min,
        _ => max,
    };
    poll.update(cx, |poll, cx| {
        poll.set_duration(unit, selection, window, cx);
    });
    true
}

fn choice_field(
    index: usize,
    field: &Entity<TextInput>,
    pal: Pal,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let input = field.read(cx);
    let focused = input.focus_handle(cx).is_focused(window);
    let raised = focused || !input.is_empty();
    let target = field.clone();
    let label = choice_placeholder(index);
    div()
        .pb(space::MD())
        .child(
            div()
                .id(("poll-input", index))
                .h(size::FIELD())
                .relative()
                .rounded(radius::SM())
                .border_1()
                .border_color(if focused { pal.accent } else { pal.border })
                .px(space::SM())
                .pt(space::SM())
                .pb(space::XS())
                .flex()
                .flex_col()
                .justify_center()
                .on_click(move |_, window, cx| {
                    target.update(cx, |input, cx| input.focus(window, cx));
                })
                .when(raised, |el| {
                    el.child(
                        div()
                            .with_text(type_scale::MICRO())
                            .text_color(if focused {
                                pal.accent
                            } else {
                                pal.fg_secondary
                            })
                            .child(label),
                    )
                })
                .when(!raised, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left(space::SM())
                            .top(space::LG())
                            .with_text(type_scale::BODY_LARGE())
                            .text_color(pal.fg_secondary)
                            .child(label),
                    )
                })
                .child(field.clone()),
        )
        .into_any_element()
}

fn choice_placeholder(index: usize) -> &'static str {
    match index {
        0 => "Choice 1",
        1 => "Choice 2",
        2 => "Choice 3 (optional)",
        _ => "Choice 4 (optional)",
    }
}

#[cfg(test)]
mod tests {
    use super::{Unit, change, normalize};

    #[test]
    fn the_selectors_limit_the_poll_to_five_minutes_through_seven_days() {
        assert_eq!(normalize([0, 0, 0]), [0, 0, 5]);
        assert_eq!(normalize([99, 99, 99]), [7, 0, 0]);
        assert_eq!(change([1, 0, 0], Unit::Days, 0), [0, 1, 0]);
        assert_eq!(change([0, 1, 0], Unit::Hours, 0), [0, 0, 5]);
        assert_eq!(Unit::Minutes.limits([0, 0, 5]), (5, 59));
        assert_eq!(Unit::Minutes.limits([7, 0, 0]), (0, 0));
    }
}
