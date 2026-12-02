//! Settings: x-web's two-pane layout — the section menu on the left and the
//! selected section's detail on the right.
//!
//! The menu lists X's sections in its order. Rows that hold an x.com account
//! setting open that page on x.com in the signed-in webview (off-domain
//! learn-more links go to the browser); the switches xrs can honour (theme,
//! display, zoom, reduce motion, autoplay, toasts, desktop notifications,
//! link handling) live in their X sections and write to `settings.json`, and
//! signing out stays on the account section.

mod keyboard;

use std::rc::Rc;

pub(crate) use keyboard::bind_keys;
use keyboard::{Stop, control};

use crate::prefs;
use crate::service;
use crate::ui::components::avatar::avatar;
use crate::ui::components::button::{ButtonSize, ButtonVariant, button};
use crate::ui::icons::{Icon, icon_el};
use crate::ui::pages::common;
use crate::ui::theme::{self, Pal, ThemeChoice};
use crate::ui::tokens::{
    self, avatar as avatar_size, breakpoint, icon as icon_size, radius, size, space, type_scale,
    weight,
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, Pixels, Render, ScrollHandle, Styled, Window, div,
    prelude::*,
};

/// The settings menu in X's order.
const SECTIONS: [&str; 10] = [
    "Your account",
    "Monetization",
    "Premium",
    "Security and account access",
    "Privacy and safety",
    "Notifications",
    "Sports",
    "Accessibility, display, and languages",
    "Additional resources",
    "Help Center",
];

/// The detail pane's heading for each section: x-web titles the pane in title
/// case even though the menu lists the same sections in sentence case.
const DETAIL_TITLES: [&str; 10] = [
    "Your Account",
    "Monetization",
    "Premium",
    "Security and Account Access",
    "Privacy and safety",
    "Notifications",
    "Sports",
    "Accessibility",
    "Additional resources",
    "Help Center",
];

/// Index of the section opened by default.
const ACCOUNT_SECTION: usize = 0;

/// A switch's setter: applied when the row is clicked.
type Toggle = Rc<dyn Fn(&mut App, bool)>;

/// Settings surface whose sections switch theme, motion and the session.
pub struct SettingsPage {
    section: usize,
    /// The account-wide quality filter, once the Notifications pane read it.
    quality_filter: Option<bool>,
    quality_load: Option<gpui::Task<()>>,
    /// On a compact window the menu and the detail are separate screens: a
    /// section row pushes the detail and its back arrow returns to the menu.
    detail_open: bool,
    /// The menu column's scroll, for its own scrollbar.
    menu_scroll: ScrollHandle,
    /// The detail column's scroll, for its own scrollbar.
    detail_scroll: ScrollHandle,
    /// Whether the extra layout frame that lets the pane bars read their
    /// columns' bounds has been asked for.
    bars_sized: bool,
}

