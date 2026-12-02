//! x-web's location picker for the composer, behind the toolbar's pin.
//!
//! x-web asks the browser for coordinates and sends them with the search term
//! to `geo/places`; a desktop app has no geolocation provider, so the term
//! alone is sent and the chosen place (with its `geo_search_request_id`) is
//! attached to the post's `geo`. The picker is x-web's 600px sheet: a search
//! field and the matching places under it.

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Global, Render, Window, div, prelude::*,
};

use crate::data::Place;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::TextInput;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, radius, size, space, type_scale, weight};

/// The picker; installed once by the shell.
pub struct PlaceSearch {
    open: bool,
    query: Entity<TextInput>,
    places: Vec<Place>,
    checking_settings: bool,
    loading: bool,
    error: Option<String>,
    focus: FocusHandle,
    /// Bumped per search, so a slow answer cannot replace a newer one.
    generation: u64,
}

/// Global handle to the picker; installed by the shell.
pub struct PlaceSearchHandle(pub Entity<PlaceSearch>);
impl Global for PlaceSearchHandle {}

impl PlaceSearch {
    /// A closed picker.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let query = cx.new(|cx| TextInput::new(cx, "Search places"));
        cx.subscribe(
            &query,
            |this: &mut Self, _, _: &crate::ui::input::InputEvent, cx| {
                let text = this.query.read(cx).text().to_owned();
                this.search(text, cx);
            },
        )
        .detach();
        Self {
            open: false,
            query,
            places: Vec::new(),
            checking_settings: false,
            loading: false,
            error: None,
            focus: cx.focus_handle(),
            generation: 0,
        }
    }

    /// Whether the picker is showing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closes the picker.
    pub fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.open = false;
        cx.notify();
    }

    /// Runs one search, guarded by the generation counter.
    fn search(&mut self, term: String, cx: &mut Context<'_, Self>) {
        if !self.open {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        cx.notify();
        let read = crate::service::search_places(&term, cx);
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match read {
                    Ok(places) => this.places = places,
                    Err(reason) => this.error = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Attaches the chosen place to the composer and closes the picker.
    fn choose(&mut self, place: &Place, cx: &mut Context<'_, Self>) {
        let Some(shell) = cx
            .try_global::<crate::shell::ShellHandle>()
            .map(|handle| handle.0.clone())
        else {
            return;
        };
        let place = place.clone();
        shell.update(cx, |this, cx| this.set_compose_place(Some(place), cx));
        self.close(cx);
    }
}

impl Render for PlaceSearch {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let close = cx.listener(|this: &mut PlaceSearch, _, _, cx| this.close(cx));
        let mut card = div()
            .id("place-search")
            .w(size::PLACE_SHEET())
            .max_h(size::SETTINGS_DIALOG_HEIGHT())
            .rounded(radius::MODAL())
            .bg(pal.bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.close(cx);
                }
            }))
            .child(header(pal, close))
            .child(
                div()
                    .px(space::LG())
                    .pb(space::MD())
                    .child(self.query.clone()),
            );
        card = card.child(div().h(size::HAIRLINE()).w_full().bg(pal.divider));
        let rows = self
            .places
            .iter()
            .enumerate()
            .map(|(index, place)| row(index, place, pal, cx))
            .collect::<Vec<_>>();
        card = card.child(
            div()
                .flex()
                .flex_col()
                .when(self.loading, |el| el.child(note(pal, "Searching places")))
                .when_some(self.error.clone(), |el, error| el.child(note(pal, &error)))
                .when(
                    rows.is_empty() && !self.loading && self.error.is_none(),
                    |el| el.child(note(pal, "No places match that search.")),
                )
                .children(rows),
        );
        div()
            .id("place-search-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this: &mut PlaceSearch, _, _, cx| this.close(cx)))
            .child(card.on_click(|_, _, cx| cx.stop_propagation()))
            .into_any_element()
    }
}

/// The picker's title bar: "Tag location" and a close button.
fn header(
    pal: Pal,
    close: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .h(size::HEADER())
        .px(space::LG())
        .flex()
        .items_center()
        .gap(space::MD())
        .child(
            div()
                .id("place-search-close")
                .size(size::ACTION_TARGET())
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(pal.hover))
                .on_click(close)
                .child(icon_el(Icon::Close, pal.fg, size::COMPOSE_TOOL_GLYPH())),
        )
        .child(
            div()
                .with_text(type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(pal.fg)
                .child("Tag location"),
        )
        .into_any_element()
}

