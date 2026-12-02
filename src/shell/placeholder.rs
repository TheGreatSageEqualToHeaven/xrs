//! Simple fallback page for routes without a dedicated page implementation.

use crate::ui::nav::Route;
use crate::ui::theme;
use gpui::{AnyView, AppContext, ParentElement, Render, Styled, Window, div};

/// Creates a titled placeholder page for a non-home destination.
pub fn route_view(route: &Route, _window: &mut Window, cx: &mut gpui::App) -> AnyView {
    let title = match route {
        Route::Explore => "Explore",
        Route::Search(_) => "Search",
        Route::Notifications => "Notifications",
        Route::NotificationView { .. } => "Liked",
        // Handed to the web window before a page is ever asked for.
        Route::WebPage(_) => "x.com",
        Route::Follow => "Follow",
        Route::Calls => "Calls",
        Route::Premium => "Premium",
        Route::History => "History",
        Route::Grok => "Grok",
        Route::Bookmarks => "Bookmarks",
        Route::Communities => "Communities",
        Route::CommunitiesDiscover => "Discover Communities",
        Route::Community(_) => "Community",
        Route::CommunityPeople { tab, .. } => tab.label(),
        Route::Lists | Route::ProfileLists(_) => "Lists",
        Route::List(_) => "List",
        Route::ListMembers(_) => "List members",
        Route::ListSubscribers(_) => "List followers",
        Route::Profile(_) => "Profile",
        Route::Connections { .. } => "Connections",
        Route::AboutAccount(_) => "About this account",
        Route::Post(_) | Route::Engagements(_) => "Post",
        Route::Settings | Route::SettingsSection(_) => "Settings",
        Route::ExploreSettings => "Explore settings",
        Route::ExploreLocations => "Locations",
        Route::Compose { .. } => "Compose",
        Route::Home | Route::Back => "Home",
    };
    let pal = theme::pal(cx);
    cx.new(|_| Placeholder { title, pal }).into()
}

struct Placeholder {
    title: &'static str,
    pal: theme::Pal,
}

impl Render for Placeholder {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut gpui::Context<'_, Self>,
    ) -> impl gpui::IntoElement {
        div()
            .size_full()
            .bg(self.pal.bg)
            .text_color(self.pal.fg)
            .p(crate::ui::tokens::space::LG())
            .child(
                div()
                    .text_size(crate::ui::tokens::type_scale::TITLE().size)
                    .line_height(crate::ui::tokens::type_scale::TITLE().line_height)
                    .child(self.title),
            )
    }
}