impl SettingsPage {
    /// Builds the settings page with the account section selected.
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let _ = cx;
        Self {
            section: ACCOUNT_SECTION,
            quality_filter: None,
            quality_load: None,
            detail_open: false,
            menu_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            bars_sized: false,
        }
    }

    /// Builds the page on one section, for a deep link such as the
    /// notification gear's; out-of-range values fall back to the first.
    pub fn for_section(section: usize, cx: &mut Context<'_, Self>) -> Self {
        let _ = cx;
        Self {
            section: section.min(SECTIONS.len().saturating_sub(1)),
            quality_filter: None,
            quality_load: None,
            // On a compact window a deep link opens that section's detail.
            detail_open: section < SECTIONS.len(),
            menu_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            bars_sized: false,
        }
    }

    /// The left pane: the title, the search box and the section list.
    fn menu(
        &self,
        p: Pal,
        narrow: bool,
        compact: bool,
        width: Pixels,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mut menu = div()
            .id("settings-menu")
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(narrow, Styled::w_full)
            .when(!narrow, |el| {
                // x-web splits the page roughly 40/60 between the menu and the
                // detail pane, with a hairline between them.
                el.w(width)
                    .overflow_y_scroll()
                    .track_scroll(&self.menu_scroll)
                    .border_r_1()
                    .border_color(p.divider)
            });
        // The phone layout gets x-web's back-title-handle bar; wider windows
        // keep the 53px title bar with the title in a 16px gutter.
        let header = if compact {
            common::back_title_handle("settings-header", "Settings", true, None, p, cx)
        } else {
            div()
                .h(size::HEADER())
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(space::LG())
                .child(
                    common::text(div(), type_scale::TITLE())
                        .font_weight(weight::BOLD)
                        .child("Settings"),
                )
                .into_any_element()
        };
        menu = menu
            .child(header)
            // The search field sits in an 8px gutter of its own (x-web:
            // 53..113, the pill at 61), and the section rows start below it.
            .child(
                div()
                    .p(space::SM())
                    .child(search_pill(p, cx)),
            );
        for (index, label) in SECTIONS.into_iter().enumerate() {
            // Below the two-pane width the menu is a list of links: nothing is
            // shown beside it, so no row is marked as open.
            let selected = !narrow && index == self.section;
            menu = menu.child(menu_row(
                index,
                label,
                selected,
                narrow,
                p,
                &self.menu_scroll,
                cx,
            ));
        }
        menu.into_any_element()
    }

    /// The compact detail screen's bar: back to the menu, and the section name.
    fn detail_bar(&self, p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        div()
            .h(crate::ui::components::header::header_row())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(space::MD())
            .px(space::MD())
            .child(control(
                div()
                    .id("settings-detail-back")
                    .size(size::ACTION_TARGET())
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |style| style.bg(p.hover))
                    .child(icon_el(Icon::ArrowLeft, p.fg, icon_size::SM())),
                Stop::Back,
                p,
                None,
                cx,
                |this, window, cx| {
                    this.detail_open = false;
                    window.focus(&Stop::Section(this.section).focus(cx), cx);
                    cx.notify();
                },
            ))
            .child(
                common::text(div(), type_scale::TITLE())
                    .font_weight(weight::BOLD)
                    .truncate()
                    .child(self.title().to_owned()),
            )
            .into_any_element()
    }

    /// The right pane: the section's heading (unless the compact bar already
    /// names it), its explanation and its rows.
    fn detail(
        &mut self,
        p: Pal,
        dark: bool,
        show_title: bool,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mut column = div()
            .id("settings-detail")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .flex()
            .flex_col();
        let (description, body) = self.section_body(p, dark, cx);
        {
            // x-web's detail pane opens with the same 53px bar as the menu, so
            // both panes' headers end on the same line.
            if show_title {
                column = column.child(
                    div()
                        .h(size::HEADER())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px(space::LG())
                        .child(
                            common::text(div(), type_scale::TITLE())
                                .font_weight(weight::BOLD)
                                .child(self.title().to_owned()),
                        ),
                );
            }
            // The section's explanation is a 12px-padded block of 13px text,
            // and the rows begin 12px under it.
            column = column
                .child(
                    div().px(space::LG()).py(space::MD()).child(
                        common::text(div(), type_scale::CAPTION())
                            .text_color(p.fg_secondary)
                            .child(description),
                    ),
                )
                .child(div().px(space::LG()).pt(space::MD()).child(body));
        }
        column.into_any_element()
    }

    /// The selected section's detail heading.
    fn title(&self) -> &'static str {
        DETAIL_TITLES
            .get(self.section)
            .copied()
            .unwrap_or("Settings")
    }

    /// The selected section's explanation and rows.
    fn section_body(
        &mut self,
        p: Pal,
        dark: bool,
        cx: &mut Context<'_, Self>,
    ) -> (&'static str, AnyElement) {
        let body = match self.section {
            0 => Self::account(p, &self.detail_scroll, cx),
            1 => Self::monetization(p, cx),
            2 => Self::premium(p, cx),
            3 => Self::security(p, cx),
            4 => Self::privacy(p, cx),
            5 => self.notifications(p, cx),
            6 => Self::sports(p, cx),
            7 => self.accessibility(p, dark, cx),
            8 => self.resources(p, cx),
            _ => Self::help(p, cx),
        };
        (description(self.section), body)
    }

    /// The account section: X's four account rows plus signing out.
    fn account(p: Pal, scroll: &ScrollHandle, cx: &mut Context<'_, Self>) -> AnyElement {
        let rows = vec![
            unavailable_row(
                "settings-account-info",
                Icon::Person,
                "Account information",
                "See your account information like your phone number and email address.",
                p,
                cx,
            ),
            unavailable_row(
                "settings-password",
                Icon::Lock,
                "Change your password",
                "Change your password at any time.",
                p,
                cx,
            ),
            unavailable_row(
                "settings-archive",
                Icon::ArrowDown,
                "Download an archive of your data",
                "Get insights into the type of information stored for your account.",
                p,
                cx,
            ),
            unavailable_row(
                "settings-deactivate",
                Icon::Like,
                "Deactivate your account",
                "Find out how you can deactivate your account.",
                p,
                cx,
            ),
            logout_row(p, scroll, cx),
        ];
        rows_column(rows)
    }

    /// Monetization: X's creator earnings rows.
    fn monetization(p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        rows_column(vec![
            static_row(
                "settings-subscriptions",
                "Subscriptions",
                "Manage paid subscriptions to accounts you support.",
                p,
                cx,
            ),
            static_row(
                "settings-payouts",
                "Payouts",
                "See your earnings and where they are paid out.",
                p,
                cx,
            ),
            static_row(
                "settings-ads-revenue",
                "Ads revenue sharing",
                "Share in the revenue from ads in your replies.",
                p,
                cx,
            ),
        ])
    }

    /// Premium: the subscription upsell.
    fn premium(p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        rows_column(vec![
            static_row(
                "settings-premium-plan",
                "Premium plans",
                "Compare the plans and what each one includes.",
                p,
                cx,
            ),
            static_row(
                "settings-premium-billing",
                "Billing and payments",
                "Update the payment method for your subscription.",
                p,
                cx,
            ),
        ])
    }

    /// Security: X's account access rows.
    fn security(p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        rows_column(vec![
            static_row(
                "settings-security",
                "Security",
                "Two-factor authentication, password and login requests.",
                p,
                cx,
            ),
            static_row(
                "settings-apps",
                "Apps and sessions",
                "The apps and devices that can access your account.",
                p,
                cx,
            ),
            static_row(
                "settings-connected",
                "Connected accounts",
                "Accounts you have linked to your X account.",
                p,
                cx,
            ),
            static_row(
                "settings-delegate",
                "Delegate",
                "Let other accounts post for you.",
                p,
                cx,
            ),
        ])
    }

    /// Privacy: the account's privacy values, which only x.com can change.
    fn privacy(p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        // The viewer's protection state is the only live value this pane can
        // read; x-web's page is a list of destinations under three headings.
        let mut rows = vec![group_heading("Your X activity", true, p)];
        rows.extend(privacy_activity(p, cx));
        rows.push(group_heading("Data sharing and personalization", false, p));
        rows.extend(privacy_data(p, cx));
        rows.push(group_heading("Learn more about privacy on X", false, p));
        rows.push(link_rows(
            vec![
                ("settings-privacy-center", "Privacy center"),
                ("settings-privacy-policy", "Privacy policy"),
                ("settings-contact", "Contact us"),
            ],
            p,
            cx,
        ));
        rows_column(rows)
    }

    /// Notifications: the one switch xrs honours plus X's read-only rows.
    fn notifications(&mut self, p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        self.load_quality_filter(cx);
        // x-web's pane is two destinations; the toast switch is xrs's own
        // local preference, so it follows them.
        let filters = unavailable_row(
            "settings-notif-filters",
            Icon::Sliders,
            "Filters",
            "Choose the notifications you’d like to see — and those you don’t.",
            p,
            cx,
        );
        let preferences = unavailable_row(
            "settings-notif-preferences",
            Icon::Notifications,
            "Preferences",
            "Select your preferences by notification type.",
            p,
            cx,
        );
        let toasts = toggle_row(
            ToggleText {
                id: "show-toasts",
                title: "Confirmation toasts",
                description: "Show a short confirmation after copying a post link or text.",
            },
            prefs::show_toasts(cx),
            p,
            &self.detail_scroll,
            cx,
            prefs::set_show_toasts,
        );
        let desktop = toggle_row(
            ToggleText {
                id: "notify-desktop",
                title: "Desktop notifications",
                description: "Show a Windows notification when new notifications or messages arrive while xrs is in the background.",
            },
            prefs::notify_desktop(cx),
            p,
            &self.detail_scroll,
            cx,
            prefs::set_notify_desktop,
        );
        // x-web's Filters page carries the account-wide quality filter; xrs
        // reads it from the legacy settings payload and writes it back alone.
        let quality_weak = cx.weak_entity();
        let quality = toggle_row(
            ToggleText {
                id: "notifications-quality-filter",
                title: "Quality filter",
                description: "Hide potentially sensitive, low-quality, or spammy notifications.",
            },
            self.quality_filter.unwrap_or(false),
            p,
            &self.detail_scroll,
            cx,
            move |cx: &mut App, on: bool| {
                if let Some(page) = quality_weak.upgrade() {
                    page.update(cx, |page, cx| page.set_quality_filter(on, cx));
                }
            },
        );
        rows_column(vec![filters, desktop, quality, preferences, toasts])
    }

    /// Reads the quality filter once, the first time the Notifications pane
    /// draws.
    fn load_quality_filter(&mut self, cx: &mut Context<'_, Self>) {
        if self.quality_filter.is_some() || self.quality_load.is_some() {
            return;
        }
        let task = service::fetch_quality_filter(cx);
        self.quality_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |page: &mut Self, cx| {
                page.quality_load = None;
                if let Ok(value) = result {
                    page.quality_filter = Some(value);
                    cx.notify();
                }
            }) {
                log::debug!("settings page closed before the quality filter arrived: {error}");
            }
        }));
    }

    /// Writes the quality filter and keeps the switch where the reader put it
    /// until X answers.
    fn set_quality_filter(&mut self, on: bool, cx: &mut Context<'_, Self>) {
        self.quality_filter = Some(on);
        cx.notify();
        let weak = cx.weak_entity();
        service::write(
            "AccountSettings",
            move |api| {
                api.set_quality_filter(on)?;
                Ok(String::new())
            },
            Rc::new(move |cx, outcome| {
                if let Err(reason) = outcome {
                    crate::shell::toast::show_message(cx, &reason);
                    if let Some(page) = weak.upgrade() {
                        page.update(cx, |page, cx| {
                            page.quality_filter = Some(!on);
                            cx.notify();
                        });
                    }
                }
            }),
            cx,
        );
    }

    /// Sports: the personalization rows X shows for sports content.
    fn sports(p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        rows_column(vec![
            static_row(
                "settings-sports-teams",
                "Teams",
                "Pick the teams whose games and news you follow.",
                p,
                cx,
            ),
            static_row(
                "settings-sports-leagues",
                "Leagues",
                "Pick the leagues and competitions you follow.",
                p,
                cx,
            ),
        ])
    }

    /// Accessibility, display, and languages: theme, motion and text size.
    fn accessibility(&self, p: Pal, _dark: bool, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut rows = vec![group_heading("Vision", true, p)];
        rows.push(inert_switch_row(
            "settings-contrast",
            "Increase color contrast",
            "Improves legibility by increasing the contrast between text and background colors.",
            p,
            cx,
        ));
        rows.push(group_heading("Motion", false, p));
        // Reduce motion is the one switch here xrs honours itself.
        rows.push(toggle_row(
            ToggleText {
                id: "reduce-motion",
                title: "Reduce motion",
                description: "Limits the amount of in-app animations, including live engagement counts.",
            },
            prefs::reduce_motion(cx),
            p,
            &self.detail_scroll,
            cx,
            prefs::set_reduce_motion,
        ));
        // xrs's autoplay switch stands in for x-web's network picker.
        rows.push(toggle_row(
            ToggleText {
                id: "autoplay-videos",
                title: "Autoplay videos",
                description: "Plays timeline videos muted unless Reduce motion is on.",
            },
            prefs::autoplay_videos_enabled(cx),
            p,
            &self.detail_scroll,
            cx,
            prefs::set_autoplay_videos,
        ));
        rows.push(group_heading("Media", false, p));
        rows.push(inert_switch_row(
            "settings-alt-text",
            "Receive image description reminder",
            "Enables a reminder to add image descriptions before a post can be sent.",
            p,
            cx,
        ));
        rows.push(group_heading(
            "Learn more about accessibility at X",
            false,
            p,
        ));
        rows.push(link_row(
            "settings-accessibility-x",
            "Accessibility at X",
            p,
            cx,
        ));
        // Display is xrs's own: x-web keeps it on a sibling page.
        rows.push(self.display_group(p, cx));
        rows_column(rows)
    }

    /// The Display group xrs keeps in this pane: the theme pills, the text
    /// size stops and the language row (x-web moves these to a sibling page).
    fn display_group(&self, p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        // The pills list every choice, "Use device setting" first; the
        // palette the preview text sits on is the resolved one.
        let current = prefs::theme_choice(cx);
        let dark = theme::kind(cx).is_dark();
        let theme = div()
            .flex()
            .flex_col()
            .gap(space::SM())
            .child(
                common::text(div(), type_scale::BODY())
                    .font_weight(weight::BOLD)
                    .child("Theme"),
            )
            .child(
                div().flex().flex_wrap().gap(space::MD()).children(
                    ThemeChoice::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(index, choice)| {
                            theme_choice(
                                match choice {
                                    ThemeChoice::System => "theme-system",
                                    ThemeChoice::Dark => "theme-dark",
                                    ThemeChoice::Dim => "theme-dim",
                                    ThemeChoice::Light => "theme-light",
                                },
                                choice.label(),
                                current == choice,
                                p,
                                dark,
                                choice,
                                Stop::Theme(index),
                                &self.detail_scroll,
                                cx,
                            )
                        }),
                ),
            )
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(size::SETTINGS_ROW_GAP())
            .child(group_heading("Display", false, p))
            .child(theme)
            .child(font_size_row(p, &self.detail_scroll, cx))
            .child(value_row(
                "settings-language",
                "Display language",
                "English",
                p,
                cx,
            ))
            .into_any_element()
    }

    /// Additional resources: X's links to its other products.
    fn resources(&self, p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        // x-web's Additional resources page: three groups of outbound links.
        let mut rows = vec![group_heading("Release notes", true, p)];
        rows.push(link_rows(
            vec![("settings-release-notes", "Release notes")],
            p,
            cx,
        ));
        rows.push(group_heading("Legal", false, p));
        rows.push(link_rows(
            vec![
                ("settings-ads-business", "Ads & Business"),
                ("settings-cookies", "Cookies"),
                ("settings-imprint", "Imprint"),
                ("settings-mstv", "MStV Transparenzangaben"),
                ("settings-privacy", "Privacy"),
                ("settings-terms", "Terms"),
            ],
            p,
            cx,
        ));
        rows.push(group_heading("Miscellaneous", false, p));
        rows.push(link_rows(
            vec![
                ("settings-about", "About"),
                ("settings-accessibility", "Accessibility"),
                ("settings-careers", "Careers"),
                ("settings-developers", "Developers"),
                ("settings-get-app", "Get App"),
                ("settings-grok", "Grok"),
                ("settings-help", "Help"),
                ("settings-imagine", "Imagine"),
                ("settings-news", "News"),
            ],
            p,
            cx,
        ));
        // xrs's own opt-in next to About: claims only the xrs: scheme.
        rows.push(group_heading("xrs", false, p));
        rows.push(toggle_row(
            ToggleText {
                id: "settings-open-links",
                title: "Open x.com links in xrs",
                description: "Claims the xrs: scheme only; http and https still open in your browser.",
            },
            crate::protocol::registered(cx),
            p,
            &self.detail_scroll,
            cx,
            crate::protocol::set_registered,
        ));
        rows_column(rows)
    }

    /// Help Center: the link out to X's support site.
    fn help(p: Pal, cx: &mut Context<'_, Self>) -> AnyElement {
        rows_column(vec![
            static_row(
                "settings-help-center",
                "Help Center",
                "Answers to common questions about using X.",
                p,
                cx,
            ),
            static_row(
                "settings-help-safety",
                "Safety and privacy",
                "How to stay safe and in control on X.",
                p,
                cx,
            ),
        ])
    }
}

