//! The custom element that shapes, lays out and paints a text input.
//!
//! `gpui` paints text through shaped `WrappedLine`s, so the element shapes the
//! display text itself, stores the resulting geometry in the entity for hit
//! testing between frames, and paints the selection, the glyphs and the caret
//! in that order.

use std::{ops::Range, sync::Arc};

use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, ElementInputHandler, Entity, Focusable,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, Length, PaintQuad, Pixels, Point,
    SharedString, Style, TextAlign, TextRun, Window, WrappedLine, fill, point, relative, size,
};

use crate::ui::{input::TextInput, theme, tokens};

/// How much of the accent colour shows through the selection tint, matching
/// x-web's 24% selected-text background.
const SELECTION_OPACITY: f32 = 0.24;

/// The element that paints a [`TextInput`] and installs its input handler.
pub(super) struct TextElement {
    pub(super) input: Entity<TextInput>,
}

/// Everything prepaint computes for paint: geometry, selection and caret.
pub(super) struct PrepaintState {
    layout: Arc<InputLayout>,
    selection: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    blink_on: bool,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let pal = theme::pal(cx);
        let style = window.text_style();
        let input = self.input.read(cx);
        let (font_size, line_height) = input.type_style().map_or(
            (
                style.font_size.to_pixels(window.rem_size()),
                window.line_height(),
            ),
            |text| (text.size, text.line_height),
        );
        let display = input.display_text();
        let runs = input.display_runs(&display, &style, pal);
        let multiline = input.is_multiline();

        let mut layout_style = Style::default();
        layout_style.size.width = relative(1.).into();
        layout_style.size.height = Length::Auto;

        let layout_id =
            window.request_measured_layout(layout_style, move |known, available, window, _cx| {
                let wrap_width = wrap_width(multiline, known.width, available.width);
                let shaped = window.text_system().shape_text(
                    display.clone(),
                    font_size,
                    &runs,
                    wrap_width,
                    None,
                );
                match shaped {
                    Ok(lines) => {
                        let mut height = Pixels::ZERO;
                        let mut width = Pixels::ZERO;
                        for line in &lines {
                            let line_size = line.size(line_height);
                            height += line_size.height;
                            width = width.max(line_size.width);
                        }
                        size(width, height.max(line_height))
                    }
                    Err(error) => {
                        log::debug!("failed to shape the text input: {error}");
                        size(Pixels::ZERO, line_height)
                    }
                }
            });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let pal = theme::pal(cx);
        let style = window.text_style();
        let input = self.input.read(cx);
        let (font_size, line_height) = input.type_style().map_or(
            (
                style.font_size.to_pixels(window.rem_size()),
                window.line_height(),
            ),
            |text| (text.size, text.line_height),
        );
        let display = input.display_text();
        let runs = input.display_runs(&display, &style, pal);
        let selected = input.selected_range();
        let cursor = input.cursor_offset();
        let multiline = input.is_multiline();
        let blink_on = input.blink_on();

        let content_width = bounds.size.width.max(Pixels::ZERO);
        let wrap_width = multiline
            .then_some(content_width)
            .filter(|width| *width > Pixels::ZERO);
        let lines = shape_display(&display, font_size, &runs, wrap_width, window);

        let scroll_x = if multiline {
            Pixels::ZERO
        } else {
            single_line_scroll(&lines, cursor, content_width, line_height)
        };
        let layout = Arc::new(InputLayout::new(
            lines,
            line_height,
            bounds.origin,
            scroll_x,
            display.len(),
        ));

        let caret_color = Hsla::from(pal.accent);
        let selection_color = Hsla::from(pal.accent.opacity(SELECTION_OPACITY));
        let caret_bounds = Bounds::new(
            layout.point_for_index(cursor),
            size(tokens::size::CARET(), line_height),
        );
        let selection = layout
            .rects_for_range(selected)
            .into_iter()
            .map(|rect| fill(rect, selection_color))
            .collect();

        self.input
            .update(cx, |input, _cx| input.set_layout(Arc::clone(&layout)));

