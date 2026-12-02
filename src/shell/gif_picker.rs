//! The composer’s GIF picker, with an offline catalog when X is unavailable.

use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable as _, Global, ObjectFit, Pixels,
    Render, RenderImage, Styled, Window, div, img, prelude::*,
};
use image::{AnimationDecoder as _, codecs::gif::GifDecoder};
use serde_json::Value;

use super::compose_media;
use crate::{
    api::{
        XClient,
        gifs::{FoundGif, GifQuery, parse_gifs, stop_after_gif_error, trusted_gif_url},
    },
    ui::{
        components::{ButtonSize, ButtonVariant, button, tabs, track_focus_ring},
        icons::{Icon, icon_el},
        input::{InputEvent, TextInput},
        theme::{self, Pal},
        tokens::{WithTextStyle, radius, size, space, type_scale, weight},
    },
};

const CATEGORIES: &[&str] = &["Trending", "Reactions", "Celebration", "Mood"];
const SEARCH_DELAY: Duration = Duration::from_millis(500);
const FIXTURE: &str = include_str!("../../tests/fixtures/gif_trending.json");

#[derive(Clone)]
enum Source {
    Fixture(&'static [u8]),
    Remote(String),
}

#[derive(PartialEq, Eq)]
enum Network {
    Ready,
    Reading,
    Blocked,
}

struct Download {
    name: String,
    generation: u64,
    owner: Arc<XClient>,
    result: anyhow::Result<Vec<u8>>,
}

enum Catalog {
    Fallback,
    Loading,
    Live(Vec<Tile>),
}

struct Tile {
    id: String,
    name: String,
    phrases: String,
    category: String,
    source: Source,
    thumbnail: Option<gpui::SharedString>,
    preview: Option<Arc<RenderImage>>,
    focus: FocusHandle,
}

impl Tile {
    fn matches(&self, category: &str, query: &str) -> bool {
        matches_result(&self.category, &self.phrases, category, query)
    }
}

fn matches_result(item_category: &str, phrases: &str, category: &str, query: &str) -> bool {
    if query.is_empty() {
        category == "Trending" || category == item_category
    } else {
        query.split_whitespace().all(|term| phrases.contains(term))
    }
}

fn asset(source_url: &str) -> Option<&'static [u8]> {
    Some(match source_url.strip_prefix("fixture://gif/")? {
        "wave" => include_bytes!("../../tests/fixtures/gif/wave.gif"),
        "cheer" => include_bytes!("../../tests/fixtures/gif/cheer.gif"),
        "heart" => include_bytes!("../../tests/fixtures/gif/heart.gif"),
        "laugh" => include_bytes!("../../tests/fixtures/gif/laugh.gif"),
        "rain" => include_bytes!("../../tests/fixtures/gif/rain.gif"),
        "spark" => include_bytes!("../../tests/fixtures/gif/spark.gif"),
        _ => return None,
    })
}

// GPUI uses premultiplied BGRA for image frames and respects reduced motion.
fn preview(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut frames = GifDecoder::new(Cursor::new(bytes))
        .ok()?
        .into_frames()
        .collect_frames()
        .ok()?;
    for frame in &mut frames {
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            // The sample artwork is opaque.
            pixel.swap(0, 2);
        }
    }
    (!frames.is_empty()).then(|| Arc::new(RenderImage::new(frames)))
}

fn sample_catalog(cx: &App) -> Vec<Tile> {
    let Ok(value) = serde_json::from_str::<Value>(FIXTURE) else {
        return Vec::new();
    };
    parse_gifs(&value)
        .filter_map(|(item, row)| {
            let bytes = asset(&item.source_url)?;
            let words = row.pointer("/fixture_search/words")?.as_str()?;
            let category = row
                .pointer("/fixture_search/category")?
                .as_str()?
                .to_owned();
            let phrases = format!("{} {words} {category}", item.name).to_lowercase();
            Some(Tile {
                id: item.id,
                name: item.name,
                phrases,
                category,
                source: Source::Fixture(bytes),
                thumbnail: None,
                preview: preview(bytes),
                focus: cx.focus_handle().tab_stop(true),
            })
        })
        .collect()
}

struct Handle(Entity<GifPicker>);
impl Global for Handle {}