/// X's one-line explanation of each section.
fn description(section: usize) -> &'static str {
    match section {
        0 => {
            "See information about your account, download an archive of your \
             data, or learn about your account deactivation options"
        }
        1 => "See how you can make money on X and manage your payouts.",
        2 => "Upgrade your account to unlock more of X.",
        3 => {
            "Manage your account's security, the apps that can use it and the \
              accounts linked to it."
        }
        4 => "Manage what information you see and share on X.",
        5 => {
            "Select the kinds of notifications you get about your activities, \
              interests, and recommendations."
        }
        6 => "Choose the teams and leagues whose sports coverage you follow.",
        7 => {
            "Manage aspects of your X experience such as limiting color \
             contrast and motion. These settings affect all the X accounts on \
             this browser."
        }
        8 => {
            "Check out other places for helpful information to learn more \
             about X products and services"
        }
        _ => "Get help with your X account and find answers to common questions.",
    }
}

/// Privacy and safety's first group: x-web's eight inert destinations.
fn privacy_activity(p: Pal, cx: &mut Context<'_, SettingsPage>) -> Vec<AnyElement> {
    [
        (
            "settings-audience",
            Icon::People,
            "Audience, media and tagging",
            "Manage what information you allow other people on X to see.",
        ),
        (
            "settings-your-posts",
            Icon::Pencil,
            "Your posts",
            "Manage the information associated with your posts.",
        ),
        (
            "settings-content",
            Icon::Topics,
            "Content you see",
            "Decide what you see on X based on your preferences like interests",
        ),
        (
            "settings-mute",
            Icon::Mute,
            "Mute and block",
            "Manage the accounts, words, and notifications that you’ve muted or blocked.",
        ),
        (
            "settings-chat",
            Icon::ChatBubble,
            "Chat",
            "Manage who can message you directly.",
        ),
        (
            "settings-spaces",
            Icon::Mic,
            "Spaces",
            "Manage who can see your Spaces listening activity",
        ),
        (
            "settings-discoverability",
            Icon::Contacts,
            "Discoverability and contacts",
            "Control your discoverability settings and manage contacts you’ve imported.",
        ),
        (
            "settings-about-account",
            Icon::Globe,
            "About your account",
            "Manage the location associated with your account",
        ),
    ]
    .into_iter()
    .map(|(id, icon, title, subtitle)| unavailable_row(id, icon, title, subtitle, p, cx))
    .collect()
}

