//! Memory-run aids: the environment variables that replay a whole session
//! inside one process so an outside sampler can watch the working set.
//!
//! `XRS_NAV_CYCLE=<repeats>` visits Home, Explore, a profile, a post, a search
//! and Notifications that many times through the same `nav::navigate` a click
//! uses; `XRS_MEDIA_CYCLE=<repeats>` opens and closes the photo lightbox (and a
//! video, when `XRS_MEDIA_CYCLE_VIDEO` names one) the way a click does.
//! `XRS_FEED_WALK` lives beside the routed list in `ui::pages::feeds`. None of
//! them injects input; each logs `memrun:` lines so a run can be read back.

use std::time::Duration;

use gpui::App;

use crate::{
    data::{Media, MediaKind, fixtures},
    ui::nav::{self, Route},
};

/// How long a navigation cycle stays on one page by default.
const NAV_STEP_MS: u64 = 700;

/// How long a lightbox stays open (or closed) by default.
const MEDIA_STEP_MS: u64 = 500;

/// What one media-cycle step does.
#[derive(Debug, Clone)]
enum MediaAction {
    /// Open the lightbox on these media, like a click on the first tile.
    Open(Vec<Media>),
    /// Close the lightbox through the Esc path.
    Close,
}

/// Starts every memory-run aid this build asked for; a run with none of the
/// variables set takes no task and no timer.
pub(crate) fn start(cx: &mut App) {
    nav_cycle(cx);
    media_cycle(cx);
    crate::ui::pages::feeds::start_walk(cx);
}

/// A positive integer a run asked for by environment.
fn setting(variable: &str) -> Option<u64> {
    crate::dev_aid::value(variable)?
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
}

/// The interval between steps, from `variable` or the default.
fn interval(variable: &str, default_ms: u64) -> Duration {
    Duration::from_millis(setting(variable).unwrap_or(default_ms))
}

/// The pages one navigation pass visits: Home, Explore, the sample account's
/// profile, a sample post, a search and Notifications, in x-web's rail order.
fn cycle_routes() -> Vec<Route> {
    let profile = fixtures::me().screen_name;
    let post = fixtures::sample_posts()
        .first()
        .map(|post| post.id.clone())
        .unwrap_or_default();
    vec![
        Route::Home,
        Route::Explore,
        Route::Profile(profile),
        Route::Post(post),
        Route::Search(String::from("rust")),
        Route::Notifications,
    ]
}

/// `XRS_NAV_CYCLE=<repeats>` visits every page that many times, then returns to
/// Home, so repeated navigation can be watched for growth.
fn nav_cycle(cx: &mut App) {
    let Some(repeats) = setting("XRS_NAV_CYCLE") else {
        return;
    };
    let step = interval("XRS_NAV_CYCLE_MS", NAV_STEP_MS);
    let routes = cycle_routes();
    if routes.is_empty() {
        return;
    }
    log::info!("memrun:nav-start repeats={repeats}");
    cx.spawn(async move |cx| {
        // The first page needs a moment to load before the cycle outruns it.
        cx.background_executor().timer(step).await;
        for pass in 0..repeats {
            for (ix, route) in routes.iter().enumerate() {
                cx.background_executor().timer(step).await;
                let route = route.clone();
                cx.update(move |cx| nav::navigate(cx, route));
                log::info!("memrun:nav pass={pass} step={ix}");
            }
        }
        cx.background_executor().timer(step).await;
        cx.update(|cx| nav::navigate(cx, Route::Home));
        log::info!("memrun:nav-done repeats={repeats}");
    })
    .detach();
}

/// The first sample post's media of `kind`, for a cycle that needs a real
/// lightbox entry with no network read of the timeline.
fn sample_media(kind: MediaKind) -> Option<Vec<Media>> {
    fixtures::sample_posts().into_iter().find_map(|post| {
        let media: Vec<Media> = post
            .media
            .into_iter()
            .filter(|media| media.kind == kind)
            .collect();
        (!media.is_empty()).then_some(media)
    })
}

/// A video entry for `XRS_MEDIA_CYCLE_VIDEO`, which names a local file.
fn video_media(path: String) -> Media {
    Media {
        kind: MediaKind::Video,
        url: path,
        width: 640,
        height: 360,
        ..Media::default()
    }
}

