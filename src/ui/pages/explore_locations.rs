//! The place picker behind Explore settings' "Explore locations" row, which
//! x-web serves at /settings/explore/location.
//!
//! The list is the account's own place list (the same
//! `guide/explore_locations_with_auto_complete` read the settings sheet uses);
//! x-web narrows it on the server with a `prefix` parameter, and this page
//! filters the one list it loaded as the field is typed, so a keystroke costs
//! no request.
//!
//! Picking a place pins the Explore trends to it (`set_explore_settings` with
//! `places: [id]`) and returns to the settings pane; a refused write stays
//! here and says why.

use std::rc::Rc;

use gpui::{AnyElement, Context, Entity, Render, Subscription, Window, div, prelude::*};
use log::warn;

use crate::data::ExplorePlace;
use crate::service::{self, ServiceEvent};
use crate::shell::toast;
use crate::ui::components::ClickHandler;
use crate::ui::components::header::header;
use crate::ui::components::{self, status};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::input::TextInput;
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle, icon as icon_size, radius, size, space, type_scale};

/// What a refused place write says, x-web's own sentence for it.
const FAILED: &str = "Unable to update settings. Please try again later.";

/// The place picker page.
pub struct ExploreLocationsPage {
    search: Entity<TextInput>,
    places: Vec<ExplorePlace>,
    /// The place ids the account had pinned, so the list can mark the current
    /// one the way x-web's checkmark does.
    selected: Vec<String>,
    error: Option<String>,
    loading: bool,
    /// True while a place is being written, so a double tap cannot race.
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl ExploreLocationsPage {
    /// Builds the page and loads the places and the current selection.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let search =
            cx.new(|cx| TextInput::new(cx, "Search locations").padding(gpui::Pixels::ZERO));
        let mut subscriptions = vec![cx.observe(&search, |_, _, cx| cx.notify())];
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(&bus, |page, _bus, event: &ServiceEvent, cx| {
                if matches!(event, ServiceEvent::Auth(_)) {
                    page.fetch(cx);
                }
            }));
        }
        let mut page = Self {
            search,
            places: Vec::new(),
            selected: Vec::new(),
            error: None,
            loading: true,
            saving: false,
            _subscriptions: subscriptions,
        };
        page.fetch(cx);
        page
    }

    /// Loads the place list and the account's current places.
    fn fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let places = cx.update(|cx| service::fetch_explore_locations("", cx));
            let settings = cx.update(service::fetch_explore_settings);
            let (places, settings) = (places.await, settings.await);
            if let Err(err) = this.update(cx, |page, cx| page.apply(places, settings, cx)) {
                warn!("locations page closed before its reads answered: {err}");
            }
        })
        .detach();
    }

    /// Applies the two reads.
    fn apply(
        &mut self,
        places: Result<Vec<ExplorePlace>, String>,
        settings: Result<crate::data::ExploreSettings, String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.loading = false;
        match places {
            Ok(places) => self.places = places,
            Err(message) => self.error = Some(message),
        }
        if let Ok(settings) = settings {
            self.selected = settings
                .places
                .into_iter()
                .map(|place| place.place_id)
                .collect();
        }
        cx.notify();
    }

    /// The places matching the search field, in the list's order.
    fn shown(&self, cx: &Context<'_, Self>) -> Vec<ExplorePlace> {
        let needle = self.search.read(cx).text().trim().to_lowercase();
        self.places
            .iter()
            .filter(|place| needle.is_empty() || place.name.to_lowercase().contains(&needle))
            .cloned()
            .collect()
    }

    /// Pins the trends to one place and returns to the settings pane.
    fn pick(&mut self, place: ExplorePlace, cx: &mut Context<'_, Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::set_explore_place(place.place_id.clone(), cx));
            let outcome = task.await;
            if let Err(err) = this.update(cx, |page, cx| page.settle(outcome, cx)) {
                warn!("locations page closed before its write answered: {err}");
            }
        })
        .detach();
    }

    /// Settles a finished write: a success returns to the settings pane.
    fn settle(&mut self, outcome: Result<(), String>, cx: &mut Context<'_, Self>) {
        self.saving = false;
        match outcome {
            Ok(()) => nav::navigate(cx, Route::ExploreSettings),
            Err(err) => {
                warn!("explore place write failed: {err}");
                toast::show_message(cx, FAILED);
                cx.notify();
            }
        }
    }

    /// The search pill x-web puts under the header.
    fn search_bar(&self, pal: Pal) -> AnyElement {
        let mut pill = div()
            .h(size::SEARCH())
            .w_full()
            .flex()
            .items_center()
            .pr(space::SM())
            .rounded(radius::PILL())
            .bg(pal.field_bg())
            .child(components::search_pill_leading(
                pal.fg_secondary,
                tokens::search_pill::HEADER_INSET(),
                tokens::search_pill::HEADER_TEXT(),
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.search.clone())
                    .into_any_element(),
            ));
        pill = pill.border_1().border_color(pal.field_border());
        div()
            .px(space::LG())
            .py(space::SM())
            .child(pill)
            .into_any_element()
    }

    /// One place row: the name, its kind when X sends one, and the checkmark
    /// on the account's current place.
    fn place_row(&self, place: &ExplorePlace, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let selected = self.selected.contains(&place.place_id);
        let label = match place.location_type.as_deref() {
            // x-web prints a city as "place, country"; a country stands alone.
            Some(kind) if kind != "Country" => format!("{}, {}", place.name, kind),
            _ => place.name.clone(),
        };
        let target = place.clone();
        div()
            .id(place.place_id.clone())
            .h(size::SETTINGS_ROW())
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(space::MD())
            .px(space::LG())
            .cursor_pointer()
            .hover(move |style| style.bg(pal.hover))
            .on_click(cx.listener(move |page, _, _, cx| page.pick(target.clone(), cx)))
            .child(div().with_text(type_scale::BODY()).truncate().child(label))
            .when(selected, |el| {
                el.child(icon_el(Icon::Check, pal.accent, icon_size::SM()))
            })
            .border_b_1()
            .border_color(pal.divider)
            .into_any_element()
    }
}

impl Render for ExploreLocationsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let back: ClickHandler = Rc::new(|_, cx| nav::navigate(cx, Route::Back));
        let header = header(
            "explore-locations-header",
            "Locations",
            None,
            Some(back),
            None,
            pal,
        );
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(message) = self.error.as_deref() {
            log::debug!("explore locations read failed: {message}");
            let retry: ClickHandler = {
                let weak = cx.weak_entity();
                Rc::new(move |_, cx| {
                    if let Some(page) = weak.upgrade() {
                        page.update(cx, ExploreLocationsPage::fetch);
                    }
                })
            };
            rows.push(status::error_state(status::ERROR_SENTENCE, retry, pal));
        } else if self.loading {
            rows.push(status::loading_state(pal));
        } else {
            for place in self.shown(cx) {
                rows.push(self.place_row(&place, pal, cx));
            }
        }
        let body = div()
            .id("explore-locations-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(self.search_bar(pal))
            .child(div().flex().flex_col().children(rows))
            .into_any_element();
        common::page(pal, header, body)
    }
}