/// Privacy and safety's second group: data sharing and personalization.
fn privacy_data(p: Pal, cx: &mut Context<'_, SettingsPage>) -> Vec<AnyElement> {
    [
        (
            "settings-ads-preferences",
            Icon::ArrowUpRight,
            "Ads preferences",
            "Manage your ads experience on X.",
        ),
        (
            "settings-cookie-preferences",
            Icon::MoreCircle,
            "Cookie preferences",
            "Manage your cookie experience on X.",
        ),
        (
            "settings-inferred-identity",
            Icon::Person,
            "Inferred identity",
            "Allow X to personalize your experience with your inferred activity, e.g. activity on devices you use.",
        ),
        (
            "settings-business-partners",
            Icon::Briefcase,
            "Data sharing with business partners",
            "Allow sharing of additional information with X’s business partners.",
        ),
        (
            "settings-location-info",
            Icon::LocationPin,
            "Location information",
            "Manage the location information X uses to personalize your experience.",
        ),
        (
            "settings-grok-collaborators",
            Icon::Grok,
            "Grok & Third-party Collaborators",
            "Allow your public data as well as your interactions, inputs, and results with Grok and xAI to be shared with third-party collaborators.",
        ),
    ]
    .into_iter()
    .map(|(id, icon, title, subtitle)| unavailable_row(id, icon, title, subtitle, p, cx))
    .collect()
}