/// The steps a media cycle runs: for each repeat, the photo lightbox opens and
/// closes, and when a video was named, that player opens and closes too.
fn media_actions(repeats: u64, photos: &[Media], video: Option<&Media>) -> Vec<MediaAction> {
    let mut actions = Vec::new();
    for _ in 0..repeats {
        actions.push(MediaAction::Open(photos.to_vec()));
        actions.push(MediaAction::Close);
        if let Some(video) = video {
            actions.push(MediaAction::Open(vec![video.clone()]));
            actions.push(MediaAction::Close);
        }
    }
    actions
}

/// `XRS_MEDIA_CYCLE=<repeats>` opens and closes the lightbox that many times,
/// interleaving the `XRS_MEDIA_CYCLE_VIDEO` player when one is named.
fn media_cycle(cx: &mut App) {
    let Some(repeats) = setting("XRS_MEDIA_CYCLE") else {
        return;
    };
    let step = interval("XRS_MEDIA_CYCLE_MS", MEDIA_STEP_MS);
    let Some(photos) = sample_media(MediaKind::Photo) else {
        log::warn!("memrun:media-skipped the samples carry no photo");
        return;
    };
    let video = crate::dev_aid::value("XRS_MEDIA_CYCLE_VIDEO")
        .filter(|path| !path.trim().is_empty())
        .map(video_media);
    let actions = media_actions(repeats, &photos, video.as_ref());
    log::info!(
        "memrun:media-start repeats={repeats} steps={} video={}",
        actions.len(),
        video.is_some()
    );
    cx.spawn(async move |cx| {
        cx.background_executor().timer(step).await;
        for (ix, action) in actions.iter().enumerate() {
            cx.background_executor().timer(step).await;
            let label = match action {
                MediaAction::Open(_) => "open",
                MediaAction::Close => "close",
            };
            log::info!("memrun:media step={ix} {label}");
            let action = action.clone();
            cx.update(move |cx| apply(&action, cx));
        }
        log::info!("memrun:media-done repeats={repeats}");
    })
    .detach();
}

/// Runs one step through the same calls a click and Escape make.
fn apply(action: &MediaAction, cx: &mut App) {
    match action {
        MediaAction::Open(media) => {
            crate::shell::media_viewer::open(cx, media.clone(), 0);
        }
        MediaAction::Close => {
            let Some(window) = cx.active_window() else {
                return;
            };
            drop(window.update(cx, |_, window, cx| {
                crate::shell::media_viewer::dismiss(window, cx);
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MediaAction, cycle_routes, media_actions};
    use crate::data::{Media, MediaKind};

    fn photo() -> Media {
        Media {
            kind: MediaKind::Photo,
            url: String::from("https://example.invalid/photo"),
            ..Media::default()
        }
    }

    fn video() -> Media {
        Media {
            kind: MediaKind::Video,
            url: String::from("C:/tmp/sample.mp4"),
            ..Media::default()
        }
    }

    #[test]
    fn a_navigation_pass_visits_every_page_once() {
        let routes = cycle_routes();
        assert_eq!(routes.len(), 6);
        assert!(matches!(routes.first(), Some(crate::ui::nav::Route::Home)));
        assert!(matches!(
            routes.last(),
            Some(crate::ui::nav::Route::Notifications)
        ));
    }

    #[test]
    fn a_photo_cycle_opens_and_closes_per_repeat() {
        let actions = media_actions(2, &[photo()], None);
        assert_eq!(actions.len(), 4);
        assert!(matches!(actions[0], MediaAction::Open(_)));
        assert!(matches!(actions[1], MediaAction::Close));
    }

    #[test]
    fn a_video_cycle_adds_a_player_step_per_repeat() {
        let actions = media_actions(2, &[photo()], Some(&video()));
        assert_eq!(actions.len(), 8, "photo and video pairs, twice");
        let MediaAction::Open(media) = &actions[2] else {
            panic!("the third step opens the video");
        };
        assert!(media.iter().all(|media| media.kind == MediaKind::Video));
    }

    #[test]
    fn a_zero_repeat_cycle_has_no_steps() {
        assert!(media_actions(0, &[photo()], Some(&video())).is_empty());
    }
}
