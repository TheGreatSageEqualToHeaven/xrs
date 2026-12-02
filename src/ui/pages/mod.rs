//! Routed pages owned by the pages agent.
/// Profile connection lists (followers, following, verified followers).
pub mod about_account;
/// One List's or community's timeline, with its banner header.
pub mod collection;
/// Shared page-building helpers.
pub mod common;
/// Communities discovery.
pub mod communities;
/// One community's moderators or members.
pub mod community_people;
pub mod connections;
/// Discover Communities, behind the index's search action.
pub mod discover_communities;
/// Explore trends and timeline preview.
pub mod engagements;
pub mod explore;
/// The place picker behind Explore settings.
pub mod explore_locations;
/// Explore's own settings pane.
pub mod explore_settings;
/// The pane's state and rows, shared by the page and the shell's dialog.
pub mod explore_settings_pane;
/// Shared feed-backed list machinery for the routed pages.
pub(crate) mod feeds;
/// Follow discovery (who to follow, creators).
pub mod follow;
/// Saved posts and likes.
pub mod history;
/// One List's followers, behind its follower count.
pub mod list_followers;
/// One List's members, behind its member count.
pub mod list_members;
pub mod list_sheet;
/// Lists discovery.
pub mod lists;
/// The "Liked" page behind a multi-post like notification.
pub mod notification_view;
/// Notification inbox.
pub mod notifications;
/// Focal post detail.
pub mod post_detail;
/// Profile page.
pub mod profile;
/// A profile's Lists page.
pub mod profile_lists;
/// The page scrollbar overlay (Home and Explore share it).
pub(crate) mod scrollbar;
/// Search results.
pub mod search;
/// The search filters shared with the discovery column, and the advanced
/// search form query builder.
pub mod search_filters;
/// Settings page.
pub mod settings;

/// Routed page entities.
pub use about_account::AboutAccountPage;
/// Routed page entities.
pub use collection::CollectionPage;
/// Routed page entities.
pub use communities::CommunitiesPage;
/// Routed page entities.
pub use community_people::CommunityPeoplePage;
pub use connections::ConnectionsPage;
/// Routed page entities.
pub use discover_communities::DiscoverCommunitiesPage;
/// Routed page entities.
pub use engagements::EngagementsPage;
/// Routed page entities.
pub use explore::ExplorePage;
/// Routed page entities.
pub use explore_locations::ExploreLocationsPage;
pub use explore_settings::ExploreSettingsPage;
/// Routed page entities.
pub use follow::FollowPage;
/// Routed page entities.
pub use history::HistoryPage;
/// Routed page entities.
pub use list_followers::ListFollowersPage;
/// Routed page entities.
pub use list_members::ListMembersPage;
/// Routed page entities.
pub use lists::ListsPage;
/// Routed page entities.
/// Routed page entities.
pub use notification_view::NotificationViewPage;
/// Routed page entities.
pub use notifications::NotificationsPage;
/// Routed page entities.
pub use post_detail::PostDetailPage;
/// Routed page entities.
/// Routed page entities.
pub use profile::ProfilePage;
/// Routed page entities.
pub use profile_lists::ProfileListsPage;
/// Routed page entities.
pub use search::SearchPage;
/// Routed page entities.
pub use settings::SettingsPage;

use crate::ui::nav::Route;
use gpui::{AnyView, App, Window, prelude::*};

/// Mount the page entity associated with a route.
pub fn page_for(route: &Route, _window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let view: AnyView = match route {
        Route::Explore => cx.new(ExplorePage::new).into(),
        Route::Search(query) => cx.new(|cx| SearchPage::new(query.clone(), cx)).into(),
        Route::Notifications => cx.new(NotificationsPage::new).into(),
        Route::NotificationView {
            url,
            title,
            subtitle,
        } => cx
            .new(|cx| NotificationViewPage::new(url.clone(), title.clone(), subtitle.clone(), cx))
            .into(),
        Route::Profile(name) => cx.new(|cx| ProfilePage::new(name.clone(), cx)).into(),
        Route::Connections { screen_name, tab } => cx
            .new(|cx| ConnectionsPage::new(screen_name.clone(), *tab, cx))
            .into(),
        Route::AboutAccount(handle) => cx
            .new(|cx| AboutAccountPage::new(handle.clone(), cx))
            .into(),
        Route::ProfileLists(handle) => cx
            .new(|cx| ProfileListsPage::new(handle.clone(), cx))
            .into(),
        Route::Post(id) => cx.new(|cx| PostDetailPage::new(id.clone(), cx)).into(),
        Route::Engagements(id) => cx.new(|cx| EngagementsPage::new(id.clone(), cx)).into(),
        // x.com/i/bookmarks lands on History's saved-posts tab.
        Route::Bookmarks | Route::History => cx.new(HistoryPage::new).into(),
        Route::Communities => cx.new(CommunitiesPage::new).into(),
        Route::CommunitiesDiscover => cx.new(DiscoverCommunitiesPage::new).into(),
        Route::Community(id) => cx
            .new(|cx| CollectionPage::for_community(id.clone(), cx))
            .into(),
        Route::CommunityPeople {
            community,
            name,
            tab,
        } => cx
            .new(|cx| CommunityPeoplePage::new(community.clone(), name.clone(), *tab, cx))
            .into(),
        Route::Lists => cx.new(ListsPage::new).into(),
        Route::List(id) => cx.new(|cx| CollectionPage::for_list(id.clone(), cx)).into(),
        Route::ListMembers(id) => cx.new(|cx| ListMembersPage::new(id.clone(), cx)).into(),
        Route::ListSubscribers(id) => cx.new(|cx| ListFollowersPage::new(id.clone(), cx)).into(),
        Route::Settings => cx.new(SettingsPage::new).into(),
        Route::SettingsSection(section) => {
            cx.new(|cx| SettingsPage::for_section(*section, cx)).into()
        }
        Route::ExploreSettings => cx.new(ExploreSettingsPage::new).into(),
        Route::ExploreLocations => cx.new(ExploreLocationsPage::new).into(),
        Route::Follow => cx.new(FollowPage::new).into(),
        // Grok, Calls, Premium and every other web page never reach a page:
        // the shell hands their x.com URL to the signed-in webview before it
        // gets here. Home, Back and Compose are drawn by the shell itself.
        Route::Grok
        | Route::Calls
        | Route::Premium
        | Route::WebPage(_)
        | Route::Home
        | Route::Back
        | Route::Compose { .. } => return None,
    };
    Some(view)
}
