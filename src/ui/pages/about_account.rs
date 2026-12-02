//! x-web's "About this account" page (x.com/<handle>/about).
//!
//! The profile's ⋯ menu opens it. The facts come from the bundle's
//! AboutAccountQuery: the account's row, the date it joined, the country it
//! is based in (with x-web's inaccuracy note), how it connected and the
//! verification lines.

use gpui::{AnyElement, Context, KeyDownEvent, Render, Subscription, Window, div, prelude::*};

use crate::data::AccountAbout;
use crate::service::{self, ServiceEvent, ServiceEventBus};
use crate::ui::components::{self, avatar::avatar, status};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::nav::{self, Route};
use crate::ui::theme::{self, Pal};
use crate::ui::tokens::{self, WithTextStyle};

const BACK_STOP: isize = 420;
const FIRST_ROW_STOP: isize = BACK_STOP + 1;

/// The page's one read and its states.
#[derive(Default)]
enum Load {
    /// The read is in flight.
    #[default]
    Loading,
    /// What X answered.
    Ready(Box<AccountAbout>),
    /// Why the read failed.
    Failed(String),
}

/// x-web's About screen for one account.
pub struct AboutAccountPage {
    screen_name: String,
    load: Load,
    /// A reload's answer only applies to its own generation.
    generation: u64,
    /// Takes focus when the routed page first paints.
    focus_on_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl AboutAccountPage {
    /// Resolves the screen name's About facts.
    pub fn new(screen_name: String, cx: &mut Context<'_, Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(bus) = service::bus(cx) {
            subscriptions.push(cx.subscribe(
                &bus,
                |this: &mut Self, _: gpui::Entity<ServiceEventBus>, event: &ServiceEvent, cx| {
                    if matches!(event, ServiceEvent::Auth(_)) {
                        this.reload(cx);
                    }
                },
            ));
        }
        let mut page = Self {
            screen_name,
            load: Load::Loading,
            generation: 0,
            focus_on_open: true,
            _subscriptions: subscriptions,
        };
        page.reload(cx);
        page
    }