/// A 20/800 group heading inside a pane, under x-web's hairline unless it
/// opens the pane.
fn group_heading(title: &'static str, first: bool, p: Pal) -> AnyElement {
    let mut column = div().flex().flex_col().w_full();
    if !first {
        // The pane's rows sit in a 16px gutter, so the rule reaches back out
        // to the pane's edges the way x-web's full-width hairline does.
        column = column
            .child(div().h(space::MD()))
            .child(div().mx(-space::LG()).child(common::divider(p)));
    }
    column
        .child(
            // The pane's rows already sit in a 16px gutter, so the heading
            // only needs the few pixels x-web leaves above its 20/800 line;
            // the -16px bottom margin pulls the first row back to the 8px gap
            // x-web leaves under a heading (its rows sit on a 72px pitch).
            div()
                .pt(space::XS())
                .pb(space::XS())
                .mb(-space::LG())
                .child(
                    common::text(div(), type_scale::TITLE())
                        .font_weight(weight::HEAVY)
                        .child(title),
                ),
        )
        .into_any_element()
}

/// An outbound "learn more" row: the label alone with x-web's outbound
/// arrow; the tap opens the link (off-domain ones in the browser).
fn link_row(
    id: &'static str,
    title: &'static str,
    p: Pal,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    div()
        .id(id)
        .h(size::SETTINGS_ROW())
        .flex()
        .items_center()
        .justify_between()
        .gap(space::MD())
        .rounded(radius::MD())
        .hover(move |style| style.bg(p.hover))
        .child(
            common::text(div(), type_scale::BODY())
                .flex_1()
                .min_w_0()
                .truncate()
                .child(title),
        )
        .child(icon_el(Icon::ArrowUpRight, p.fg_secondary, icon_size::SM()))
        .on_click(cx.listener(move |_, _, _, cx| {
            crate::shell::webview::open_settings_row(id, title, cx);
        }))
        .into_any_element()
}

/// The stacked link rows of a "learn more" group: x-web packs plain link
/// rows on a 48px pitch with no gap between them.
fn link_rows(
    rows: Vec<(&'static str, &'static str)>,
    p: Pal,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .children(
            rows.into_iter()
                .map(|(id, title)| link_row(id, title, p, cx)),
        )
        .into_any_element()
}

/// A row whose control only exists on x.com: x-web's switch drawn in its off
/// position, with a toast explaining where the setting lives.
fn inert_switch_row(
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    p: Pal,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    let message = format!("{title} isn't available in xrs");
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(space::MD())
        .py(size::SETTINGS_ROW_PAD())
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(common::text(div(), type_scale::BODY()).child(title))
                .child(
                    common::text(div(), type_scale::CAPTION())
                        .text_color(p.fg_secondary)
                        .child(subtitle),
                ),
        )
        // x-web's inert settings switches are drawn in their off position.
        .child(crate::ui::components::settings_row::check_box(false, p))
        .hover(move |style| style.bg(p.hover))
        .rounded(radius::MD())
        .on_click(cx.listener(move |_, _, _, cx| {
            crate::shell::toast::show_message(cx, &message);
        }))
        .into_any_element()
}