        PrepaintState {
            layout,
            selection,
            cursor: Some(fill(caret_bounds, caret_color)),
            blink_on,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle(cx);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        for quad in prepaint.selection.drain(..) {
            window.paint_quad(quad);
        }
        paint_lines(&prepaint.layout, bounds, window, cx);

        if prepaint.blink_on
            && window.is_window_active()
            && focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
    }
}

/// Shapes the display text, falling back to no lines when shaping fails.
fn shape_display(
    display: &SharedString,
    font_size: Pixels,
    runs: &[TextRun],
    wrap_width: Option<Pixels>,
    window: &Window,
) -> Vec<WrappedLine> {
    match window
        .text_system()
        .shape_text(display.clone(), font_size, runs, wrap_width, None)
    {
        Ok(lines) => lines.into_iter().collect(),
        Err(error) => {
            log::debug!("failed to shape the text input: {error}");
            Vec::new()
        }
    }
}

/// The width text wraps at, or `None` for a single unwrapped line.
fn wrap_width(multiline: bool, known: Option<Pixels>, available: AvailableSpace) -> Option<Pixels> {
    if !multiline {
        return None;
    }
    let width = match available {
        AvailableSpace::Definite(width) => Some(width),
        AvailableSpace::MinContent | AvailableSpace::MaxContent => known,
    };
    width.filter(|width| *width > Pixels::ZERO)
}

/// How far a single-line input scrolls so the caret stays visible.
fn single_line_scroll(
    lines: &[WrappedLine],
    cursor: usize,
    content_width: Pixels,
    line_height: Pixels,
) -> Pixels {
    let Some(line) = lines.first() else {
        return Pixels::ZERO;
    };
    let Some(position) = line.position_for_index(cursor.min(line.len()), line_height) else {
        return Pixels::ZERO;
    };
    (position.x + tokens::size::CARET() - content_width).max(Pixels::ZERO)
}

/// Paints every shaped line of the layout at its offset.
fn paint_lines(layout: &InputLayout, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    for (index, line) in layout.lines.iter().enumerate() {
        let top = layout.line_top(index);
        let origin = point(layout.origin.x - layout.scroll_x, layout.origin.y + top);
        if let Err(error) = line.paint(
            origin,
            layout.line_height,
            TextAlign::Left,
            Some(bounds),
            window,
            cx,
        ) {
            log::debug!("failed to paint a text input line: {error}");
        }
    }
}

/// The byte offsets at which each visual row of a wrapped line starts.
fn row_boundaries(line: &WrappedLine) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(line.wrap_boundaries().len() + 2);
    boundaries.push(0);
    for boundary in line.wrap_boundaries() {
        let index = line
            .runs()
            .get(boundary.run_ix)
            .and_then(|run| run.glyphs.get(boundary.glyph_ix))
            .map(|glyph| glyph.index);
        if let Some(index) = index {
            boundaries.push(index);
        }
    }
    boundaries.push(line.len());
    boundaries
}

/// The shaped text plus the geometry needed to map offsets to points.
pub(super) struct InputLayout {
    lines: Vec<WrappedLine>,
    line_starts: Vec<usize>,
    line_tops: Vec<Pixels>,
    line_heights: Vec<Pixels>,
    line_height: Pixels,
    origin: Point<Pixels>,
    scroll_x: Pixels,
    display_len: usize,
}

impl InputLayout {
    /// Builds the lookup tables over the shaped hard lines.
    fn new(
        lines: Vec<WrappedLine>,
        line_height: Pixels,
        origin: Point<Pixels>,
        scroll_x: Pixels,
        display_len: usize,
    ) -> Self {
        let mut line_starts = Vec::with_capacity(lines.len());
        let mut line_tops = Vec::with_capacity(lines.len());
        let mut line_heights = Vec::with_capacity(lines.len());
        let mut start = 0;
        let mut top = Pixels::ZERO;
        for line in &lines {
            line_starts.push(start);
            line_tops.push(top);
            let height = line.size(line_height).height;
            line_heights.push(height);
            top += height;
            start += line.len() + 1;
        }
        Self {
            lines,
            line_starts,
            line_tops,
            line_heights,
            line_height,
            origin,
            scroll_x,
            display_len,
        }
    }

