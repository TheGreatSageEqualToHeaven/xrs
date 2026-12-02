//! The read-only picker response shared by x-web's `GifSearch` and `GifEnumerateCategory`.

use std::{io::Read as _, time::Duration};

use anyhow::{Result, anyhow, bail};
use reqwest::{Url, blocking::Client, redirect::Policy};
use serde_json::{Value, json};

use super::{ApiError, XClient};

const SEARCH: &str = "GifSearch";
const CATEGORY: &str = "GifEnumerateCategory";

/// A first-page browse or search, with the variables x-web sends.
#[derive(Debug, Clone)]
pub(crate) enum GifQuery {
    Category(&'static str),
    Search(String),
}

impl GifQuery {
    fn request(self) -> (&'static str, Value) {
        match self {
            Self::Category(category) => (CATEGORY, json!({"category": category})),
            Self::Search(query) => (SEARCH, json!({"query": query})),
        }
    }
}

impl XClient {
    /// Reads provider results only; picking a result is a separate action.
    pub(crate) fn read_gifs(&self, query: GifQuery) -> Result<Vec<FoundGif>> {
        let (operation, variables) = query.request();
        let qid = self.query_id(operation)?;
        let url = format!("https://x.com/i/api/graphql/{qid}/{operation}");
        let response =
            self.authenticated_get(operation, &url, &[("variables", variables.to_string())])?;
        if gif_rows(&response).is_none() {
            bail!("gif search returned no result slice");
        }
        Ok(parse_gifs(&response)
            .filter_map(|(gif, _)| trusted_gif_url(&gif.source_url).map(|_| gif))
            .take(32)
            .collect())
    }

    /// Downloads a selected provider GIF without account headers or redirects.
    pub(crate) fn download_gif(source: &str, limit: u64) -> Result<Vec<u8>> {
        let url = trusted_gif_url(source).ok_or_else(|| anyhow!("untrusted gif source"))?;
        let public = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(15))
            .build()?;
        let response = public.get(url).send()?;
        let status = response.status();
        if !status.is_success() {
            return Err(ApiError::Http {
                status: status.as_u16(),
                body: String::new(),
            }
            .into());
        }
        if response.content_length().is_some_and(|size| size > limit) {
            bail!("gif exceeds the attachment size limit");
        }
        let mut bytes = Vec::new();
        response
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit
            || image::guess_format(&bytes).ok() != Some(image::ImageFormat::Gif)
        {
            bail!("gif response was invalid or too large");
        }
        Ok(bytes)
    }
}

/// Provider URLs admitted to the unauthenticated download and thumbnail paths.
pub(crate) fn trusted_gif_url(source: &str) -> Option<Url> {
    let url = Url::parse(source).ok()?;
    let host = url.host_str()?;
    let giphy = host.strip_suffix(".giphy.com").is_some_and(|label| {
        label
            .strip_prefix("media")
            .is_some_and(|suffix| suffix.bytes().all(|byte| byte.is_ascii_digit()))
    });
    let provider = giphy
        || matches!(
            host,
            "media.tenor.com" | "media1.tenor.com" | "pbs.twimg.com" | "video.twimg.com"
        );
    (provider
        && url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

/// Refusals that end further GIF requests for this app session.
pub(crate) fn stop_after_gif_error(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<ApiError>(),
        Some(
            ApiError::Auth { status: 403 }
                | ApiError::Http {
                    status: 403 | 429,
                    ..
                }
                | ApiError::RateLimit { .. }
        )
    )
}

/// One found GIF, with the source used for upload and the provider's description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundGif {
    pub id: String,
    pub name: String,
    pub source_url: String,
    pub thumbnail_url: String,
}

/// Reads either result slice. Like x-web, skip entries without an original
/// image and a usable thumbnail rather than failing the whole grid.
pub(crate) fn parse_gifs(value: &Value) -> impl Iterator<Item = (FoundGif, &Value)> {
    gif_rows(value)
        .into_iter()
        .flatten()
        .filter_map(|item| Some((parse_item(item)?, item)))
}