/// Stack rows with the small gap x-web leaves between detail rows.
fn rows_column(rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(size::SETTINGS_ROW_GAP())
        .children(rows)
        .into_any_element()
}

/// A detail row: glyph, bold title, explanation and a trailing chevron.
fn row_shell(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    title: &str,
    subtitle: &str,
    trailing: AnyElement,
    p: Pal,
) -> gpui::Stateful<Div> {
    let mut row = div()
        .id(id)
        .flex()
        .items_center()
        .gap(space::LG())
        .py(size::SETTINGS_ROW_PAD());
    if let Some(icon) = icon {
        row = row.child(
            div()
                .w(space::XXL())
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(icon_el(icon, p.fg_secondary, icon_size::SM())),
        );
    }
    row.child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(common::text(div(), type_scale::BODY()).child(title.to_owned()))
            .child(
                common::text(div(), type_scale::CAPTION())
                    .text_color(p.fg_secondary)
                    .child(subtitle.to_owned()),
            ),
    )
    .child(trailing)
}

/// The trailing chevron of a row that opens another pane.
fn chevron(p: Pal) -> AnyElement {
    div()
        .flex_shrink_0()
        .child(icon_el(Icon::ChevronRight, p.fg_secondary, icon_size::SM()))
        .into_any_element()
}

/// A row whose destination lives on x.com: the tap opens it there, in the
/// signed-in webview (or the browser for x-web's off-domain links).
fn unavailable_row(
    id: &'static str,
    icon: Icon,
    title: &'static str,
    subtitle: &'static str,
    p: Pal,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    row_shell(id, Some(icon), title, subtitle, chevron(p), p)
        .rounded(radius::MD())
        .hover(move |style| style.bg(p.hover))
        .on_click(cx.listener(move |_, _, _, cx| {
            crate::shell::webview::open_settings_row(id, title, cx);
        }))
        .into_any_element()
}

/// A destination row with no page behind it in xrs: the tap opens x.com's
/// page for the row in the signed-in webview.
fn static_row(
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    p: Pal,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    row_shell(id, None, title, subtitle, div().into_any_element(), p)
        .rounded(radius::MD())
        .hover(move |style| style.bg(p.hover))
        .on_click(cx.listener(move |_, _, _, cx| {
            crate::shell::webview::open_settings_row(id, title, cx);
        }))
        .into_any_element()
}

/// A row that only reads out a value; the picker behind it is x.com's, so
/// the tap explains itself in the shared toast.
fn value_row(
    id: &'static str,
    title: &'static str,
    value: &'static str,
    p: Pal,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    let message = format!("{title} isn't available in xrs");
    row_shell(
        id,
        None,
        title,
        "",
        common::text(div(), type_scale::BODY())
            .text_color(p.fg_secondary)
            .child(value)
            .into_any_element(),
        p,
    )
    .rounded(radius::MD())
    .hover(move |style| style.bg(p.hover))
    .on_click(cx.listener(move |_, _, _, cx| {
        crate::shell::toast::show_message(cx, &message);
    }))
    .into_any_element()
}

/// The account row that ends the session on this computer.
fn logout_row(p: Pal, scroll: &ScrollHandle, cx: &mut Context<'_, SettingsPage>) -> AnyElement {
    if !service::is_logged_in(cx) {
        return div().into_any_element();
    }
    let handle = service::viewer(cx).map_or_else(
        || String::from("the signed-in account"),
        |user| format!("@{}", user.screen_name),
    );
    div()
        .flex()
        .flex_col()
        .gap(space::MD())
        .pt(space::MD())
        .child(common::divider(p))
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::MD())
                .child(match service::viewer(cx) {
                    Some(user) => avatar(&user, avatar_size::MD(), p),
                    None => div()
                        .w(avatar_size::MD())
                        .h(avatar_size::MD())
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            common::text(div(), type_scale::BODY())
                                .font_weight(weight::BOLD)
                                .child("Log out"),
                        )
                        .child(
                            common::text(div(), type_scale::CAPTION())
                                .text_color(p.fg_secondary)
                                .truncate()
                                .child(handle),
                        ),
                )
                .child(control(
                    div()
                        .id("settings-logout-stop")
                        .rounded(radius::PILL())
                        .cursor_pointer()
                        .child(button(
                            "settings-logout",
                            "Log out",
                            ButtonVariant::Outline,
                            ButtonSize::Sm,
                            p,
                            None,
                        )),
                    Stop::SignOut,
                    p,
                    Some(scroll),
                    cx,
                    |_, _, cx| service::logout(cx),
                )),
        )
        .into_any_element()
}

/// The menu's search box, which focuses the section list on x.com.
fn search_pill(p: Pal, cx: &mut Context<'_, SettingsPage>) -> AnyElement {
    div()
        .id("settings-search")
        .h(size::SEARCH())
        .w_full()
        .flex()
        .items_center()
        .gap(space::SM())
        .px(space::LG())
        .rounded(radius::PILL())
        .border_1()
        .border_color(p.border)
        .child(icon_el(Icon::Search, p.fg_secondary, icon_size::SEARCH()))
        .child(
            common::text(div(), type_scale::BODY())
                .flex_1()
                .text_color(p.fg_secondary)
                .child("Search Settings"),
        )
        .on_click(cx.listener(|_, _, _, cx| {
            crate::shell::toast::show_message(cx, "Search Settings isn't available in xrs");
        }))
        .into_any_element()
}