/// The picker owns its search and selection until it hands focus to its opener.
pub(super) struct GifPicker {
    open: bool,
    category: usize,
    search: Entity<TextInput>,
    close_focus: FocusHandle,
    browse_focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    samples: Vec<Tile>,
    catalog: Catalog,
    generation: u64,
    network: Network,
    attach_running: bool,
}

impl GifPicker {
    fn new(cx: &mut Context<'_, Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(cx, "Search for GIFs"));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed(_)) && this.open {
                this.refresh(SEARCH_DELAY, cx);
            }
        })
        .detach();
        Self {
            open: false,
            category: 0,
            search,
            close_focus: cx.focus_handle().tab_stop(true),
            browse_focus: cx.focus_handle().tab_stop(true),
            return_focus: None,
            samples: Vec::new(),
            catalog: Catalog::Fallback,
            generation: 0,
            network: Network::Ready,
            attach_running: false,
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.return_focus = window.focused(cx);
        self.open = true;
        self.category = 0;
        if self.samples.is_empty() {
            self.samples = sample_catalog(cx);
        }
        self.search.update(cx, |search, cx| {
            search.clear(window, cx);
            search.focus(window, cx);
        });
        self.refresh(Duration::ZERO, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = false;
        self.generation = self.generation.wrapping_add(1);
        self.attach_running = false;
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn choose(&mut self, key: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.attach_running {
            return;
        }
        let Some((name, source)) = self
            .results(cx)
            .into_iter()
            .find(|tile| tile.id == key)
            .map(|tile| (tile.name.clone(), tile.source.clone()))
        else {
            return;
        };
        match source {
            Source::Fixture(bytes) => self.attach(&name, bytes.to_vec(), window, cx),
            Source::Remote(url) => self.download(name, url, cx),
        }
    }

    fn attach(
        &mut self,
        name: &str,
        bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(tray) = compose_media::handle(cx) else {
            return;
        };
        let result = tray.update(cx, |tray, cx| tray.add_gif(name, bytes, cx));
        match result {
            Ok(()) => self.close(window, cx),
            Err(refusal) => super::toast::show_message(cx, refusal.message()),
        }
    }

    fn results(&self, cx: &App) -> Vec<&Tile> {
        match &self.catalog {
            Catalog::Live(results) => results.iter().collect(),
            Catalog::Loading => Vec::new(),
            Catalog::Fallback => {
                let category = CATEGORIES.get(self.category).copied().unwrap_or("Trending");
                let query = self.search.read(cx).text().trim().to_lowercase();
                self.samples
                    .iter()
                    .filter(|tile| tile.matches(category, &query))
                    .collect()
            }
        }
    }

    fn step(&self, forward: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let mut stops = vec![self.close_focus.clone()];
        stops.push(self.search.read(cx).focus_handle(cx));
        stops.extend(self.results(cx).into_iter().map(|tile| tile.focus.clone()));
        stops.push(self.browse_focus.clone());
        let current = stops.iter().position(|stop| stop.is_focused(window));
        let len = stops.len();
        let index = current.map_or(if forward { 0 } else { len - 1 }, |ix| {
            if forward {
                (ix + 1) % len
            } else {
                (ix + len - 1) % len
            }
        });
        if let Some(focus) = stops.get(index) {
            focus.focus(window, cx);
        }
    }
}

impl GifPicker {
    fn refresh(&mut self, delay: Duration, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.catalog = Catalog::Fallback;
        self.attach_running = false;
        if self.network == Network::Blocked
            || crate::service::use_fixtures(cx)
            || crate::service::client(cx).is_none()
        {
            cx.notify();
            return;
        }
        self.catalog = Catalog::Loading;
        cx.notify();
        let generation = self.generation;
        cx.spawn(async move |picker, cx| {
            cx.background_executor().timer(delay).await;
            picker
                .update(cx, |picker, cx| picker.start_read(generation, cx))
                .ok();
        })
        .detach();
    }

    fn start_read(&mut self, generation: u64, cx: &mut Context<'_, Self>) {
        if !self.open || self.network != Network::Ready || generation != self.generation {
            return;
        }
        let Some(api) = crate::service::client(cx) else {
            self.catalog = Catalog::Fallback;
            cx.notify();
            return;
        };
        let query = self.query(cx);
        self.network = Network::Reading;
        cx.spawn(async move |picker, cx| {
            let client = Arc::clone(&api);
            let result = cx
                .background_spawn(async move { client.read_gifs(query) })
                .await;
            picker
                .update(cx, |picker, cx| {
                    picker.finish_read(generation, &api, result, cx);
                })
                .ok();
        })
        .detach();
    }

    fn query(&self, cx: &App) -> GifQuery {
        let text = self.search.read(cx).text().trim();
        match (text.is_empty(), self.category) {
            (true, 0) => GifQuery::Category("trending"),
            (true, _) => GifQuery::Search(
                CATEGORIES
                    .get(self.category)
                    .copied()
                    .unwrap_or("Trending")
                    .to_lowercase(),
            ),
            (false, _) => GifQuery::Search(text.to_owned()),
        }
    }

    fn finish_read(
        &mut self,
        generation: u64,
        api: &Arc<XClient>,
        result: anyhow::Result<Vec<FoundGif>>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.network == Network::Blocked {
            return;
        }
        self.network = Network::Ready;
        if result.as_ref().is_err_and(stop_after_gif_error) {
            self.network = Network::Blocked;
            self.catalog = Catalog::Fallback;
            cx.notify();
            return;
        }
        if !self.open {
            return;
        }
        let still_current =
            crate::service::client(cx).is_some_and(|current| Arc::ptr_eq(api, &current));
        if generation != self.generation || !still_current {
            self.refresh(SEARCH_DELAY, cx);
            return;
        }
        self.catalog = result.map_or(Catalog::Fallback, |items| {
            Catalog::Live(
                items
                    .into_iter()
                    .map(|item| remote_tile(item, cx))
                    .collect(),
            )
        });
        cx.notify();
    }

    fn download(&mut self, name: String, url: String, cx: &mut Context<'_, Self>) {
        let Some(api) = crate::service::client(cx) else {
            return;
        };
        self.attach_running = true;
        let generation = self.generation;
        cx.notify();
        cx.spawn(async move |picker, cx| {
            let result = cx
                .background_spawn(async move {
                    XClient::download_gif(&url, compose_media::MAX_GIF_BYTES)
                })
                .await;
            cx.update(|cx| {
                let download = Download {
                    name,
                    generation,
                    owner: api,
                    result,
                };
                super::with_compose_window(cx, move |window, cx| {
                    picker
                        .update(cx, |picker, cx| {
                            picker.finish_download(download, window, cx);
                        })
                        .ok();
                });
            });
        })
        .detach();
    }

    fn finish_download(
        &mut self,
        download: Download,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Download {
            name,
            generation,
            owner,
            result,
        } = download;
        if result.as_ref().is_err_and(stop_after_gif_error) {
            self.network = Network::Blocked;
            self.catalog = Catalog::Fallback;
            cx.notify();
        }
        if !self.open || generation != self.generation {
            return;
        }
        self.attach_running = false;
        if !crate::service::client(cx).is_some_and(|current| Arc::ptr_eq(&owner, &current)) {
            cx.notify();
            return;
        }
        match result {
            Ok(bytes) => self.attach(&name, bytes, window, cx),
            Err(_) => {
                super::toast::show_message(cx, "Couldn't attach that GIF. Try a file instead.");
            }
        }
        cx.notify();
    }
}

fn remote_tile(item: FoundGif, cx: &App) -> Tile {
    Tile {
        id: item.id,
        name: item.name,
        phrases: String::new(),
        category: String::new(),
        source: Source::Remote(item.source_url),
        thumbnail: trusted_gif_url(&item.thumbnail_url)
            .map(|url| gpui::SharedString::from(url.to_string())),
        preview: None,
        focus: cx.focus_handle().tab_stop(true),
    }
}

impl Render for GifPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let pal = theme::pal(cx);
        let narrow = window.viewport_size().width < size::MODAL();
        let height = window.viewport_size().height
            - size::TITLEBAR()
            - if narrow {
                Pixels::ZERO
            } else {
                space::LG() * 2.0
            };
        let tile_height = gif_tile_height(height);
        let card = div()
            .id("gif-picker")
            .max_h(height)
            .flex()
            .flex_col()
            .bg(pal.bg)
            .overflow_hidden()
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(narrow, Styled::size_full)
            .when(!narrow, |el| el.w(size::MODAL()).rounded(radius::MODAL()))
            .child(self.header(pal, window, cx))
            .child(
                div()
                    .flex_shrink_0()
                    .px(space::LG())
                    .pb(space::MD())
                    .child(self.search.clone()),
            )
            .child(self.categories(pal, cx))
            .child(self.body(pal, window, cx, tile_height));
        div()
            .id("gif-scrim")
            .absolute()
            .inset_0()
            .bg(pal.modal_scrim)
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(card)
            .into_any_element()
    }
}