    /// Reads the screen again, dropping a stale answer.
    fn reload(&mut self, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.load = Load::Loading;
        let task = service::fetch_about_account(&self.screen_name, cx);
        cx.spawn(async move |this, cx| {
            let fetched = task.await;
            this.update(cx, |page, cx| {
                if page.generation == generation {
                    page.load = match fetched {
                        Ok(about) => Load::Ready(Box::new(about)),
                        Err(error) => Load::Failed(error),
                    };
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The header's title: the account's name, else its handle.
    fn title(&self) -> String {
        match &self.load {
            Load::Ready(about) if !about.user.name.is_empty() => about.user.name.clone(),
            _ => format!("@{}", self.screen_name),
        }
    }

    /// Builds the account facts in their reading and Tab order.
    #[expect(
        clippy::too_many_lines,
        reason = "the About facts must retain bundle reading order and optional rows"
    )]
    fn facts(
        about: &AccountAbout,
        pal: Pal,
        window: &Window,
        cx: &mut Context<'_, Self>,
        stop: &mut isize,
    ) -> AnyElement {
        let mut rows = div().flex().flex_col();
        if let Some(joined) = about.joined.as_deref() {
            rows = rows.child(tracked_fact(
                Icon::Calendar,
                "Date joined",
                &format!("Joined {joined}"),
                "about-joined",
                stop,
                pal,
                window,
                cx,
            ));
        }
        if let Some(country) = about.based_in.as_deref() {
            rows = rows.child(tracked_fact(
                Icon::LocationPin,
                "Account based in",
                &format!("Account based in {country}"),
                "about-based-in",
                stop,
                pal,
                window,
                cx,
            ));
            if !about.based_in_accurate {
                rows = rows.child(note(
                    "Country or region may not be accurate",
                    about.learn_more_url.as_deref(),
                    stop,
                    pal,
                    window,
                    cx,
                ));
            }
        }
        if let Some(source) = about.source.as_deref() {
            rows = rows.child(tracked_fact(
                Icon::Link,
                "Connected via",
                &format!("Connected via {source}"),
                "about-source",
                stop,
                pal,
                window,
                cx,
            ));
        }
        if about.id_verified {
            rows = rows.child(tracked_fact(
                Icon::VerifiedBlue,
                "ID Verified",
                "X checked this account's identity document.",
                "about-id-verified",
                stop,
                pal,
                window,
                cx,
            ));
        }
        if let Some(since) = about.verified_since.as_deref() {
            rows = rows.child(tracked_fact(
                Icon::VerifiedBlue,
                "Verified since",
                &format!("Verified since {since}"),
                "about-verified-since",
                stop,
                pal,
                window,
                cx,
            ));
        }
        if let Some(affiliate) = about.affiliate.as_deref() {
            rows = rows.child(tracked_fact(
                Icon::Briefcase,
                "Affiliated with",
                &format!("Affiliated with @{affiliate}"),
                "about-affiliate",
                stop,
                pal,
                window,
                cx,
            ));
        }
        rows.into_any_element()
    }

    /// Builds a link-bearing header and gives its back button the first stop.
    fn header(&mut self, window: &mut Window, cx: &mut Context<'_, Self>, pal: Pal) -> AnyElement {
        let has_back = nav::can_go_back(cx);
        let back_focus = crate::ui::focus::handle(cx, "about-account-back", BACK_STOP);
        if self.focus_on_open && has_back {
            window.focus(&back_focus, cx);
            self.focus_on_open = false;
        }
        let mut header = div()
            .id("about-account-header")
            .h(tokens::size::HEADER())
            .flex()
            .items_center()
            .px(tokens::space::LG());
        if has_back {
            let back = components::track_focus_ring(
                div()
                    .id("about-account-back-button")
                    .w(tokens::size::BUTTON())
                    .h(tokens::size::BUTTON())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(tokens::radius::PILL())
                    .hover(|style| style.bg(pal.hover))
                    .child(icon_el(
                        Icon::ArrowLeft,
                        pal.fg_secondary,
                        tokens::icon::SM(),
                    ))
                    .on_click(|_, _, cx| nav::navigate(cx, Route::Back))
                    .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                        if components::activates(event.keystroke.key.as_str()) {
                            nav::navigate(cx, Route::Back);
                        }
                    })),
                Some(&back_focus),
                window,
                pal,
            );
            header = header.child(div().ml(-tokens::space::SM()).child(back));
        }
        header
            .child(
                div()
                    .ml(if has_back {
                        tokens::space::XXL() + tokens::space::XS()
                    } else {
                        gpui::Pixels::ZERO
                    })
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .with_text(tokens::type_scale::TITLE())
                            .font_weight(tokens::weight::BOLD)
                            .truncate()
                            .child(self.title()),
                    )
                    .child(
                        div()
                            .with_text(tokens::type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .child("About this account"),
                    ),
            )
            .into_any_element()
    }
}

/// One fact: its glyph, label and sentence, as a labelled keyboard stop.
#[expect(
    clippy::too_many_arguments,
    reason = "a fact needs its copy, stable stop id, palette, window and page context"
)]
fn tracked_fact(
    icon: Icon,
    label: &str,
    value: &str,
    id: &'static str,
    stop: &mut isize,
    pal: Pal,
    window: &Window,
    cx: &mut Context<'_, AboutAccountPage>,
) -> AnyElement {
    let focus = crate::ui::focus::handle(cx, id, *stop);
    *stop += 1;
    let row = fact(icon, label, value, pal);
    components::track_focus_ring(row, Some(&focus), window, pal).into_any_element()
}

/// One fact row with its glyph, bold label and secondary value.
fn fact(icon: Icon, label: &str, value: &str, pal: Pal) -> gpui::Div {
    div()
        .w_full()
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .flex()
        .items_start()
        .gap(tokens::space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .child(icon_el(icon, pal.fg_secondary, tokens::icon::CONTEXT()))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(tokens::space::XXS())
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .font_weight(tokens::weight::BOLD)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .with_text(tokens::type_scale::BODY())
                        .text_color(pal.fg_secondary)
                        .child(value.to_owned()),
                ),
        )
}