/// One menu row; the selected row carries the accent bar and a wash.
#[expect(
    clippy::too_many_arguments,
    reason = "the section row shares both its compact navigation state and its pane's scroll"
)]
fn menu_row(
    index: usize,
    label: &'static str,
    selected: bool,
    narrow: bool,
    p: Pal,
    scroll: &ScrollHandle,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    let row = div()
        .id(("settings-section", index))
        .h(size::SETTINGS_ROW())
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(space::MD())
        .px(space::LG())
        .when(selected, |el| {
            el.bg(p.hover).border_l_2().border_color(p.accent)
        })
        .hover(
            move |style| {
                if selected { style } else { style.bg(p.hover) }
            },
        )
        .child(
            common::text(div(), type_scale::BODY())
                .flex_1()
                .min_w_0()
                .truncate()
                .when(label == "Help Center", |el| el.text_color(p.fg))
                .child(label),
        )
        .child(if label == "Help Center" {
            icon_el(Icon::ArrowUpRight, p.fg_secondary, icon_size::SM()).into_any_element()
        } else {
            icon_el(Icon::ChevronRight, p.fg_secondary, icon_size::SM()).into_any_element()
        })
        .cursor_pointer();
    control(
        row,
        Stop::Section(index),
        p,
        Some(scroll),
        cx,
        move |this, window, cx| {
            if this.section != index || narrow {
                this.detail_scroll.set_offset(gpui::Point::default());
            }
            this.section = index;
            // A compact window has room for one pane; the row pushes the detail.
            this.detail_open = narrow;
            if narrow {
                window.focus(&Stop::Back.focus(cx), cx);
            }
            cx.notify();
        },
    )
    .into_any_element()
}

/// The fixed text of a switch row.
#[derive(Debug, Clone, Copy)]
struct ToggleText {
    id: &'static str,
    title: &'static str,
    description: &'static str,
}

/// A settings row with a bold label, a caption and a pill switch on the right.
fn toggle_row(
    text: ToggleText,
    on: bool,
    p: Pal,
    scroll: &ScrollHandle,
    cx: &mut Context<'_, SettingsPage>,
    set: impl Fn(&mut App, bool) + 'static,
) -> AnyElement {
    let ToggleText {
        id,
        title,
        description,
    } = text;
    let set: Toggle = Rc::new(set);
    let row = div()
        .id(ElementId::Name(format!("settings-toggle-{id}").into()))
        .flex()
        .items_center()
        .justify_between()
        .gap(space::MD())
        .py(space::MD())
        .hover(move |style| style.bg(p.hover))
        .cursor_pointer()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(space::XXS())
                .child(
                    common::text(div(), type_scale::BODY())
                        .font_weight(weight::BOLD)
                        .child(title),
                )
                .child(
                    common::text(div(), type_scale::CAPTION())
                        .text_color(p.fg_secondary)
                        .child(description),
                ),
        )
        .child(crate::ui::components::settings_row::check_box(on, p));
    match Stop::for_toggle(id) {
        Some(stop) => control(row, stop, p, Some(scroll), cx, move |_, _, cx| set(cx, !on)),
        None => row.on_click(cx.listener(move |_, _, _, cx| set(cx, !on))),
    }
    .into_any_element()
}

