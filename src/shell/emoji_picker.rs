//! The composer’s searchable emoji catalog, local recents and tone palette.

use gpui::{
    Anchor, AnyElement, App, Context, Entity, FocusHandle, Focusable as _, Global, KeyBinding,
    Pixels, Point, Render, ScrollStrategy, UniformListScrollHandle, Window, actions, anchored,
    deferred, div, point, prelude::*, uniform_list,
};

use crate::{
    data::emoji::{self, Emoji},
    ui::{
        components::track_focus_ring,
        input::{InputEvent, TextInput},
        theme::{self, Pal},
        tokens::{self, WithTextStyle, radius, size, space, type_scale, weight},
    },
};

actions!(
    emoji_grid,
    [CellLeft, CellRight, CellUp, CellDown, PickCell]
);

const GRID_KEYS: &str = "EmojiGrid";
const COLUMNS: usize = 9;
const VISIBLE_ROWS: usize = 7;
const TONES: [&str; 6] = ["👋", "👋🏻", "👋🏼", "👋🏽", "👋🏾", "👋🏿"];
const CATEGORIES: [(&str, &str); 9] = [
    ("🕑", "Recently used"),
    ("😀", "Smileys & people"),
    ("🐻", "Animals & nature"),
    ("🍔", "Food & drink"),
    ("⚽", "Activity"),
    ("🚘", "Travel & places"),
    ("💡", "Objects"),
    ("🔣", "Symbols"),
    ("🚩", "Flags"),
];

/// Grid keys do not intercept editing in the search field.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", CellLeft, Some(GRID_KEYS)),
        KeyBinding::new("right", CellRight, Some(GRID_KEYS)),
        KeyBinding::new("up", CellUp, Some(GRID_KEYS)),
        KeyBinding::new("down", CellDown, Some(GRID_KEYS)),
        KeyBinding::new("enter", PickCell, Some(GRID_KEYS)),
        KeyBinding::new("space", PickCell, Some(GRID_KEYS)),
    ]);
}

/// The shell's shared picker handle.
pub struct EmojiPickerHandle(pub Entity<EmojiPicker>);
impl Global for EmojiPickerHandle {}

#[derive(Clone, Copy)]
struct Cell {
    glyph: &'static str,
    label: &'static str,
}

impl Cell {
    fn from_emoji(entry: &Emoji, tone: usize) -> Self {
        Self {
            glyph: entry.variant(tone),
            label: entry.label,
        }
    }
}

/// Owns the popup's search, category, scroll and keyboard highlight.
pub struct EmojiPicker {
    target: Option<Entity<TextInput>>,
    anchor: Point<Pixels>,
    query: Entity<TextInput>,
    grid_focus: FocusHandle,
    tab_focus: [FocusHandle; 9],
    tone_focus: FocusHandle,
    tone_stops: [FocusHandle; 6],
    return_focus: Option<FocusHandle>,
    scroll: UniformListScrollHandle,
    selected: usize,
    tab: usize,
    tone: usize,
    show_tones: bool,
}