/// One place: its pin, its name and the fuller name under it.
fn row(index: usize, place: &Place, pal: Pal, cx: &mut Context<'_, PlaceSearch>) -> AnyElement {
    let chosen = place.clone();
    let detail = if place.full_name.is_empty() {
        place.kind.clone()
    } else {
        place.full_name.clone()
    };
    div()
        .id(("place-row", index))
        .min_h(size::PLACE_ROW())
        .px(space::LG())
        .py(space::MD())
        .flex()
        .items_center()
        .gap(space::MD())
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover))
        .on_click(cx.listener(move |this, _, _, cx| this.choose(&chosen, cx)))
        .child(icon_el(
            Icon::LocationPin,
            pal.fg_secondary,
            tokens::icon::CONTEXT(),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .with_text(type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .text_color(pal.fg)
                        .child(crate::ui::text::display(&place.name)),
                )
                .when(!detail.is_empty(), |el| {
                    el.child(
                        div()
                            .with_text(type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .child(detail),
                    )
                }),
        )
        .into_any_element()
}

/// A one-line state under the search field.
fn note(pal: Pal, text: &str) -> AnyElement {
    div()
        .px(space::LG())
        .py(space::LG())
        .child(
            div()
                .with_text(type_scale::BODY())
                .text_color(pal.fg_secondary)
                .child(text.to_owned()),
        )
        .into_any_element()
}

/// The page holding "Add location information to your posts", the switch X
/// requires before it tags a post with a place. It is the same page the
/// settings webview opens for "Location information" (settings-location-info).
const LOCATION_SETTINGS_URL: &str = "https://x.com/settings/location_information";

/// Opens the picker only when X allows location information on posts.
pub fn open(window: &mut Window, cx: &mut App) {
    if crate::service::use_fixtures(cx) {
        open_picker(window, cx);
        return;
    }
    let Some(picker) = cx
        .try_global::<PlaceSearchHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    picker.update(cx, |this, cx| {
        if this.checking_settings || this.open {
            return;
        }
        this.checking_settings = true;
        let read = crate::service::fetch_geo_enabled(cx);
        cx.spawn(async move |picker, cx| {
            let result = read.await;
            picker
                .update(cx, |picker, _| picker.checking_settings = false)
                .ok();
            cx.update(|cx| {
                super::with_compose_window(cx, move |window, cx| {
                    if !super::shell_handle(cx).is_some_and(|shell| shell.read(cx).show_compose) {
                        return;
                    }
                    finish_settings_check(result, window, cx);
                });
            });
        })
        .detach();
    });
}

fn finish_settings_check(result: Result<bool, String>, window: &mut Window, cx: &mut App) {
    match result {
        Ok(true) => open_picker(window, cx),
        Ok(false) => super::confirm::ask(
            "Add location information to your posts",
            Some("Turn on location information in your X settings, then choose a place here."),
            "Open X settings",
            false,
            |cx| super::webview::open(LOCATION_SETTINGS_URL, "Location information", cx),
            cx,
        ),
        Err(_) => super::toast::show_message(cx, "Couldn't check your location setting on X."),
    }
}

fn open_picker(window: &mut Window, cx: &mut App) {
    let Some(picker) = cx
        .try_global::<PlaceSearchHandle>()
        .map(|handle| handle.0.clone())
    else {
        return;
    };
    picker.update(cx, |picker, cx| {
        picker.open = true;
        picker.generation = picker.generation.wrapping_add(1);
        picker.loading = true;
        picker.error = None;
        picker.places.clear();
        picker
            .query
            .update(cx, |query, cx| query.set_text("", window, cx));
        picker.focus.focus(window, cx);
        cx.notify();
    });
    picker.update(cx, |picker, cx| picker.search(String::new(), cx));
}

/// Closes the picker if it is up; returns whether it closed something.
pub fn dismiss(cx: &mut App) -> bool {
    let Some(picker) = cx
        .try_global::<PlaceSearchHandle>()
        .map(|handle| handle.0.clone())
    else {
        return false;
    };
    if !picker.read(cx).is_open() {
        return false;
    }
    picker.update(cx, PlaceSearch::close);
    true
}

#[cfg(test)]
mod tests {
    use super::LOCATION_SETTINGS_URL;

    #[test]
    fn the_location_prompt_opens_the_location_information_setting() {
        assert_eq!(
            LOCATION_SETTINGS_URL,
            "https://x.com/settings/location_information"
        );
        assert!(
            LOCATION_SETTINGS_URL.starts_with("https://x.com/settings/"),
            "a setting lives under x.com's settings routes"
        );
    }
}