fn gif_tile_height(card_height: Pixels) -> Pixels {
    // Leave room for the title, search and tabs and fit three complete rows
    // in the initial view, without losing scrollable results on small windows.
    let chrome = size::HEADER() * 2.0
        + type_scale::BODY().line_height
        + space::MD() * 3.0
        + space::XS() * 2.0
        + size::HAIRLINE();
    ((card_height - chrome) / 3.0).clamp(size::ACTION_TARGET(), size::COMPOSE_MEDIA_TILE())
}

impl GifPicker {
    fn header(&self, pal: Pal, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let picker = cx.entity().downgrade();
        let browse = Rc::new(move |window: &mut Window, cx: &mut App| {
            if let Some(picker) = picker.upgrade() {
                picker.update(cx, |picker, cx| picker.close(window, cx));
                super::pick_local_compose_media(super::compose_modal::MediaPick::Gif, window, cx);
            }
        });
        div()
            .h(size::HEADER())
            .flex_shrink_0()
            .px(space::LG())
            .gap(space::MD())
            .flex()
            .items_center()
            .child(track_focus_ring(
                div()
                    .id("gif-close")
                    .size(size::ACTION_TARGET())
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(pal.hover))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .child(icon_el(Icon::Close, pal.fg, size::COMPOSE_TOOL_GLYPH())),
                Some(&self.close_focus),
                window,
                pal,
            ))
            .child(
                div()
                    .flex_1()
                    .with_text(type_scale::TITLE())
                    .font_weight(weight::BOLD)
                    .child("GIF Search"),
            )
            .child(track_focus_ring(
                div()
                    .id("gif-browse")
                    .rounded_full()
                    .child(button(
                        "gif-file",
                        "Choose file",
                        ButtonVariant::Outline,
                        ButtonSize::Sm,
                        pal,
                        Some(browse),
                    ))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if crate::ui::components::activates(&event.keystroke.key) {
                            this.close(window, cx);
                            super::pick_local_compose_media(
                                super::compose_modal::MediaPick::Gif,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }
                    })),
                Some(&self.browse_focus),
                window,
                pal,
            ))
            .into_any_element()
    }

    fn categories(&self, pal: Pal, cx: &Context<'_, Self>) -> AnyElement {
        let picker = cx.entity().downgrade();
        tabs(
            "gif-categories",
            CATEGORIES,
            self.category,
            Rc::new(move |ix, window, cx| {
                if let Some(picker) = picker.upgrade() {
                    picker.update(cx, |picker, cx| {
                        picker.category = ix;
                        picker
                            .search
                            .update(cx, |search, cx| search.clear(window, cx));
                        picker.refresh(Duration::ZERO, cx);
                    });
                }
            }),
            pal,
        )
    }

    fn body(
        &self,
        pal: Pal,
        window: &Window,
        cx: &Context<'_, Self>,
        tile_height: Pixels,
    ) -> AnyElement {
        if self.attach_running {
            return notice("Getting that GIF…", pal);
        }
        if matches!(self.catalog, Catalog::Loading) {
            return notice("Loading GIFs…", pal);
        }
        let fallback =
            matches!(self.catalog, Catalog::Fallback) && !crate::service::use_fixtures(cx);
        let results = self.results(cx);

        if results.is_empty() {
            return notice(
                if fallback {
                    "GIF search is unavailable and no sample GIFs matched. Try another search or choose a file."
                } else {
                    "No GIFs found. Try another search."
                },
                pal,
            );
        }
        div()
            .id("gif-results")
            .min_h_0()
            .overflow_y_scroll()
            .px(space::LG())
            .py(space::MD())
            .flex()
            .flex_col()
            .gap(space::XS())
            .when(fallback, |el| {
                el.child(notice(
                    "GIF search is unavailable. Showing sample GIFs.",
                    pal,
                ))
            })
            .children(results.chunks(2).map(|row| {
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(space::XS())
                    .children(
                        row.iter()
                            .map(|sample| tile(sample, tile_height, pal, window, cx)),
                    )
                    .when(row.len() == 1, |el| el.child(div().flex_1()))
            }))
            .into_any_element()
    }
}