impl EmojiPicker {
    /// A closed picker.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let query = cx.new(|cx| TextInput::new(cx, "Search emoji").text_style(type_scale::BODY()));
        cx.subscribe(&query, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Changed(_) => this.reset_grid(cx),
            InputEvent::Next => {
                let picker = cx.entity().downgrade();
                super::with_compose_window(cx, move |window, cx| {
                    picker
                        .update(cx, |picker, cx| picker.grid_focus.focus(window, cx))
                        .ok();
                });
            }
            _ => {}
        })
        .detach();
        Self {
            target: None,
            anchor: point(Pixels::ZERO, Pixels::ZERO),
            query,
            grid_focus: cx.focus_handle().tab_stop(true),
            tab_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            tone_focus: cx.focus_handle().tab_stop(true),
            tone_stops: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            return_focus: None,
            scroll: UniformListScrollHandle::new(),
            selected: 0,
            tab: 1,
            tone: 0,
            show_tones: false,
        }
    }

    /// Opens the popup against the toolbar and points it at a composer input.
    pub fn open(
        &mut self,
        target: Entity<TextInput>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.anchor = at;
        self.target = Some(target);
        self.tab = usize::from(crate::prefs::recent_emojis(cx).is_empty());
        self.tone = crate::prefs::emoji_skin_tone(cx);
        self.show_tones = false;
        self.return_focus = window.focused(cx);
        self.query.update(cx, |query, cx| {
            query.clear(window, cx);
            query.focus(window, cx);
        });
        self.reset_grid(cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.target = None;
        self.show_tones = false;
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn reset_grid(&mut self, cx: &mut Context<'_, Self>) {
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn cells(&self, cx: &App) -> Vec<Cell> {
        let query = self.query.read(cx).text().trim().to_lowercase();
        if query.is_empty() && self.tab == 0 {
            return crate::prefs::recent_emojis(cx)
                .iter()
                .filter_map(|glyph| emoji::get(glyph))
                .map(|entry| Cell::from_emoji(entry, self.tone))
                .filter(|cell| emoji::supported_on_device(cell.glyph))
                .collect();
        }
        emoji::entries()
            .iter()
            .filter(|entry| {
                if query.is_empty() {
                    Some(entry.category) == self.tab.checked_sub(1)
                } else {
                    entry.matches(&query)
                }
            })
            .map(|entry| Cell::from_emoji(entry, self.tone))
            .filter(|cell| emoji::supported_on_device(cell.glyph))
            .collect()
    }

    fn pick(&mut self, emoji: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        crate::prefs::record_emoji(cx, emoji::get(emoji).map_or(emoji, |entry| entry.glyph));
        if let Some(target) = self.target.clone() {
            target.update(cx, |input, cx| input.insert_at_cursor(emoji, window, cx));
        }
        cx.notify();
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.tab = index;
        self.query.update(cx, |query, cx| query.clear(window, cx));
        self.reset_grid(cx);
    }

    fn choose_tone(&mut self, tone: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.tone = tone;
        self.show_tones = false;
        crate::prefs::set_emoji_skin_tone(tone, cx);
        self.query.update(cx, |query, cx| query.focus(window, cx));
        self.reset_grid(cx);
    }

    fn grid_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let cells = self.cells(cx);
        if key == "enter" {
            if let Some(cell) = cells.get(self.selected) {
                self.pick(cell.glyph, window, cx);
            }
        } else if let Some(next) = grid_step(self.selected, cells.len(), key) {
            self.selected = next;
            self.scroll
                .scroll_to_item(next / COLUMNS, ScrollStrategy::Nearest);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn step(&self, forward: bool, window: &mut Window, cx: &mut App) {
        let query = self.query.read(cx).focus_handle(cx);
        let mut handles = vec![&query];
        if self.query.read(cx).text().trim().is_empty() {
            let start = usize::from(crate::prefs::recent_emojis(cx).is_empty());
            handles.extend(self.tab_focus.iter().skip(start));
        }
        handles.push(&self.grid_focus);
        if self.show_tones {
            handles.extend(self.tone_stops.iter());
        } else {
            handles.push(&self.tone_focus);
        }
        let count = handles.len();
        let current = handles.iter().position(|focus| focus.is_focused(window));
        let next = match current {
            Some(index) if forward => (index + 1) % count,
            Some(index) => (index + count - 1) % count,
            None if forward => 0,
            None => count - 1,
        };
        if let Some(focus) = handles.get(next) {
            window.focus(focus, cx);
        }
    }
}

impl Render for EmojiPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.target.is_none() {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let cells = self.cells(cx);
        let recents = !crate::prefs::recent_emojis(cx).is_empty();
        let searching = !self.query.read(cx).text().trim().is_empty();
        let title = if searching {
            "Search results"
        } else {
            CATEGORIES
                .get(self.tab)
                .map_or("Emoji", |(_, label)| *label)
        };
        let selected = cells.get(self.selected).map(|cell| cell.label);
        let width = size::EMOJI_PICKER().min(window.viewport_size().width - space::LG());
        let panel = div()
            .id("emoji-picker")
            .w(width)
            .rounded(radius::MODAL())
            .bg(pal.bg)
            .border_1()
            .border_color(pal.border)
            .shadow(super::post_menu::menu_shadow())
            .flex()
            .flex_col()
            .overflow_hidden()
            .occlude()
            .child(div().p(space::SM()).child(self.query.clone()))
            .child(self.tabs(recents, searching, pal, window, cx))
            .child(
                div()
                    .px(space::MD())
                    .py(space::XS())
                    .with_text(type_scale::CAPTION())
                    .font_weight(weight::BOLD)
                    .child(title),
            )
            .child(self.grid(cells, width, window, pal, cx))
            .child(self.footer(selected, window, pal, cx));
        deferred(
            anchored()
                .anchor(Anchor::BottomLeft)
                .position(self.anchor)
                .offset(point(space::XS(), -space::SM()))
                .snap_to_window_with_margin(space::SM())
                .child(panel),
        )
        .with_priority(super::layer::Layer::Menu.priority())
        .into_any_element()
    }
}

impl EmojiPicker {
    fn tabs(
        &self,
        recents: bool,
        searching: bool,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        div()
            .id("emoji-tabs")
            .w_full()
            .flex()
            .border_b_1()
            .border_color(pal.border)
            .children(
                CATEGORIES
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != 0 || recents)
                    .map(|(index, (glyph, _))| {
                        let active = !searching && self.tab == index;
                        let item = div()
                            .id(("emoji-tab", index))
                            .flex_1()
                            .h(size::EMOJI_CELL())
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(active, |el| el.border_b_2().border_color(pal.accent))
                            .when(!searching, |el| {
                                el.cursor_pointer().hover(move |style| style.bg(pal.hover))
                            })
                            .font_family(tokens::emoji_font())
                            .with_text(type_scale::BODY_LARGE())
                            .child(*glyph)
                            .when(!searching, |el| {
                                el.on_click(cx.listener(move |picker, _, window, cx| {
                                    picker.select_tab(index, window, cx);
                                }))
                            });
                        track_focus_ring(
                            item,
                            self.tab_focus.get(index).filter(|_| !searching),
                            window,
                            pal,
                        )
                    }),
            )
            .into_any_element()
    }

    fn grid(
        &self,
        cells: Vec<Cell>,
        width: Pixels,
        window: &Window,
        pal: Pal,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let rows = cells.len().div_ceil(COLUMNS);
        let selected = self.grid_focus.is_focused(window).then_some(self.selected);
        let padding = space::XS() + space::XXS();
        let cell_width =
            ((width - (padding + size::HAIRLINE()) * 2.0) / COLUMNS as f32).min(size::EMOJI_CELL());
        let chrome = type_scale::BODY().line_height
            + type_scale::CAPTION().line_height
            + size::EMOJI_CELL()
            + size::EMOJI_FOOTER()
            + space::SM() * 4.0
            + space::XS() * 2.0
            + size::HAIRLINE() * 4.0;
        let available = window.viewport_size().height - size::TITLEBAR() - chrome;
        let full_rows = (f32::from(available) / f32::from(size::EMOJI_CELL()))
            .floor()
            .clamp(1.0, VISIBLE_ROWS as f32);
        let list = uniform_list(
            "emoji-rows",
            rows,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| emoji_row(row, &cells, selected, cell_width, pal, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .w_full()
        .h(size::EMOJI_CELL() * (rows as f32).min(full_rows));
        div()
            .id("emoji-grid")
            .key_context(GRID_KEYS)
            .track_focus(&self.grid_focus)
            .on_action(
                cx.listener(|this, _: &CellLeft, window, cx| this.grid_key("left", window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CellRight, window, cx| this.grid_key("right", window, cx)),
            )
            .on_action(cx.listener(|this, _: &CellUp, window, cx| this.grid_key("up", window, cx)))
            .on_action(
                cx.listener(|this, _: &CellDown, window, cx| this.grid_key("down", window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PickCell, window, cx| this.grid_key("enter", window, cx)),
            )
            .when(rows > 0, |el| el.child(list))
            .when(rows == 0, |el| {
                el.child(
                    div()
                        .p(space::MD())
                        .with_text(type_scale::BODY())
                        .text_color(pal.fg_secondary)
                        .child("No emoji found"),
                )
            })
            .into_any_element()
    }

    fn footer(
        &self,
        label: Option<&'static str>,
        window: &Window,
        pal: Pal,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let mut footer = div()
            .id("emoji-footer")
            .px(space::MD())
            .h(size::EMOJI_FOOTER())
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(pal.border);
        if self.show_tones {
            return footer
                .children(TONES.into_iter().enumerate().map(|(tone, glyph)| {
                    track_focus_ring(
                        tone_button(glyph, pal)
                            .id(("emoji-tone", tone))
                            .when(tone == self.tone, |el| el.bg(pal.hover))
                            .on_click(cx.listener(move |picker, _, window, cx| {
                                picker.choose_tone(tone, window, cx);
                            })),
                        self.tone_stops.get(tone),
                        window,
                        pal,
                    )
                }))
                .into_any_element();
        }
        let glyph = TONES.get(self.tone).copied().unwrap_or("👋");
        footer = footer.child(
            div()
                .flex_1()
                .min_w_0()
                .with_text(type_scale::CAPTION())
                .text_color(pal.fg_secondary)
                .line_clamp(1)
                .child(label.unwrap_or("Skin tone")),
        );
        footer
            .child(track_focus_ring(
                tone_button(glyph, pal)
                    .id("emoji-tone-toggle")
                    .on_click(cx.listener(|picker, _, window, cx| {
                        picker.show_tones = true;
                        if let Some(focus) = picker.tone_stops.get(picker.tone) {
                            focus.focus(window, cx);
                        }
                        cx.notify();
                    })),
                Some(&self.tone_focus),
                window,
                pal,
            ))
            .into_any_element()
    }
}

fn tone_button(glyph: &'static str, pal: Pal) -> gpui::Stateful<gpui::Div> {
    div()
        .id("tone")
        .size(size::EMOJI_CELL())
        .rounded(radius::SM())
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .flex()
        .items_center()
        .justify_center()
        .font_family(tokens::emoji_font())
        .with_text(type_scale::BODY_LARGE())
        .child(glyph)
}

fn emoji_row(
    row: usize,
    cells: &[Cell],
    selected: Option<usize>,
    cell_width: Pixels,
    pal: Pal,
    cx: &Context<'_, EmojiPicker>,
) -> AnyElement {
    let start = row * COLUMNS;
    div()
        .w_full()
        .h(size::EMOJI_CELL())
        .px(space::XS() + space::XXS())
        .flex()
        .children(
            cells
                .iter()
                .enumerate()
                .skip(start)
                .take(COLUMNS)
                .map(|(index, cell)| {
                    let glyph = cell.glyph;
                    div()
                        .id(("emoji-cell", index))
                        .w(cell_width)
                        .h(size::EMOJI_CELL())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::SM())
                        .cursor_pointer()
                        .font_family(tokens::emoji_font())
                        .text_size(size::EMOJI_GLYPH())
                        .line_height(size::EMOJI_GLYPH())
                        .when(selected == Some(index), |el| el.bg(pal.hover))
                        .hover(move |style| style.bg(pal.hover))
                        .on_click(cx.listener(move |picker, _, window, cx| {
                            picker.pick(glyph, window, cx);
                        }))
                        .child(glyph)
                }),
        )
        .into_any_element()
}

fn current_picker(cx: &App) -> Option<Entity<EmojiPicker>> {
    cx.try_global::<EmojiPickerHandle>()
        .map(|handle| handle.0.clone())
        .filter(|picker| picker.read(cx).target.is_some())
}

/// Closes the tone palette first, then the popup on the next Escape.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(picker) = current_picker(cx) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        picker.update(cx, |picker, cx| {
            if picker.show_tones {
                picker.show_tones = false;
                picker.tone_focus.focus(window, cx);
                cx.notify();
            } else {
                picker.close(window, cx);
            }
        });
    });
    true
}

