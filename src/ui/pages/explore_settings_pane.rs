//! The Explore settings pane: x-web's location and personalization switches,
//! drawn bare so the routed page (compact windows) and the shell's dialog
//! (desktop) can host the same state and rows.
//!
//! The pane reads and writes the account's real Explore settings
//! (`guide/get_explore_settings` and `guide/set_explore_settings`, the
//! endpoints x-web uses when `responsive_web_trends_setting_new_endpoints` is
//! on, which it is for this account): the location switch decides whether the
//! trends follow the device's place, the location row opens the place picker
//! (/settings/explore/location on the web), and "Trends for you" turns
//! personalization on or off.
//!
//! A switch flips at once and then posts; a refused write flips back and says
//! so, the way x-web's own error handler does.

use std::rc::Rc;

use gpui::{AnyElement, Context, Render, Subscription, Window, div, prelude::*};
use log::warn;

use crate::data::ExploreSettings;
use crate::service;
use crate::service::ServiceEvent;
use crate::shell::toast;
use crate::ui::components::ClickHandler;
use crate::ui::components::settings_row::check_row;
use crate::ui::components::settings_row::{CheckDensity, CheckRow, CheckSide};
use crate::ui::components::status;
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::pages::common;
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{WithTextStyle, icon as icon_size, radius, space, type_scale, weight};

/// The pane's headings and rows, in x-web's order and wording.
const LOCATION_HEADING: &str = "Location";
const LOCATION_TITLE: &str = "Show content in this location";
const LOCATION_DETAIL: &str = "When this is on, you'll see what's happening around you right now.";
const LOCATIONS_LABEL: &str = "Explore locations";
const PERSONALIZATION_HEADING: &str = "Personalization";
const PERSONALIZATION_TITLE: &str = "Trends for you";
const PERSONALIZATION_DETAIL: &str =
    "You can personalize trends based on your location and who you follow.";

/// What a refused settings write says, x-web's own sentence for it.
const FAILED: &str = "Unable to update settings. Please try again later.";

/// The Explore settings pane; one entity per visit, so it loads its settings
/// again whenever it is opened.
pub struct ExploreSettingsPane {
    settings: Option<ExploreSettings>,
    error: Option<String>,
    /// The field whose write is in flight, so a second tap waits for it.
    in_flight: Option<&'static str>,
    /// Id of the newest settings read, so a stale answer is dropped.
    request: u64,
    /// The session switching from fixtures to live data moves the switches
    /// under us, so the pane reads them again when that happens.
    _subscriptions: Vec<Subscription>,
}

impl ExploreSettingsPane {
    /// Builds the pane and starts the settings read.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(&bus, |page, _bus, event: &ServiceEvent, cx| {
                if matches!(event, ServiceEvent::Auth(_)) {
                    page.fetch(cx);
                }
            }));
        }
        let mut page = Self {
            settings: None,
            error: None,
            in_flight: None,
            request: 0,
            _subscriptions: subscriptions,
        };
        page.fetch(cx);
        page
    }

    /// Re-reads the account's settings; the dialog calls it each time it opens.
    pub fn reload(&mut self, cx: &mut Context<'_, Self>) {
        self.fetch(cx);
    }

    /// Reads the account's Explore settings.
    fn fetch(&mut self, cx: &mut Context<'_, Self>) {
        self.request = self.request.wrapping_add(1);
        let request = self.request;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(service::fetch_explore_settings);
            let fetched = task.await;
            if let Err(err) = this.update(cx, |page, cx| page.apply(request, fetched, cx)) {
                warn!("explore settings pane closed before its read answered: {err}");
            }
        })
        .detach();
    }

    /// Applies a settings read unless a newer one started meanwhile.
    fn apply(
        &mut self,
        request: u64,
        fetched: Result<ExploreSettings, String>,
        cx: &mut Context<'_, Self>,
    ) {
        if request != self.request {
            return;
        }
        match fetched {
            Ok(settings) => self.settings = Some(settings),
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }

    /// Flips one switch: locally first, so the row answers the tap, then on the
    /// server.
    fn toggle(&mut self, field: &'static str, cx: &mut Context<'_, Self>) {
        if self.in_flight.is_some() {
            return;
        }
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        let location = field == "use_current_location";
        let previous = if location {
            settings.use_current_location = !settings.use_current_location;
            settings.use_current_location
        } else {
            settings.use_personalized_trends = !settings.use_personalized_trends;
            settings.use_personalized_trends
        };
        self.in_flight = Some(field);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task = cx.update(|cx| service::set_explore_setting(field, previous, cx));
            let outcome = task.await;
            if let Err(err) = this.update(cx, |page, cx| page.settle(field, previous, outcome, cx))
            {
                warn!("explore settings pane closed before its write answered: {err}");
            }
        })
        .detach();
    }

    /// Settles a finished write: a failure flips the switch back and says why.
    fn settle(
        &mut self,
        field: &'static str,
        sent: bool,
        outcome: Result<(), String>,
        cx: &mut Context<'_, Self>,
    ) {
        self.in_flight = None;
        if let Err(err) = outcome {
            warn!("explore setting {field}={sent} failed: {err}");
            if let Some(settings) = self.settings.as_mut() {
                if field == "use_current_location" {
                    settings.use_current_location = !sent;
                } else {
                    settings.use_personalized_trends = !sent;
                }
            }
            toast::show_message(cx, FAILED);
        }
        cx.notify();
    }

    /// The location row: the place the trends are pinned to and its chevron.
    fn locations_row(&self, pal: Pal) -> AnyElement {
        let description = self
            .settings
            .as_ref()
            .and_then(|settings| settings.places.first())
            .map(|place| place.name.clone());
        div()
            .id("explore-settings-locations")
            .flex()
            .items_center()
            .gap(space::MD())
            .py(space::MD())
            .rounded(radius::MD())
            .hover(move |style| style.bg(pal.hover))
            .on_click(|_, _, cx| {
                // The place picker is a page; a dialog would otherwise sit over
                // it after the route changes.
                crate::shell::explore_settings_sheet::dismiss(cx);
                nav::navigate(cx, Route::ExploreLocations);
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(space::XXS())
                    .child(
                        div()
                            .with_text(type_scale::BODY())
                            .font_weight(weight::BOLD)
                            .child(LOCATIONS_LABEL),
                    )
                    .when_some(description, |el, place| {
                        el.child(
                            div()
                                .with_text(type_scale::CAPTION())
                                .text_color(pal.fg_secondary)
                                .truncate()
                                .child(place),
                        )
                    }),
            )
            .child(icon_el(
                Icon::ChevronRight,
                pal.fg_secondary,
                icon_size::SM(),
            ))
            .into_any_element()
    }
}