fn notice(text: &'static str, pal: Pal) -> AnyElement {
    div()
        .p(space::LG())
        .with_text(type_scale::BODY())
        .text_color(pal.fg_secondary)
        .child(text)
        .into_any_element()
}

fn tile(
    sample: &Tile,
    height: Pixels,
    pal: Pal,
    window: &Window,
    cx: &Context<'_, GifPicker>,
) -> AnyElement {
    let id = sample.id.clone();
    track_focus_ring(
        div()
            .id(gpui::SharedString::from(id.clone()))
            .flex_1()
            .min_w_0()
            .h(height)
            .rounded(radius::SM())
            .overflow_hidden()
            .bg(pal.hover)
            .cursor_pointer()
            .on_click(cx.listener(move |picker, _, window, cx| picker.choose(&id, window, cx)))
            .when_some(sample.preview.clone(), |el, preview| {
                el.child(img(preview).size_full().object_fit(ObjectFit::Cover))
            })
            .when_some(sample.thumbnail.clone(), |el, thumbnail| {
                el.child(img(thumbnail).size_full().object_fit(ObjectFit::Cover))
            })
            .when(
                sample.preview.is_none() && sample.thumbnail.is_none(),
                |el| el.child(crate::ui::text::display(&sample.name)),
            ),
        Some(&sample.focus),
        window,
        pal,
    )
    .into_any_element()
}

