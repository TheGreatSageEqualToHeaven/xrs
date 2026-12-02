//! Native Windows toasts for the notifications the badge poll finds.
//!
//! The badge counts are the only signal the app has without opening a page:
//! when they rise, a notification or a message has arrived. xrs raises a toast
//! for that rise when the person left the switch on and xrs is not the window
//! in front; the shell's own unread badges stay the source of truth.
//!
//! The text and the XML are pure so the shape is tested offline; only
//! `deliver` talks to `WinRT`, and it runs on a short-lived thread.

use crate::{data::BadgeCounts, ui::nav::Route};

/// The launch argument carried by a toast's click action.
fn launch(new: BadgeCounts) -> &'static str {
    if new.notifications == 0 && new.dms > 0 {
        "xrs-toast:messages"
    } else {
        // The combined activity toast opens the Notifications page.
        "xrs-toast:notifications"
    }
}

/// Maps only the two reserved launch arguments to their in-app destinations.
pub(crate) fn route_from_launch(arg: &str) -> Option<Route> {
    let (scheme, target) = arg.trim().split_once(':')?;
    if !scheme.eq_ignore_ascii_case(crate::protocol::TOAST_SCHEME) {
        return None;
    }
    match target {
        "notifications" => Some(Route::Notifications),
        "messages" => Some(Route::WebPage(crate::shell::webview::CHAT_URL.to_owned())),
        _ => None,
    }
}

/// The argument an offline test forwards to its own running fixture window.
pub(crate) fn fixture_launch(value: &str) -> Option<&'static str> {
    let new = match value.trim() {
        "notifications" => BadgeCounts {
            notifications: 1,
            dms: 0,
        },
        "messages" => BadgeCounts {
            notifications: 0,
            dms: 1,
        },
        "activity" => BadgeCounts {
            notifications: 1,
            dms: 1,
        },
        _ => return None,
    };
    Some(launch(new))
}

/// The counts that rose between two polls, field by field.
pub fn increase(previous: BadgeCounts, latest: BadgeCounts) -> BadgeCounts {
    BadgeCounts {
        notifications: latest
            .notifications
            .saturating_sub(previous.notifications)
            .max(0),
        dms: latest.dms.saturating_sub(previous.dms).max(0),
    }
}

/// The toast's headline and detail, or `None` when nothing new arrived.
pub fn text(new: BadgeCounts) -> Option<(String, String)> {
    let (notifications, dms) = (new.notifications, new.dms);
    match (notifications, dms) {
        (0, 0) => None,
        (count, 0) => Some((
            String::from("New notifications"),
            plural(count, "notification"),
        )),
        (0, count) => Some((String::from("New messages"), plural(count, "message"))),
        (notifications, dms) => Some((
            String::from("New activity"),
            format!(
                "{} and {}",
                plural(notifications, "notification"),
                plural(dms, "message")
            ),
        )),
    }
}

/// "1 notification", "3 notifications".
fn plural(count: i64, noun: &str) -> String {
    if count == 1 {
        format!("1 new {noun}")
    } else {
        format!("{count} new {noun}s")
    }
}

/// Escapes the five XML entities a toast payload must not carry raw.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// The `ToastGeneric` payload Windows shows: one title line and one detail line.
pub fn xml(title: &str, body: &str, launch: &str) -> String {
    format!(
        "<toast activationType=\"protocol\" launch=\"{}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        xml_escape(launch),
        xml_escape(title),
        xml_escape(body)
    )
}

/// Raises the toast for a rise in unread counts, off the UI thread.
pub fn announce(new: BadgeCounts) {
    let Some((title, body)) = text(new) else {
        return;
    };
    let launch = launch(new);
    std::thread::Builder::new()
        .name(String::from("xrs-toast"))
        .spawn(move || match deliver(&title, &body, launch) {
            Ok(()) => log::debug!("toast: {title}"),
            Err(error) => log::debug!("toast was not shown: {error}"),
        })
        .ok();
}

/// Hands the payload to the shell under this app's AUMID.
#[cfg(windows)]
fn deliver(title: &str, body: &str, launch: &str) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::HSTRING;

    // This is a fresh worker thread, and `WinRT` refuses to run on a thread
    // with no apartment. The multithreaded one is the right model for it, and
    // the guard releases the apartment again when the toast is handed over.
    let _apartment = crate::win32::Apartment::multi_threaded();
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml(title, body, launch)))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
        crate::APP_USER_MODEL_ID,
    ))?;
    notifier.Show(&toast)
}

/// Other platforms have no shell toast to raise.
#[cfg(not(windows))]
fn deliver(_title: &str, _body: &str, _launch: &str) -> Result<(), String> {
    Err(String::from("no toast service on this platform"))
}

#[cfg(test)]
mod tests {
    use super::{fixture_launch, increase, launch, route_from_launch, text, xml};
    use crate::data::BadgeCounts;
    use crate::ui::nav::Route;

    fn counts(notifications: i64, dms: i64) -> BadgeCounts {
        BadgeCounts { notifications, dms }
    }

    #[test]
    fn only_a_rise_is_announced() {
        assert_eq!(increase(counts(2, 1), counts(5, 4)), counts(3, 3));
        // Reading or losing a count is not news.
        assert_eq!(increase(counts(5, 4), counts(2, 1)), counts(0, 0));
        assert_eq!(increase(counts(1, 1), counts(1, 1)), counts(0, 0));
    }

    #[test]
    fn the_toast_names_what_arrived() {
        assert_eq!(text(counts(0, 0)), None);
        assert_eq!(
            text(counts(1, 0)),
            Some((
                String::from("New notifications"),
                String::from("1 new notification")
            ))
        );
        assert_eq!(
            text(counts(4, 0)),
            Some((
                String::from("New notifications"),
                String::from("4 new notifications")
            ))
        );
        assert_eq!(
            text(counts(0, 1)),
            Some((String::from("New messages"), String::from("1 new message")))
        );
        assert_eq!(
            text(counts(2, 3)),
            Some((
                String::from("New activity"),
                String::from("2 new notifications and 3 new messages")
            ))
        );
    }

    #[test]
    fn the_payload_escapes_its_text() {
        assert_eq!(
            xml("a & b", "<tag>", "a:\"&"),
            "<toast activationType=\"protocol\" launch=\"a:&quot;&amp;\"><visual><binding template=\"ToastGeneric\"><text>a &amp; b</text><text>&lt;tag&gt;</text></binding></visual></toast>"
        );
    }

    #[test]
    fn launch_arguments_reach_the_same_routes_after_copydata() {
        use crate::{
            shell::deep_link::{raw_from_args, route_from_arg},
            single_instance::{decode_link, encode_link},
        };
        for (new, fixture, route) in [
            (counts(4, 0), "notifications", Route::Notifications),
            (counts(4, 2), "activity", Route::Notifications),
            (
                counts(0, 2),
                "messages",
                Route::WebPage(crate::shell::webview::CHAT_URL.to_owned()),
            ),
        ] {
            let argument = launch(new);
            assert_eq!(fixture_launch(fixture), Some(argument));
            let raw = raw_from_args([argument.to_owned()]).expect("a Windows launch argument");
            let forwarded = decode_link(&encode_link(&raw)).expect("a WM_COPYDATA payload");
            assert_eq!(route_from_arg(&forwarded), Some(route));
        }
        assert_eq!(route_from_launch("xrs-toast:settings"), None);
        assert_eq!(route_from_launch("xrs-toast:messages?other"), None);
        assert_eq!(fixture_launch("unknown"), None);
    }
}