impl Render for ExploreSettingsPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        self.body(pal, cx)
    }
}

impl ExploreSettingsPane {
    /// Flips the location switch.
    fn toggle_location(&mut self, cx: &mut Context<'_, Self>) {
        self.toggle("use_current_location", cx);
    }

    /// Flips the personalization switch.
    fn toggle_personalization(&mut self, cx: &mut Context<'_, Self>) {
        self.toggle("use_personalized_trends", cx);
    }

    /// The pane under the header: the loading, error or settings body.
    fn body(&self, pal: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        let Some(settings) = self.settings.as_ref().filter(|_| self.error.is_none()) else {
            return match self.error.as_deref() {
                Some(message) => {
                    log::debug!("explore settings read failed: {message}");
                    let weak = cx.weak_entity();
                    let retry: ClickHandler = Rc::new(move |_, cx| {
                        if let Some(page) = weak.upgrade() {
                            page.update(cx, ExploreSettingsPane::fetch);
                        }
                    });
                    status::error_state(status::ERROR_SENTENCE, retry, pal)
                }
                None => status::loading_state(pal),
            };
        };
        let mut rows = vec![
            section_heading(LOCATION_HEADING, true, pal),
            check_row(
                CheckRow {
                    id: "explore-settings-location",
                    label: LOCATION_TITLE,
                    explanation: LOCATION_DETAIL,
                    on: settings.use_current_location,
                    side: CheckSide::Trailing,
                    density: CheckDensity::Compact,
                    label_bold: true,
                    learn_more: None,
                },
                pal,
                {
                    let weak = cx.weak_entity();
                    move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                        if let Some(page) = weak.upgrade() {
                            page.update(cx, ExploreSettingsPane::toggle_location);
                        }
                    }
                },
            ),
        ];
        if !settings.use_current_location {
            rows.push(self.locations_row(pal));
        }
        rows.push(section_heading(PERSONALIZATION_HEADING, false, pal));
        rows.push(check_row(
            CheckRow {
                id: "explore-settings-personalization",
                label: PERSONALIZATION_TITLE,
                explanation: PERSONALIZATION_DETAIL,
                on: settings.use_personalized_trends,
                side: CheckSide::Trailing,
                density: CheckDensity::Compact,
                label_bold: true,
                learn_more: None,
            },
            pal,
            {
                let weak = cx.weak_entity();
                move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                    if let Some(page) = weak.upgrade() {
                        page.update(cx, ExploreSettingsPane::toggle_personalization);
                    }
                }
            },
        ));
        // x-web's rows run the pane's full width (their hover reaches the
        // edges) and carry their own 16px inset, so the pane itself adds no
        // horizontal padding.
        div()
            .id("explore-settings-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().py(space::MD()).flex().flex_col().children(rows))
            .into_any_element()
    }
}

/// A 20/24 bold section heading: x-web rules above every section but the
/// first (the dialog's head row closes that one), leaves 16px under it before
/// the heading, and 16px more before the rows (ref-settings-explore-1280.png:
/// the first row's ink sits 52px under the heading's, and the second section's
/// heading 20px under its rule).
fn section_heading(title: &'static str, first: bool, pal: Pal) -> AnyElement {
    let mut column = div().flex().flex_col().w_full();
    if !first {
        column = column
            .child(div().h(space::SM()))
            .child(common::divider(pal));
    }
    column
        .child(
            div()
                .px(space::LG())
                .pt(if first { space::XXS() } else { space::LG() })
                .pb(space::LG())
                .child(
                    common::text(div(), type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .child(title),
                ),
        )
        .into_any_element()
}