fn handle(cx: &App) -> Option<Entity<GifPicker>> {
    cx.try_global::<Handle>().map(|handle| handle.0.clone())
}

/// Installs one picker shared by Home and the modal composers.
pub(super) fn install(cx: &mut App) {
    let picker = cx.new(GifPicker::new);
    cx.set_global(Handle(picker));
}

/// The sheet drawn above the composer.
pub(super) fn layer(cx: &App) -> Option<AnyElement> {
    handle(cx).map(IntoElement::into_any_element)
}

/// Whether the GIF picker owns keyboard dispatch.
pub(super) fn is_open(cx: &App) -> bool {
    handle(cx).is_some_and(|picker| picker.read(cx).open)
}

/// Opens the picker and starts a read if an account is available.
pub(super) fn open(window: &mut Window, cx: &mut App) {
    if let Some(picker) = handle(cx) {
        picker.update(cx, |picker, cx| picker.open(window, cx));
    }
}

/// Escape closes only this picker, preserving the composer.
pub(super) fn dismiss(cx: &mut App) -> bool {
    let Some(picker) = handle(cx).filter(|picker| picker.read(cx).open) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        picker.update(cx, |picker, cx| picker.close(window, cx));
    });
    true
}

/// Tab stays with the picker while it covers the composer.
pub(super) fn focus_step(forward: bool, cx: &mut App) -> bool {
    let Some(picker) = handle(cx).filter(|picker| picker.read(cx).open) else {
        return false;
    };
    super::with_compose_window(cx, move |window, cx| {
        picker.update(cx, |picker, cx| picker.step(forward, window, cx));
    });
    true
}

#[cfg(test)]
mod tests {
    use super::{CATEGORIES, FIXTURE, asset, matches_result, parse_gifs};
    use image::{AnimationDecoder as _, codecs::gif::GifDecoder};
    use std::io::Cursor;

    #[test]
    fn search_is_global_but_blank_search_shows_only_the_selected_category() {
        assert!(matches_result("Mood", "rain cloud", "Trending", ""));
        assert!(!matches_result("Mood", "rain cloud", "Celebration", ""));
        assert!(matches_result(
            "Mood",
            "rain cloud",
            "Celebration",
            "rain cloud"
        ));
        assert!(!matches_result("Mood", "rain cloud", "Mood", "rain sun"));
    }

    #[test]
    fn all_sample_results_reference_embedded_animated_gifs() {
        let doc = serde_json::from_str(FIXTURE).expect("valid picker fixture");
        let rows: Vec<_> = parse_gifs(&doc).collect();
        assert_eq!(rows.len(), 6);
        for (item, row) in rows {
            let bytes = asset(&item.source_url).expect("source URL resolves offline");
            let frames = GifDecoder::new(Cursor::new(bytes))
                .expect("GIF image")
                .into_frames();
            assert!(frames.take(2).count() > 1, "{} is animated", item.id);
            let category = row
                .pointer("/fixture_search/category")
                .and_then(serde_json::Value::as_str);
            assert!(category.is_some_and(|category| CATEGORIES.contains(&category)));
        }
    }
}