/// x-web's note under an uncertain country, with its explainer link.
fn note(
    text: &str,
    learn_more: Option<&str>,
    stop: &mut isize,
    pal: Pal,
    window: &Window,
    cx: &mut Context<'_, AboutAccountPage>,
) -> AnyElement {
    let mut row = div()
        .w_full()
        .px(tokens::space::LG())
        .py(tokens::space::MD())
        .border_b_1()
        .border_color(pal.divider)
        .with_text(tokens::type_scale::CAPTION())
        .text_color(pal.fg_secondary)
        .child(text.to_owned());
    if let Some(url) = learn_more {
        let url = url.to_owned();
        let focus = crate::ui::focus::handle(cx, "about-learn-more", *stop);
        *stop += 1;
        let click_url = url.clone();
        let link = components::track_focus_ring(
            div()
                .id("about-learn-more")
                .mt(tokens::space::XS())
                .text_color(pal.accent)
                .cursor_pointer()
                .on_click(move |_, window, cx| open_learn_more(&click_url, window, cx))
                .on_key_down(cx.listener(move |_, event: &KeyDownEvent, window, cx| {
                    if components::activates(event.keystroke.key.as_str()) {
                        open_learn_more(&url, window, cx);
                    }
                }))
                .child("How it works"),
            Some(&focus),
            window,
            pal,
        );
        row = row.child(link);
    }
    row.into_any_element()
}

/// Opens x-web's explainer when its keyboard link is activated.
fn open_learn_more(url: &str, _window: &mut Window, cx: &mut gpui::App) {
    crate::shell::webview::open(url, "How it works", cx);
}

impl Render for AboutAccountPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let pal = theme::pal(cx);
        let header = self.header(window, cx, pal);
        let mut stop = FIRST_ROW_STOP;
        let body = match &self.load {
            Load::Loading => div()
                .flex_1()
                .child(status::inline_loading(pal))
                .into_any_element(),
            Load::Failed(error) => {
                log::debug!("About account read failed: {error}");
                div()
                    .flex_1()
                    .px(tokens::space::LG())
                    .py(tokens::space::MD())
                    .with_text(tokens::type_scale::BODY())
                    .text_color(pal.fg_secondary)
                    .child(status::ERROR_SENTENCE)
                    .into_any_element()
            }
            Load::Ready(about) => div()
                .id("about-account-body")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .child(account_row(about, pal, window, cx, &mut stop))
                .child(Self::facts(about, pal, window, cx, &mut stop))
                .into_any_element(),
        };
        crate::ui::pages::common::page(pal, header, body)
    }
}

/// The account row is the first selectable information row.
fn account_row(
    about: &AccountAbout,
    pal: Pal,
    window: &Window,
    cx: &mut Context<'_, AboutAccountPage>,
    stop: &mut isize,
) -> AnyElement {
    let focus = crate::ui::focus::handle(cx, "about-account-row", *stop);
    *stop += 1;
    components::track_focus_ring(
        div()
            .w_full()
            .px(tokens::space::LG())
            .py(tokens::space::MD())
            .flex()
            .items_center()
            .gap(tokens::space::MD())
            .border_b_1()
            .border_color(pal.divider)
            .child(avatar(&about.user, tokens::avatar::XXS(), pal))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .with_text(tokens::type_scale::BODY())
                            .font_weight(tokens::weight::BOLD)
                            .child(crate::ui::text::display(&about.user.name)),
                    )
                    .child(
                        div()
                            .with_text(tokens::type_scale::CAPTION())
                            .text_color(pal.fg_secondary)
                            .child(format!(
                                "@{}",
                                crate::ui::text::sanitize(&about.user.screen_name)
                            )),
                    ),
            ),
        Some(&focus),
        window,
        pal,
    )
    .into_any_element()
}

/// The Tab stops from the back button through the supplied account rows.
#[cfg(test)]
fn tab_stops(row_count: usize) -> Vec<isize> {
    (0..=row_count)
        .map(|index| BACK_STOP + index.cast_signed())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{BACK_STOP, tab_stops};

    #[test]
    fn about_page_tab_walk_starts_at_back_and_covers_rows_and_links() {
        let stops = tab_stops(7);
        assert_eq!(stops.first(), Some(&BACK_STOP));
        assert_eq!(stops.len(), 8);
        assert!(stops.windows(2).all(|pair| pair[0] + 1 == pair[1]));
    }
}