fn gif_rows(value: &Value) -> Option<&Vec<Value>> {
    value
        .pointer("/data/gif_search_slice/items")
        .or_else(|| value.pointer("/data/gif_enumerate_category_slice/items"))
        .and_then(Value::as_array)
}

fn parse_item(item: &Value) -> Option<FoundGif> {
    let original = item.get("full_image")?;
    let thumbnails = item.get("thumbnail_images")?.as_array()?;
    let thumbnail_url = thumbnails.iter().find_map(still_url)?;
    still_url(original)?;
    let id = item.get("id")?.as_str()?;
    let source_url = original.get("url")?.as_str()?;
    if id.is_empty() || source_url.is_empty() {
        return None;
    }
    Some(FoundGif {
        id: id.to_owned(),
        source_url: source_url.to_owned(),
        thumbnail_url: thumbnail_url.to_owned(),
        name: item
            .get("alt_text")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("Unlabeled GIF")
            .to_owned(),
    })
}

fn still_url(image: &Value) -> Option<&str> {
    image
        .get("still_image_url")
        .and_then(Value::as_str)
        .filter(|url| !url.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{ApiError, GifQuery, parse_gifs, stop_after_gif_error, trusted_gif_url};
    use serde_json::{Value, json};

    #[test]
    fn anonymised_live_search_envelope_yields_original_and_still_urls() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/gif_search.json")).unwrap();
        let gifs: Vec<_> = parse_gifs(&fixture).map(|(gif, _)| gif).collect();
        assert_eq!(gifs.len(), 1);
        assert_eq!(gifs[0].name, "Sample wave");
        assert_eq!(
            gifs[0].source_url,
            "https://media3.giphy.com/media/sample-only/giphy.gif"
        );
        assert_eq!(
            gifs[0].thumbnail_url,
            "https://media3.giphy.com/media/sample-only/small.jpg"
        );
        assert!(trusted_gif_url(&gifs[0].source_url).is_some());
    }

    #[test]
    fn requests_match_the_cached_web_bundle_and_refusals_stop_further_reads() {
        assert_eq!(
            GifQuery::Search("wave".to_owned()).request(),
            ("GifSearch", json!({"query":"wave"}))
        );
        assert_eq!(
            GifQuery::Category("trending").request(),
            ("GifEnumerateCategory", json!({"category":"trending"}))
        );
        assert!(stop_after_gif_error(&ApiError::Auth { status: 403 }.into()));
        assert!(stop_after_gif_error(
            &ApiError::RateLimit {
                reset: String::new()
            }
            .into()
        ));
        assert!(!stop_after_gif_error(
            &ApiError::Http {
                status: 500,
                body: String::new()
            }
            .into()
        ));
        for url in [
            "https://evil.giphy.com/a",
            "https://media.giphy.com.evil/a",
            "https://x:secret@media1.giphy.com/a",
            "http://media.giphy.com/a",
            "https://media.giphy.com:8443/a",
        ] {
            assert!(trusted_gif_url(url).is_none());
        }
    }

    #[test]
    fn both_web_slices_skip_rows_that_cannot_be_previewed() {
        let good = json!({
            "id": "sample_star",
            "alt_text": "A star",
            "provider": {"id": "sample"},
            "full_image": {"url": "fixture://gif/star", "still_image_url": "fixture://gif/star"},
            "thumbnail_images": [{"still_image_url": "fixture://gif/star"}]
        });
        for slice in ["gif_search_slice", "gif_enumerate_category_slice"] {
            let value = json!({"data": {(slice): {"items": [Value::Null, {}, good.clone()]}}});
            let entries: Vec<_> = parse_gifs(&value).map(|(item, _)| item).collect();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].source_url, "fixture://gif/star");
            assert_eq!(entries[0].name, "A star");
        }
    }
}