/// Traps Tab in the picker and its tone controls.
pub fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(picker) = current_picker(cx) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        picker.update(cx, |picker, cx| picker.step(forward, window, cx));
    });
    true
}

/// Bounds keyboard motion to a row or column, clamping a short last row.
fn grid_step(index: usize, len: usize, key: &str) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let index = index.min(last);
    let next = match key {
        "left" if !index.is_multiple_of(COLUMNS) => index - 1,
        "right" if !(index + 1).is_multiple_of(COLUMNS) => index + 1,
        "up" => index.checked_sub(COLUMNS).unwrap_or(index),
        "down" if index / COLUMNS < last / COLUMNS => index + COLUMNS,
        "left" | "right" | "down" => index,
        _ => return None,
    };
    Some(next.min(last))
}

#[cfg(test)]
mod tests {
    use super::{COLUMNS, grid_step};

    #[test]
    fn arrow_navigation_handles_empty_grids_edges_and_short_rows() {
        assert_eq!(grid_step(2, 20, "down"), Some(2 + COLUMNS));
        assert_eq!(grid_step(16, 20, "down"), Some(19));
        assert_eq!(grid_step(19, 20, "right"), Some(19));
        assert_eq!(grid_step(9, 20, "left"), Some(9));
        assert_eq!(grid_step(9, 20, "up"), Some(0));
        assert_eq!(grid_step(0, 0, "down"), None);
    }
}
