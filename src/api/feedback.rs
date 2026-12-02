//! The shape of the timeline feedback write x-web sends for a post's "Not
//! interested" action.
//!
//! The action block names the endpoint in `feedbackUrl` (query string and
//! all), and x-web posts it with `postCustomEndpoint`
//! (`{feedback_type, feedback_metadata, undo}`) through a client that encodes a
//! form body for any `/2` endpoint without a JSON content type, signing the
//! path without its query string. This module is only the shape: the transport
//! stays in `XClient`, so the request can be compared with the bundle's own
//! branch in a fixture test without sending anything.

/// The absolute endpoint for a feedback action's `feedbackUrl`.
///
/// The page names the path with its query (`/2/timeline/feedback.json?…`), and
/// the query carries the action's `action_metadata`, so it is kept exactly.
/// The bundle's API client carries `/i/api` in its base URL, so a bare `/2`
/// path is reached at `https://x.com/i/api/2/…` (without the prefix X answers
/// 401, checked live on 1 Dec 2026).
pub fn endpoint(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty()
        || url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return None;
    }
    // An absolute URL is only used when its host is x.com itself: the request
    // carries the session's cookies and ct0, which must never reach another
    // host.
    if let Some(rest) = url.strip_prefix("https://") {
        let (host, tail) = rest.split_once('/').unwrap_or((rest, ""));
        if !host.eq_ignore_ascii_case("x.com") {
            return None;
        }
        return Some(if tail.is_empty() {
            String::from("https://x.com")
        } else {
            format!("https://x.com/{tail}")
        });
    }
    // A path is prefixed with the same host; a protocol-relative address
    // ("//evil.example") names another site and is refused.
    if !url.starts_with('/') || url.starts_with("//") {
        return None;
    }
    if url.starts_with("/i/api/") {
        Some(format!("https://x.com{url}"))
    } else {
        Some(format!("https://x.com/i/api{url}"))
    }
}

/// The path the transaction id is signed for: the endpoint's path only, since
/// x-web computes the signature over `path.split("?")` of a path that already
/// starts at `/2`.
pub fn sign_path(endpoint: &str) -> String {
    let without_query = endpoint.split_once('?').map_or(endpoint, |(path, _)| path);
    let Some((_, after_scheme)) = without_query.split_once("://") else {
        return strip_api_prefix(without_query);
    };
    let path = after_scheme.find('/').map_or_else(
        || String::from("/"),
        |slash| after_scheme[slash..].to_owned(),
    );
    strip_api_prefix(&path)
}

/// The path x-web signs: its client host carries `/i/api`, so the endpoint's
/// own `/2/…` path is what the transaction id covers.
fn strip_api_prefix(path: &str) -> String {
    path.strip_prefix("/i/api").map_or_else(
        || path.to_owned(),
        |rest| {
            if rest.starts_with('/') {
                rest.to_owned()
            } else {
                format!("/{rest}")
            }
        },
    )
}

/// The form body's fields, in x-web's own order.
///
/// The bundle passes `{feedback_type, feedback_metadata, undo}` and its encoder
/// writes each field whose value is not `undefined`, so a captured action -
/// which carries no `feedbackMetadata` - produces exactly the first and last
/// fields, while an entry that names one adds it in the middle.
pub fn fields(
    feedback_type: &str,
    metadata: Option<&str>,
    undo: bool,
) -> Vec<(&'static str, String)> {
    let mut fields = vec![("feedback_type", feedback_type.to_owned())];
    if let Some(metadata) = metadata.filter(|blob| !blob.is_empty()) {
        fields.push(("feedback_metadata", metadata.to_owned()));
    }
    fields.push(("undo", String::from(if undo { "true" } else { "false" })));
    fields
}

#[cfg(test)]
mod tests {
    use super::{endpoint, fields, sign_path};

    #[test]
    fn a_relative_feedback_url_becomes_an_absolute_endpoint() {
        // The API path keeps x-web's `/i/api` prefix in front of the `/2`
        // route the page named.
        assert_eq!(
            endpoint("/2/timeline/feedback.json?feedback_type=DontLike").as_deref(),
            Some("https://x.com/i/api/2/timeline/feedback.json?feedback_type=DontLike")
        );
        assert_eq!(
            endpoint("https://x.com/2/timeline/feedback.json?feedback_type=DontLike").as_deref(),
            Some("https://x.com/2/timeline/feedback.json?feedback_type=DontLike")
        );
        assert_eq!(
            endpoint("/i/api/2/timeline/feedback.json").as_deref(),
            Some("https://x.com/i/api/2/timeline/feedback.json")
        );
    }

    #[test]
    fn a_feedback_url_on_another_host_is_refused() {
        // The write carries the signed-in session, so only x.com itself may
        // receive it.
        for bad in [
            "https://evil.example/x",
            "https://x.com.evil.example/",
            "//evil.example",
            "https://x.com.evil.example/2/timeline/feedback.json",
            "http://x.com/2/timeline/feedback.json",
            "",
            "/2/feedback.json?a=1 b",
        ] {
            assert_eq!(endpoint(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_signature_covers_the_path_without_its_query() {
        // x-web signs `path.split("?")[0]`; the action's action_metadata rides
        // in the query and must not enter the signature.
        assert_eq!(
            sign_path(
                "https://x.com/2/timeline/feedback.json?feedback_type=DontLike&action_metadata=SSw"
            ),
            "/2/timeline/feedback.json"
        );
        assert_eq!(
            sign_path("https://x.com/2/timeline/feedback.json"),
            "/2/timeline/feedback.json"
        );
        // The URL the app sends carries the client's `/i/api` host prefix,
        // which is not part of the signed path.
        assert_eq!(
            sign_path("https://x.com/i/api/2/timeline/feedback.json?feedback_type=DontLike"),
            "/2/timeline/feedback.json"
        );
    }

    #[test]
    fn the_body_carries_the_type_then_undo() {
        assert_eq!(
            fields("DontLike", None, false),
            vec![
                ("feedback_type", String::from("DontLike")),
                ("undo", String::from("false")),
            ]
        );
    }

    #[test]
    fn an_undo_flips_the_flag_and_keeps_the_type() {
        assert_eq!(
            fields("DontLike", None, true),
            vec![
                ("feedback_type", String::from("DontLike")),
                ("undo", String::from("true")),
            ]
        );
    }

    #[test]
    fn a_metadata_blob_sits_between_the_type_and_undo() {
        // The bundle's order: feedback_type, feedback_metadata, undo. An empty
        // blob is not a field at all.
        assert_eq!(
            fields("DontLike", Some("DwABCwAAAAE"), false),
            vec![
                ("feedback_type", String::from("DontLike")),
                ("feedback_metadata", String::from("DwABCwAAAAE")),
                ("undo", String::from("false")),
            ]
        );
        assert_eq!(
            fields("DontLike", Some(""), false),
            fields("DontLike", None, false)
        );
    }
}