/// Settings > Display > Font size: x-web's five stops on the page-zoom scale.
///
/// Each stop is an "A" drawn at the size it picks, so the row previews the
/// result the way the web client does; picking one rescales every token.
fn font_size_row(p: Pal, scroll: &ScrollHandle, cx: &mut Context<'_, SettingsPage>) -> AnyElement {
    let current = tokens::zoom();
    let letters = [
        type_scale::MICRO(),
        type_scale::CAPTION(),
        type_scale::BODY(),
        type_scale::BODY_LARGE(),
        type_scale::TITLE(),
    ];
    let mut stops = div().flex().flex_wrap().items_center().gap(space::SM());
    for (ix, factor) in tokens::FONT_STEPS.iter().enumerate() {
        let active = (current - factor).abs() < 0.005;
        let factor = *factor;
        let stop = div()
            .id(("font-size-stop", ix))
            .size(size::ACTION_TARGET_LARGE())
            .flex_none()
            .rounded_full()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .when(active, |el| el.bg(p.accent))
            .hover(move |style| style.bg(if active { p.accent_hover } else { p.hover }))
            .child(
                common::text(div(), letters[ix])
                    .font_weight(weight::BOLD)
                    .text_color(if active {
                        common::on_brand(p, false)
                    } else {
                        p.fg
                    })
                    .child("A"),
            );
        stops = stops.child(control(
            stop,
            Stop::Zoom(ix),
            p,
            Some(scroll),
            cx,
            move |page, window, cx| {
                crate::shell::zoom::set(cx, factor);
                // Rescaling moves the Display group. Keep the chosen size in
                // view after reflow, not at the old scroll position.
                let scroll = page.detail_scroll.clone();
                window.on_next_frame(move |window, _| {
                    scroll.scroll_to_bottom();
                    window.refresh();
                });
            },
        ));
    }
    // Five fixed-size buttons can leave no room beside the caption at 480px
    // or large zoom. Keep the copy full-width and wrap only the buttons.
    div()
        .id("settings-font")
        .flex()
        .flex_col()
        .gap(space::SM())
        .child(
            common::text(div(), type_scale::BODY())
                .font_weight(weight::BOLD)
                .child("Font size"),
        )
        .child(
            common::text(div(), type_scale::CAPTION())
                .text_color(p.fg_secondary)
                .child("Scales the whole interface, like browser zoom."),
        )
        .child(stops)
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "a theme pill needs its id, label, state, palette, contrast hint and kind"
)]
fn theme_choice(
    id: impl Into<ElementId>,
    label: &'static str,
    active: bool,
    p: Pal,
    dark: bool,
    choice: ThemeChoice,
    stop: Stop,
    scroll: &ScrollHandle,
    cx: &mut Context<'_, SettingsPage>,
) -> AnyElement {
    let pill = div()
        .id(id)
        .h(size::BUTTON() + space::SM())
        .px(space::XL())
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL())
        .bg(if active { p.accent } else { p.bg_tertiary })
        .hover(|style| style.bg(if active { p.accent_hover } else { p.hover }))
        .child(
            common::text(div(), type_scale::BODY())
                .font_weight(weight::BOLD)
                .text_color(if active {
                    common::on_brand(p, dark)
                } else {
                    p.fg
                })
                .child(label),
        )
        .cursor_pointer();
    control(pill, stop, p, Some(scroll), cx, move |_, _, cx| {
        prefs::apply_theme(cx, choice);
    })
    .into_any_element()
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let p = theme::pal(cx);
        let dark = common::is_dark(cx);
        let narrow = window.viewport_size().width < breakpoint::SETTINGS_PANES;
        // x-web fixes the detail pane at 600px and lets the menu take the rest
        // of the page, so the divider follows the page width (the 990px page
        // at 1280 leaves a 389px menu; a 1050px page leaves 449).
        let page_width = crate::shell::layout::column_width(
            window.viewport_size().width,
            crate::shell::layout::breakpoint(window.viewport_size().width),
            &crate::ui::nav::Route::Settings,
        );
        let menu_width = crate::shell::layout::settings_menu_width(page_width);
        // The phone layout has x-web's back-title-handle bar, and no menu row
        // is marked as open because the detail pane is a pushed screen.
        let compact = crate::shell::layout::breakpoint(window.viewport_size().width)
            == crate::shell::layout::Breakpoint::Compact;
        // The pane scrollbars read their columns' bounds from the last frame;
        // one scheduled repaint after the first layout is enough.
        if !self.bars_sized {
            self.bars_sized = true;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        // Compact: the menu is the screen, and choosing a section pushes its
        // detail like the Android app; the back arrow returns to the menu.
        if narrow {
            let screen: AnyElement = if self.detail_open {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.detail_bar(p, cx))
                    .child(self.detail(p, dark, false, cx))
                    .into_any_element()
            } else {
                div()
                    .id("settings-menu-screen")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.menu_scroll)
                    .child(self.menu(p, true, compact, Pixels::ZERO, cx))
                    .into_any_element()
            };
            let bar = if self.detail_open {
                crate::ui::pages::scrollbar::overlay_pane(&self.detail_scroll, cx)
            } else {
                crate::ui::pages::scrollbar::overlay_pane(&self.menu_scroll, cx)
            };
            return common::page(p, screen, div().into_any_element())
                .when_some(bar, ParentElement::child);
        }
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.menu(p, false, false, menu_width, cx))
            .child(self.detail(p, dark, true, cx))
            .into_any_element();
        common::page(p, body, div().into_any_element())
            .when_some(
                crate::ui::pages::scrollbar::overlay_pane(&self.menu_scroll, cx),
                ParentElement::child,
            )
            .when_some(
                crate::ui::pages::scrollbar::overlay_pane(&self.detail_scroll, cx),
                ParentElement::child,
            )
    }
}

#[cfg(test)]
mod tests {
    /// Every row the page draws through the x.com hand-off helpers, in one
    /// list: a row added to a destination builder without a URL in
    /// `shell::webview` lands in the webview tests' gap and keeps a toast.
    #[test]
    fn every_destination_row_the_page_draws_has_an_x_com_page() {
        for id in [
            // Your account
            "settings-account-info",
            "settings-password",
            "settings-archive",
            "settings-deactivate",
            // Monetization
            "settings-subscriptions",
            "settings-payouts",
            "settings-ads-revenue",
            // Premium
            "settings-premium-plan",
            "settings-premium-billing",
            // Security and account access
            "settings-security",
            "settings-apps",
            "settings-connected",
            "settings-delegate",
            // Privacy and safety
            "settings-audience",
            "settings-your-posts",
            "settings-content",
            "settings-mute",
            "settings-chat",
            "settings-spaces",
            "settings-discoverability",
            "settings-about-account",
            "settings-ads-preferences",
            "settings-cookie-preferences",
            "settings-inferred-identity",
            "settings-business-partners",
            "settings-location-info",
            "settings-grok-collaborators",
            "settings-privacy-center",
            "settings-privacy-policy",
            "settings-contact",
            // Notifications
            "settings-notif-filters",
            "settings-notif-preferences",
            // Sports
            "settings-sports-teams",
            "settings-sports-leagues",
            // Accessibility's outbound link
            "settings-accessibility-x",
            // Additional resources
            "settings-release-notes",
            "settings-ads-business",
            "settings-cookies",
            "settings-imprint",
            "settings-mstv",
            "settings-privacy",
            "settings-terms",
            "settings-about",
            "settings-accessibility",
            "settings-careers",
            "settings-developers",
            "settings-get-app",
            "settings-grok",
            "settings-help",
            "settings-imagine",
            "settings-news",
            // Help Center
            "settings-help-center",
        ] {
            assert!(
                crate::shell::webview::settings_row_url(id).is_some(),
                "{id} has no x.com page"
            );
        }
    }
}