    /// The window-space position of the caret for a display byte offset.
    pub(super) fn point_for_index(&self, index: usize) -> Point<Pixels> {
        let index = index.min(self.display_len);
        let line_index = self.line_for_index(index);
        let (Some(line), Some(start), Some(top)) = (
            self.lines.get(line_index),
            self.line_starts.get(line_index),
            self.line_tops.get(line_index),
        ) else {
            return self.origin;
        };
        let local = index.saturating_sub(*start).min(line.len());
        let position = line
            .position_for_index(local, self.line_height)
            .unwrap_or_default();
        point(
            self.origin.x + position.x - self.scroll_x,
            self.origin.y + *top + position.y,
        )
    }

    /// The display byte offset closest to a window-space position.
    pub(super) fn index_for_point(&self, position: Point<Pixels>) -> usize {
        let y = position.y - self.origin.y;
        let line_index = self.line_at(y);
        let (Some(line), Some(start), Some(top)) = (
            self.lines.get(line_index),
            self.line_starts.get(line_index),
            self.line_tops.get(line_index),
        ) else {
            return 0;
        };
        let local_x = position.x - self.origin.x + self.scroll_x;
        let local_y = y - *top;
        let index = match line.closest_index_for_position(point(local_x, local_y), self.line_height)
        {
            Ok(index) | Err(index) => index,
        };
        (start + index).min(self.display_len)
    }

    /// The window-space rectangles a byte range covers, one per visual row.
    pub(super) fn rects_for_range(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut rects = Vec::new();
        if range.is_empty() {
            return rects;
        }
        for (line_index, line) in self.lines.iter().enumerate() {
            let (Some(line_start), Some(line_top)) = (
                self.line_starts.get(line_index),
                self.line_tops.get(line_index),
            ) else {
                continue;
            };
            let line_end = line_start + line.len();
            if range.end <= *line_start || range.start >= line_end {
                continue;
            }
            let start = range.start.max(*line_start);
            let end = range.end.min(line_end);
            let boundaries = row_boundaries(line);
            for pair in boundaries.windows(2) {
                let (Some(row_start), Some(row_end)) = (pair.first(), pair.get(1)) else {
                    continue;
                };
                let segment_start = start.max(*row_start).min(*row_end);
                let segment_end = end.max(*row_start).min(*row_end);
                if segment_end <= segment_start {
                    continue;
                }
                let (Some(from), Some(to)) = (
                    line.position_for_index(segment_start, self.line_height),
                    line.position_for_index(segment_end, self.line_height),
                ) else {
                    continue;
                };
                let top = self.origin.y + *line_top + from.y;
                let left = self.origin.x + from.x - self.scroll_x;
                let right = self.origin.x + to.x - self.scroll_x;
                rects.push(Bounds::from_corners(
                    point(left, top),
                    point(
                        right.max(left + tokens::size::CARET()),
                        top + self.line_height,
                    ),
                ));
            }
        }
        rects
    }

    /// The distance from the top of the text to the top of a hard line.
    fn line_top(&self, line_index: usize) -> Pixels {
        self.line_tops
            .get(line_index)
            .copied()
            .unwrap_or(Pixels::ZERO)
    }

    /// The line height the text was shaped with.
    pub(super) fn line_height(&self) -> Pixels {
        self.line_height
    }

    /// The offset `rows` lines above (-1) or below (1) the given offset.
    pub(super) fn index_moved_by_lines(&self, index: usize, rows: i8) -> usize {
        let current = self.point_for_index(index);
        let target = point(current.x, current.y + self.line_height * f32::from(rows));
        self.index_for_point(target)
    }

    /// The hard line containing the given offset.
    fn line_for_index(&self, index: usize) -> usize {
        let mut line = 0;
        for (candidate, start) in self.line_starts.iter().enumerate() {
            if *start > index {
                break;
            }
            line = candidate;
        }
        line
    }

    /// The hard line containing a y offset from the top of the text.
    fn line_at(&self, y: Pixels) -> usize {
        let mut line = 0;
        for (index, top) in self.line_tops.iter().enumerate() {
            let height = self
                .line_heights
                .get(index)
                .copied()
                .unwrap_or(self.line_height);
            if y < *top + height {
                return index;
            }
            line = index;
        }
        line
    }
}
