use std::{borrow::Cow, cell::RefCell, ops::Range, rc::Rc, time::Instant};

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Context, CursorStyle, Div, Element, ElementId,
    ElementInputHandler, Entity, Font, FontStyle, FontWeight, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, ShapedLine, SharedString, Size,
    StatefulInteractiveElement, Style, Styled, TextRun, UnderlineStyle, Window, div, fill, font,
    point, prelude::FluentBuilder, px, relative, rgb, size,
};
use noiets_history::Selection;
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    Editor,
    source::{self, Block, Role, SourceLine},
    theme::{MONO, Metrics, PROSE, Palette, QUOTE},
};

mod code_slide;
pub(crate) mod formula;
mod grid;
mod gutter;
mod header;
pub(crate) mod images;
mod links;
mod list_guides;
mod math;
mod preview;
mod read_only;

pub use read_only::MarkdownPreview;

#[derive(Default)]
pub(crate) struct Geometry {
    layout: Option<Rc<Layout>>,
    origin: Point<Pixels>,
    viewport: Bounds<Pixels>,
    head: Option<(usize, bool)>,
    grid_pan: Option<(usize, Pixels)>,
    header: header::Frame,
    header_top: Pixels,
    gutter_since: Option<Instant>,
    code_slide: code_slide::Frame,
    line_preview: code_slide::LinePreviewFrame,
    quote_preview: code_slide::LinePreviewFrame,
    grid_preview: code_slide::LinePreviewFrame,
    link_hits: Vec<links::Hit>,
    task_hit_frame: Option<TaskHitFrame>,
    task_edit_byte: Option<usize>,
}

struct TaskHitFrame {
    selection: Selection,
    focused: bool,
    scroll_offset: Point<Pixels>,
    window_size: Size<Pixels>,
}

impl Geometry {
    pub(crate) fn matches_text(&self, text: &str) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|layout| layout.text.as_ref() == text)
    }

    fn matches_scroll(&self, offset: Point<Pixels>) -> bool {
        self.task_hit_frame
            .as_ref()
            .is_some_and(|frame| frame.scroll_offset == offset)
    }

    fn matches_task_edit(&self, text: &str) -> bool {
        self.task_edit_byte
            .zip(self.layout.as_ref())
            .is_some_and(|(byte, layout)| {
                let before = layout.text.as_bytes();
                let after = text.as_bytes();
                before.get(..byte) == after.get(..byte)
                    && before.get(byte + 1..) == after.get(byte + 1..)
            })
    }

    pub(crate) fn index_at(&self, position: Point<Pixels>) -> Option<usize> {
        self.viewport.contains(&position).then_some(())?;
        self.index_near(position)
    }

    fn task_hit(&self, position: Point<Pixels>, editor: &Editor, window: &Window) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let frame = self.task_hit_frame.as_ref()?;
        if !self.viewport.contains(&position)
            || self.pointer_in_header(position)
            || layout.marked.is_some()
            || editor.composition.is_some()
            || frame.selection != editor.display_selection()
            || !self.matches_scroll(editor.scroll.offset())
            || frame.window_size != window.viewport_size()
        {
            return None;
        }
        let origin = self.body_origin();
        let y = position.y - origin.y;
        let index = layout.rows.partition_point(|row| row.y + row.height <= y);
        let row = layout.rows.get(index).filter(|row| row.y <= y)?;
        let preview = row
            .preview
            .as_deref()
            .filter(|preview| preview.has_task_icon())?;
        let focused = window.is_window_active() && editor.focus.is_focused(window);
        if !frame.focused
            && preview
                .list_group()
                .is_some_and(|group| preview::reveals(focused, frame.selection, group))
        {
            return None;
        }
        preview::Paint::new(Some(preview), frame.focused, frame.selection)
            .with_motion(
                self.row_shift(row),
                &self.code_slide,
                self.quote_offset(row),
            )
            .task_hit(
                row,
                origin + point(px(0.), row.y),
                position,
                &layout.symbols,
                window,
            )
    }

    fn body_origin(&self) -> Point<Pixels> {
        self.origin
            + point(
                px(0.),
                self.layout
                    .as_ref()
                    .map_or(px(0.), |layout| layout.header_delta(self.header)),
            )
    }

    fn grid_offset(&self, row: &Row) -> Pixels {
        row.grid
            .as_ref()
            .map_or(px(0.), |grid| grid.offset(self.grid_pan))
    }

    fn pointer_in_header(&self, position: Point<Pixels>) -> bool {
        let y = position.y - self.origin.y;
        self.layout
            .as_ref()
            .and_then(|layout| layout.header.as_ref())
            .is_some_and(|header| y >= px(0.) && y < header.height(self.header))
    }

    fn index_near(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let local = position - self.origin;
        if local.y < px(0.) {
            return None;
        }
        let mut rows = layout.rows.as_slice();
        if let Some(header) = &layout.header {
            if local.y < header.height(self.header) {
                if self.header.shows_preview() {
                    return Some(header.first_yaml);
                }
                let y = local.y + self.header_top;
                let index = rows[..header.row_count].partition_point(|row| row.y + row.height <= y);
                let row = &rows[index.min(header.row_count - 1)];
                return Some(row.index_at(local.x));
            }
            rows = &rows[header.row_count..];
        }
        let local = position - self.body_origin();
        let ix = rows.partition_point(|row| row.y + self.grid_band(row).end <= local.y);
        if ix == rows.len() {
            return rows.last().map(|row| row.range.end);
        }
        let next = &rows[ix];
        let row = if local.y < next.y
            && ix > 0
            && local.y - (rows[ix - 1].y + rows[ix - 1].height) < next.y - local.y
        {
            &rows[ix - 1]
        } else {
            next
        };
        Some(row.index_at_with_shift(
            row.unquote_x(local.x + self.grid_offset(row), self.quote_offset(row)),
            self.row_shift(row),
        ))
    }

    pub(crate) fn bounds_at(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        if !layout.text.is_char_boundary(offset) {
            return None;
        }
        let row = &layout.rows[layout.row_at(offset, self.head == Some((offset, true)))?];
        let x = row.x_at_with_shift(offset, self.row_shift(row))
            + row.quote_offset_at(offset, self.quote_offset(row))
            - self.grid_offset(row);
        let (top, height) = if let Some(header) = layout
            .header
            .as_ref()
            .filter(|header| row.range.start < header.end)
        {
            if self.header.shows_preview() {
                return None;
            }
            let y = row.y - self.header_top;
            let top = y.max(px(0.));
            let bottom = (y + row.height).min(header.height(self.header));
            if bottom <= top {
                return None;
            }
            (self.origin.y + top, bottom - top)
        } else {
            (
                self.body_origin().y + row.y + (self.grid_band(row).end - row.height) / 2.,
                row.height,
            )
        };
        Some(Bounds::new(
            point(self.origin.x + x, top),
            size(px(1.5), height),
        ))
    }

    fn next_code_slide(
        &self,
        layout: &Layout,
        viewport: Bounds<Pixels>,
        origin_y: Pixels,
        selection: Option<Selection>,
        reduce_motion: bool,
        now: Instant,
    ) -> code_slide::Frame {
        let previous = self.layout.as_deref();
        let same_layout = previous.is_some_and(|previous| std::ptr::eq(previous, layout));
        let top = viewport.top() - origin_y;
        let bottom = viewport.bottom() - origin_y;
        let first = layout.rows.partition_point(|row| row.y + row.height <= top);
        let mut last_group = None;
        let visible = layout.rows[first..]
            .iter()
            .take_while(|row| row.y < bottom)
            .filter_map(|row| {
                let group = row.preview.as_ref()?.code_group()?;
                if last_group.replace(group.start) == Some(group.start) {
                    return None;
                }
                (same_layout
                    || previous.is_some_and(|previous| {
                        previous.has_code_group(group, &layout.text[group.clone()])
                    }))
                .then_some(group)
            });
        code_slide::Frame::next(
            previous.map(|_| &self.code_slide),
            selection,
            reduce_motion,
            now,
            visible,
        )
    }

    fn next_line_preview(
        &self,
        layout: &Layout,
        visible_y: Range<Pixels>,
        selection: Option<Selection>,
        reduce_motion: bool,
        now: Instant,
    ) -> code_slide::LinePreviewFrame {
        let previous = self.layout.as_deref();
        let lines = layout.visible_preview_lines(visible_y).filter_map(|line| {
            let previous = previous?;
            let old = if std::ptr::eq(previous, layout) {
                &line.range
            } else {
                self.previous_preview_line(previous, layout, line, selection)?
            };
            Some((old, &line.range))
        });
        code_slide::LinePreviewFrame::next(
            previous.map(|_| &self.line_preview),
            selection,
            reduce_motion,
            now,
            lines,
        )
    }

    fn next_quote_preview(
        &self,
        layout: &Layout,
        y: Range<Pixels>,
        selection: Option<Selection>,
        reduce_motion: bool,
        now: Instant,
    ) -> code_slide::LinePreviewFrame {
        let previous = self.layout.as_deref();
        let first = layout
            .rows
            .partition_point(|row| row.y + row.height <= y.start);
        let mut last = None;
        let groups = layout.rows[first..]
            .iter()
            .take_while(|row| row.y < y.end)
            .filter_map(|row| {
                row.quote_shift?;
                let group = row.preview.as_ref()?.quote_group()?;
                if last.replace(group.start) == Some(group.start) {
                    return None;
                }
                let previous = previous?;
                let old = if std::ptr::eq(previous, layout) {
                    group
                } else {
                    previous.quote_group_at(group.start)?
                };
                Some((old, group))
            });
        code_slide::LinePreviewFrame::next(
            previous.map(|_| &self.quote_preview),
            selection,
            reduce_motion,
            now,
            groups,
        )
    }

    fn previous_preview_line<'a>(
        &self,
        previous: &'a Layout,
        layout: &Layout,
        line: &PreviewLine,
        selection: Option<Selection>,
    ) -> Option<&'a Range<usize>> {
        let start = line.range.start;
        let current = &layout.text[line.range.clone()];
        let same = previous.preview_line_at(start);
        if let Some(old) = same.filter(|old| previous.text[old.range.clone()] == *current) {
            return Some(&old.range);
        }
        let delta = layout.text.len() as isize - previous.text.len() as isize;
        if delta != 0
            && let Some(old) = start
                .checked_add_signed(-delta)
                .and_then(|start| previous.preview_line_at(start))
            && previous.text[old.range.clone()] == *current
            && !layout.preview_line_matches(old.range.start, current)
        {
            return Some(&old.range);
        }
        let old = same?;
        let old_text = &previous.text[old.range.clone()];
        let old_marker_end = old.marker_end;
        let marker_end = line.marker_end;
        let old_label = old_marker_end..=old.range.end;
        let selection_was_in_label = self.line_preview.selection().is_some_and(|selection| {
            old_label.contains(&selection.anchor) && old_label.contains(&selection.head)
        });
        if !selection_was_in_label
            || start
                .checked_add_signed(delta)
                .is_some_and(|start| layout.preview_line_matches(start, old_text))
            || previous.text[start..old_marker_end] != layout.text[start..marker_end]
        {
            return None;
        }
        let split = old_text.strip_prefix(current).is_some_and(|tail| {
            let rest = &layout.text[line.range.end..];
            rest.strip_prefix("\r\n")
                .or_else(|| rest.strip_prefix('\n'))
                .is_some_and(|next| next.starts_with(tail))
        });
        (split || selection.is_some_and(|selection| preview::reveals(true, selection, &line.range)))
            .then_some(&old.range)
    }

    fn quote_offset(&self, row: &Row) -> Pixels {
        if let Some(shift) = row.quote_shift
            && let Some(group) = row
                .preview
                .as_deref()
                .and_then(preview::RowPreview::quote_group)
        {
            return shift.sample_line(group, &self.quote_preview).offset();
        }
        px(0.)
    }

    fn row_shift(&self, row: &Row) -> Option<code_slide::Shift> {
        self.list_label_shift(row).or_else(|| self.code_shift(row))
    }

    fn list_label_shift(&self, row: &Row) -> Option<code_slide::Shift> {
        let shift = row.list_label?;
        let group = row.preview.as_ref()?.list_group()?;
        let shift = shift.sample_line(group, &self.line_preview);
        (shift.offset() != px(0.)).then_some(shift)
    }

    fn code_shift(&self, row: &Row) -> Option<code_slide::Shift> {
        row.code_shift?
            .sample(row.preview.as_ref()?.code_group()?, &self.code_slide)
    }

    pub(crate) fn line_target(
        &self,
        text: &str,
        offset: usize,
        wrap_end: bool,
        backwards: bool,
        window: &Window,
    ) -> Option<usize> {
        let layout = self.layout.as_deref()?;
        let fresh;
        let layout = if layout.text.as_ref() == text
            && !layout.links.folded_at(offset)
            && !layout.row_at(offset, wrap_end).is_some_and(|ix| {
                layout.rows[ix]
                    .math
                    .iter()
                    .any(|m| m.is_block() || (m.range.start..=m.range.end).contains(&offset))
            }) {
            layout
        } else {
            fresh = Layout::new(
                text.to_owned().into(),
                layout.width,
                None,
                layout.colors,
                None,
                window,
            );
            &fresh
        };
        let range = &layout.rows[layout.row_at(offset, wrap_end)?].range;
        Some(if backwards { range.start } else { range.end })
    }

    #[cfg(test)]
    fn vertical_target(
        &self,
        offset: usize,
        wrap_end: bool,
        row_delta: isize,
        preferred_x: Option<Pixels>,
    ) -> Option<(usize, Pixels)> {
        self.vertical_target_with_affinity(offset, wrap_end, row_delta, preferred_x)
            .map(|(offset, x, _)| (offset, x))
    }

    pub(crate) fn page_rows(&self) -> usize {
        (f32::from(self.viewport.size.height) / Metrics::LINE).max(1.) as usize
    }

    pub(crate) fn vertical_target_with_affinity(
        &self,
        offset: usize,
        wrap_end: bool,
        row_delta: isize,
        preferred_x: Option<Pixels>,
    ) -> Option<(usize, Pixels, bool)> {
        let layout = self.layout.as_ref()?;
        let rows = &layout.rows;
        let current = layout.row_at(offset, wrap_end)?;
        let target = current.checked_add_signed(row_delta)?;
        let row = rows.get(target)?;
        if let (Some(from), Some(to)) = (&rows[current].grid, &row.grid)
            && from.range == to.range
        {
            let x = preferred_x.unwrap_or_else(|| self.origin.x + from.x_at(offset));
            return Some((to.index_at(x - self.origin.x), x, false));
        }
        let x = preferred_x.unwrap_or_else(|| {
            let current = &rows[current];
            self.origin.x
                + current.x_at_with_shift(offset, self.list_label_shift(current))
                + current.quote_offset_at(offset, self.quote_offset(current))
                - self.grid_offset(current)
        });
        let x_local = x - self.origin.x + self.grid_offset(row);
        let offset = row.index_at_with_shift(
            row.unquote_x(x_local, self.quote_offset(row)),
            self.list_label_shift(row),
        );
        let wrap_end = offset == row.range.end
            && rows
                .get(target + 1)
                .is_some_and(|next| next.range.start == offset);
        Some((offset, x, wrap_end))
    }

    fn row_at(&self, offset: usize) -> Option<usize> {
        self.layout.as_ref()?.row_at(offset, false)
    }
}

struct Layout {
    rows: Vec<Row>,
    preview_lines: Vec<PreviewLine>,
    text: SharedString,
    width: Pixels,
    height: Pixels,
    header: Option<header::Header>,
    marked: Option<Range<usize>>,
    colors: Palette,
    symbols: preview::Symbols,
    math: math::Previews,
    images: images::Previews,
    links: links::Previews,
}

struct PreviewLine {
    range: Range<usize>,
    marker_end: usize,
    shifts_label: bool,
    first_row: usize,
}

#[derive(Default)]
struct Row {
    range: Range<usize>,
    body: ShapedLine,
    prefix: Option<ShapedLine>,
    x: Pixels,
    y: Pixels,
    height: Pixels,
    newline: bool,
    preview: Option<Box<preview::RowPreview>>,
    code_shift: Option<code_slide::Shift>,
    quote_shift: Option<code_slide::Shift>,
    list_label: Option<code_slide::Shift>,
    guides: Option<Box<list_guides::RowGuides>>,
    grid: Option<Box<grid::Grid>>,
    math: Vec<math::Equation>,
}

impl Row {
    fn selection_bounds(
        &self,
        origin: Point<Pixels>,
        selection: Range<usize>,
        shift: Option<code_slide::Shift>,
        quote_dx: Pixels,
    ) -> Option<Bounds<Pixels>> {
        if selection.is_empty()
            || selection.start > self.range.end
            || selection.end <= self.range.start
        {
            return None;
        }
        let x_at = |offset| {
            let offset = shift.map_or(offset, |shift| shift.selection_offset(self, offset));
            self.x_at_with_shift(offset, shift) + self.quote_offset_at(offset, quote_dx)
        };
        let left = x_at(selection.start.max(self.range.start));
        let right = x_at(selection.end.min(self.range.end));
        let leads_into_newline = self.newline && selection.end > self.range.end;
        let width = (right - left).abs() + if leads_into_newline { px(5.) } else { px(0.) };
        (width > px(0.)).then(|| {
            Bounds::new(
                origin + point(left.min(right), px(0.)),
                size(width, self.height),
            )
        })
    }

    fn quote_top(&self, previous: Option<&Self>) -> Pixels {
        if let Some(previous) = previous
            && previous.y + previous.height < self.y
            && let (Some(current), Some(previous_preview)) = (&self.preview, &previous.preview)
            && current.shares_quote(previous_preview)
        {
            return previous.y + previous.height;
        }
        self.y
    }

    fn body_start(&self) -> usize {
        self.range.end - self.body.len()
    }

    fn quote_offset_at(&self, offset: usize, dx: Pixels) -> Pixels {
        if offset >= self.body_start() {
            dx
        } else {
            px(0.)
        }
    }

    fn unquote_x(&self, x: Pixels, dx: Pixels) -> Pixels {
        if dx != px(0.) && self.prefix.is_some() {
            if x < self.x { x } else { (x - dx).max(self.x) }
        } else {
            x - dx
        }
    }

    fn x_at_with_shift(&self, offset: usize, shift: Option<code_slide::Shift>) -> Pixels {
        self.x_at(offset) + shift.map_or(px(0.), |shift| shift.offset_at(self, offset))
    }

    fn index_at_with_shift(&self, x: Pixels, shift: Option<code_slide::Shift>) -> usize {
        shift.map_or_else(|| self.index_at(x), |shift| shift.index_at(self, x))
    }

    fn index_at(&self, x: Pixels) -> usize {
        if let Some(display) = self.math.first().filter(|m| m.is_block()) {
            return display.display_index(x - self.x);
        }
        if let Some(grid) = &self.grid {
            return grid.index_at(x);
        }
        for slot in &self.math {
            let local = x - self.x_at(slot.range.start);
            if local >= px(0.) && local < slot.width() {
                return slot.display_index(local);
            }
        }
        if let Some(prefix) = self.prefix.as_ref().filter(|_| x < self.x) {
            self.range.start + closest_index(prefix, x)
        } else {
            self.body_start() + closest_index(&self.body, x - self.x)
        }
    }

    fn x_at(&self, offset: usize) -> Pixels {
        if let Some(display) = self.math.first().filter(|m| m.is_block()) {
            return self.x + display.display_x(offset);
        }
        if let Some(grid) = &self.grid {
            return grid.x_at(offset);
        }
        let body_start = self.body_start();
        if let Some(prefix) = self.prefix.as_ref().filter(|_| offset < body_start) {
            prefix.x_for_index(offset - self.range.start)
        } else {
            self.x + self.body.x_for_index(offset - body_start)
        }
    }
}

fn closest_index(line: &ShapedLine, x: Pixels) -> usize {
    if x <= px(0.) || line.len() == 0 {
        return 0;
    }
    if x >= line.width() {
        return line.len();
    }
    let last = line.runs.iter().rev().find_map(|run| run.glyphs.last());
    if let Some(last) = last.filter(|glyph| x > glyph.position.x) {
        if x - last.position.x < line.width() - x {
            return last.index;
        }
        return line.len();
    }
    line.closest_index_for_x(x)
}

impl Layout {
    fn header_delta(&self, frame: header::Frame) -> Pixels {
        self.header.as_ref().map_or(px(0.), |header| {
            header.height(frame) - header.height + px(Metrics::HEADER_BOTTOM)
        })
    }

    fn height_for(&self, frame: header::Frame) -> Pixels {
        self.height + self.header_delta(frame)
    }

    fn row_at(&self, offset: usize, wrap_end: bool) -> Option<usize> {
        let ix = self
            .rows
            .partition_point(|row| row.range.start <= offset)
            .checked_sub(1)?;
        if wrap_end
            && ix > 0
            && self.rows[ix].range.start == offset
            && self.rows[ix - 1].range.end == offset
        {
            return Some(ix - 1);
        }
        (offset <= self.rows[ix].range.end).then_some(ix)
    }

    fn visible_preview_lines(&self, y: Range<Pixels>) -> impl Iterator<Item = &PreviewLine> {
        let first = self
            .rows
            .partition_point(|row| row.y + row.height <= y.start);
        let end = self.rows.partition_point(|row| row.y < y.end);
        let gap_visible = self.rows.get(end).is_some_and(|row| {
            row.guides
                .as_ref()
                .is_some_and(|guides| row.y + guides.top() < y.end)
        });
        let rows = self
            .rows
            .get(first..end + usize::from(gap_visible))
            .unwrap_or_default();
        rows.first()
            .zip(rows.last())
            .into_iter()
            .flat_map(|(first, last)| {
                let start = self
                    .preview_lines
                    .partition_point(|line| line.range.end <= first.range.start);
                self.preview_lines[start..]
                    .iter()
                    .take_while(|line| line.range.start <= last.range.start)
            })
    }

    fn preview_line_matches(&self, start: usize, text: &str) -> bool {
        self.preview_line_at(start)
            .is_some_and(|line| self.text[line.range.clone()] == *text)
    }

    fn preview_line_at(&self, start: usize) -> Option<&PreviewLine> {
        let index = self
            .preview_lines
            .binary_search_by_key(&start, |line| line.range.start)
            .ok()?;
        self.preview_lines.get(index)
    }

    fn quote_group_at(&self, start: usize) -> Option<&Range<usize>> {
        let first = self.rows.partition_point(|row| row.range.start < start);
        self.rows
            .get(first)?
            .preview
            .as_ref()?
            .quote_group()
            .filter(|group| group.start == start)
    }

    fn has_code_group(&self, group: &Range<usize>, text: &str) -> bool {
        let first = self
            .rows
            .partition_point(|row| row.range.start < group.start);
        self.rows
            .get(first)
            .and_then(|row| row.preview.as_ref()?.code_group())
            == Some(group)
            && self.text.get(group.clone()) == Some(text)
    }

    fn new(
        text: SharedString,
        width: Pixels,
        marked: Option<Range<usize>>,
        colors: Palette,
        renderer: Option<&math::Renderer>,
        window: &Window,
    ) -> Self {
        let mut math = math::Previews::default();
        let mut images = images::Previews::default();
        let mut links = links::Previews::default();
        let mut rows = Vec::new();
        let mut preview_lines = Vec::new();
        let mut guides = list_guides::Builder::default();
        let mut y = px(0.);
        let mut symbols = preview::Symbols::default();
        let mut quote_rail = None;
        let mut quote_content_x = px(0.);
        let header = source::header_range(&text);
        let body_start = header.as_ref().map_or(0, |range| range.end);
        let lines = source::highlighted_lines(&text);
        let tables = crate::table::tables(&text, &lines);
        let mut table_rows = tables
            .iter()
            .flat_map(|table| (0..table.rows.len()).map(move |i| (table, i)))
            .peekable();
        let mut lines = lines.into_iter().peekable();
        while let Some(mut line) = lines.next() {
            let table = table_rows.next_if(|(table, i)| table.rows[*i].range == line.range);
            if table.is_some() {
                line.prefix = 0;
                line.task = None;
                line.quote = None;
            }
            links.line(&mut line, renderer);
            let line_text = &text[line.range.clone()];
            let slide = code_slide::LineSlide::new(&line, line_text);
            let allowance = slide.map_or(px(0.), code_slide::LineSlide::wrap_allowance);
            let task_space = open_task_space(&line, line_text);
            let mut shaped_text = Cow::Borrowed(line_text);
            if let Some(space) = task_space {
                shaped_text.to_mut().replace_range(space..space + 1, "x");
            }
            if table.is_some() {
                for link in &line.links {
                    let close = link.label.end - line.range.start;
                    shaped_text.to_mut().replace_range(close..close + 1, " ");
                }
            }
            let (font_size, height) = if let Some((_, index)) = table {
                let height = if index == 1 {
                    Metrics::TABLE_SEPARATOR
                } else {
                    Metrics::TABLE_ROW
                };
                (px(Metrics::FONT), px(height))
            } else if let Block::Heading(level) = line.kind {
                if line.range.start != body_start && !rows.is_empty() {
                    y += px(Metrics::HEADING_GAP);
                }
                let font_size = Metrics::heading_size(level);
                (
                    px(font_size),
                    px(Metrics::LINE.max(font_size + Metrics::HEADING_LEADING)),
                )
            } else {
                (px(Metrics::FONT), px(Metrics::LINE))
            };
            let mut equations = Vec::new();
            if (!line.math.is_empty() || !line.images.is_empty())
                && table.is_none()
                && let Some(renderer) = renderer
            {
                let color = match line.kind {
                    Block::Heading(_) => colors.heading,
                    Block::Quote => colors.quote,
                    _ => colors.text,
                };
                equations = math.line(renderer, &line, &text, font_size, color);
                if !line.images.is_empty() {
                    images.line(renderer, &line, &text, &mut equations);
                }
                if equations.first().is_some_and(math::Equation::is_block) {
                    let equation = equations.remove(0);
                    while let Some(next) = lines.next_if(|l| l.range.start < equation.range.end) {
                        line.range.end = next.range.end;
                    }
                    let rest = &text[line.range.end..];
                    let newline = rest.starts_with('\n') || rest.starts_with("\r\n");
                    let row = equation.display_row(line.range, newline, width, y);
                    y += row.height;
                    rows.push(row);
                    continue;
                }
                for equation in &equations {
                    let from = equation.range.start - line.range.start;
                    let to = equation.range.end - line.range.start;
                    shaped_text
                        .to_mut()
                        .replace_range(from..to, &" ".repeat(to - from));
                }
            }
            let shape = |line: &SourceLine, range: Range<usize>, value: &str| {
                let mut runs = text_runs(line, range.clone(), marked.as_ref(), colors);
                if matches!(table, Some((_, 0))) {
                    for run in &mut runs {
                        if run.font.weight == FontWeight::NORMAL {
                            run.font.weight = FontWeight::SEMIBOLD;
                        }
                    }
                }
                let start = line.range.start + range.start;
                let mut shaped = window.text_system().shape_line(
                    value[range].to_owned().into(),
                    font_size,
                    &runs,
                    None,
                );
                links::collapse(&mut shaped, start, &line.links, table.is_some());
                (shaped, runs)
            };
            let mut prefix = (line.prefix > 0).then(|| shape(&line, 0..line.prefix, &shaped_text));
            let mut bullet_x = prefix
                .as_mut()
                .and_then(|(prefix, runs)| preview::reserve_list_slot(prefix, &line, runs, window));
            let quote = line.quote.as_ref();
            let quote_marker = quote.and_then(|quote| quote.markers.first());
            let quote_content = quote.and_then(|quote| quote.content_start(line_text));
            let quote_x = quote.map(|quote| {
                if let Some((group_start, x)) = quote_rail
                    && group_start == quote.group.start
                {
                    return x;
                }
                let x = quote_marker
                    .zip(prefix.as_ref())
                    .map_or(px(0.), |(marker, (prefix, _))| {
                        prefix.x_for_index(marker.start)
                    });
                quote_rail = Some((quote.group.start, x));
                x
            });
            let list_marker = line
                .task
                .as_ref()
                .and_then(|task| task.marker.as_ref())
                .or_else(|| line.bullet())
                .cloned();
            let prefix_limit = if slide.is_some() || list_marker.is_some() {
                (width - font_size - allowance).max(width / 2.)
            } else {
                width / 2.
            };
            if prefix.as_ref().is_some_and(|(prefix, _)| {
                prefix.width().max(bullet_x.unwrap_or_default()) > prefix_limit
            }) {
                prefix = quote_marker.map(|marker| shape(&line, 0..marker.end, &shaped_text));
                bullet_x = None;
            }
            let start = prefix.as_ref().map_or(0, |(prefix, _)| prefix.len());
            let x = prefix.as_ref().map_or(px(0.), |(prefix, _)| prefix.width());
            let quote_target = if let Some(rail) = quote_x.filter(|_| quote_marker.is_some()) {
                rail + px(preview::QUOTE_RAIL_WIDTH + 2.)
            } else if quote.is_some_and(|quote| quote.align_continuation) {
                quote_content_x
            } else {
                x
            };
            let quote_dx = (quote_target - x).max(px(0.));
            let (mut body, mut runs) = shape(&line, start..line_text.len(), &shaped_text);
            if (!equations.is_empty() || !line.links.is_empty())
                && !body
                    .runs
                    .iter()
                    .flat_map(|run| &run.glyphs)
                    .map(|glyph| glyph.index)
                    .is_sorted()
            {
                equations.clear();
                line.links.clear();
                shaped_text = Cow::Borrowed(line_text);
                (body, runs) = shape(&line, start..line_text.len(), &shaped_text);
            }
            let wrap_x = x.max(bullet_x.unwrap_or_default());
            let body_width = (width - wrap_x - quote_dx - allowance).max(px(1.));
            let mut breaks = Vec::new();
            if !equations.is_empty()
                || (table.is_none() && !line.links.is_empty() && body.width() > body_width)
            {
                for equation in &mut equations {
                    equation.fit(body_width);
                }
                breaks = math::wrap(&line, &equations, &body, body_width, window);
            } else if table.is_none()
                && body.width() > body_width
                && let Ok(wrapped) = window.text_system().shape_text(
                    body.text.clone(),
                    font_size,
                    &runs,
                    Some(body_width),
                    None,
                )
                && let Some(wrapped) = wrapped.first()
            {
                breaks.extend(wrapped.wrap_boundaries().iter().map(|boundary| {
                    wrapped.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index
                }));
                breaks.sort_unstable();
                breaks.dedup();
                let mut stops = body.text.grapheme_indices(true).skip(1).peekable();
                breaks.retain(|ix| {
                    while stops.peek().is_some_and(|(offset, _)| offset < ix) {
                        stops.next();
                    }
                    stops.peek().is_some_and(|(offset, _)| offset == ix)
                });
            }
            line.inline_code.retain(|code| {
                let overlaps = |range: &Range<usize>| {
                    range.start < code.range.end && code.range.start < range.end
                };
                !marked.as_ref().is_some_and(overlaps)
                    && !equations.iter().any(|slot| overlaps(&slot.range))
            });
            let plan = match table {
                Some((table, index)) => Some(preview::LinePreview::table(&line, table, index)),
                None => preview::LinePreview::new(&line, task_space, quote_x),
            };
            if let Some(plan) = &plan {
                plan.cache_symbol(&mut symbols, colors, window);
            }
            let rest = &text[line.range.end..];
            let newline = rest.starts_with('\n') || rest.starts_with("\r\n");
            let body_len = body.len();
            let mut unwrapped = breaks.is_empty().then_some((body, runs));
            let mut from = 0;
            let first_row = rows.len();
            let mut equations = equations.into_iter().peekable();
            for end in breaks.into_iter().chain([body_len]) {
                let (body, runs) = unwrapped
                    .take()
                    .unwrap_or_else(|| shape(&line, start + from..start + end, &shaped_text));
                let (prefix, prefix_runs) = prefix
                    .take()
                    .map_or((None, Vec::new()), |(prefix, runs)| (Some(prefix), runs));
                let row_start = if from == 0 { 0 } else { start + from };
                let mut row = Row {
                    range: line.range.start + row_start..line.range.start + start + end,
                    body,
                    prefix,
                    x,
                    y,
                    height,
                    newline: newline && end == body_len,
                    quote_shift: code_slide::Shift::quote(line.range.start + row_start, quote_dx),
                    ..Default::default()
                };
                while let Some(equation) = equations.next_if(|e| e.range.end <= row.range.end) {
                    row.math.push(equation);
                }
                if !row.math.is_empty() {
                    math::reserve(&mut row);
                }
                row.code_shift = slide.and_then(|slide| {
                    slide.row_shift(line.range.start + line.prefix, &row, width - quote_dx)
                });
                if let Some(plan) = &plan {
                    row.preview = Some(Box::new(plan.row(
                        &row,
                        line.range.start,
                        &prefix_runs,
                        &runs,
                        colors,
                        &symbols,
                    )));
                }
                y += row.height;
                rows.push(row);
                from = end;
            }
            if let Some((table, index)) = table
                && index + 1 == table.rows.len()
            {
                grid::Grid::align(&mut rows[first_row - index..], table);
            }
            if line.ends_heading {
                y += px(Metrics::HEADING_BOTTOM);
            }
            let label = line.range.start + line.prefix;
            let line_rows = &mut rows[first_row..];
            if let Some(content) = quote_content {
                let byte = line.range.start + content;
                let index = line_rows.partition_point(|row| row.range.start <= byte) - 1;
                let row = &line_rows[index];
                quote_content_x = row.x_at(byte) + row.quote_offset_at(byte, quote_dx);
            }
            if let Some(marker) = &list_marker
                && line.code.is_none()
                && label < line.range.end
                && let Some(first) = line_rows.first()
                && first.body_start() == label
                && first.preview.as_ref().is_some_and(|p| p.has_list_icon())
            {
                let (anchor, target) = if let Some(x) = bullet_x {
                    (line.range.start + marker.end, x)
                } else {
                    let start = line.range.start + marker.start;
                    (start, first.x_at(start) + px(20.))
                };
                let dx = target - first.x_at(label);
                for row in line_rows {
                    row.list_label = code_slide::Shift::list_label(row, anchor, label, dx);
                }
            }
            guides.add_line(&line, line_text, first_row, &mut rows, &symbols, window);
            if let Some(marker) = list_marker
                .as_ref()
                .or_else(|| line.list_item.as_ref().map(|item| &item.marker))
            {
                preview_lines.push(PreviewLine {
                    marker_end: line.range.start + marker.end,
                    range: line.range,
                    shifts_label: rows[first_row..].iter().any(|row| row.list_label.is_some()),
                    first_row,
                });
            }
            links.append(line.links);
        }
        preview_lines.retain(|line| {
            line.shifts_label
                || rows[line.first_row..]
                    .iter()
                    .take_while(|row| row.range.start < line.range.end)
                    .any(|row| row.guides.is_some())
        });
        let header =
            header.map(|range| header::Header::new(range.end, &rows, &text, colors, window));
        if rows.is_empty() || (body_start == text.len() && !text.ends_with('\n')) {
            rows.push(Row {
                range: text.len()..text.len(),
                y,
                height: px(Metrics::LINE),
                ..Default::default()
            });
            y += px(Metrics::LINE);
        }
        Self {
            rows,
            preview_lines,
            text,
            width,
            height: y,
            header,
            marked,
            colors,
            symbols,
            math,
            images,
            links,
        }
    }
}

fn open_task_space(line: &SourceLine, text: &str) -> Option<usize> {
    let task = line.task.as_ref()?;
    let marker = task.marker.as_ref()?;
    (!task.done && text[marker.clone()].ends_with("[ ]")).then(|| marker.end - 2)
}

fn block_font(kind: Block) -> Font {
    let mut font = font(match kind {
        Block::Code | Block::Metadata => MONO,
        Block::Quote => QUOTE,
        _ => PROSE,
    });
    if matches!(kind, Block::Heading(_)) {
        font.weight = FontWeight::SEMIBOLD;
    }
    font
}

fn text_runs(
    line: &SourceLine,
    fragment: Range<usize>,
    marked: Option<&Range<usize>>,
    colors: Palette,
) -> Vec<TextRun> {
    let block_font = block_font(line.kind);
    let mut runs = Vec::new();
    let spans = &line.spans[line
        .spans
        .partition_point(|span| span.range.end <= fragment.start)..];
    for span in spans
        .iter()
        .take_while(|span| span.range.start < fragment.end)
    {
        let start = span.range.start.max(fragment.start);
        let end = span.range.end.min(fragment.end);
        let mut font = block_font.clone();
        let color = match span.role {
            Role::Marker => {
                font.weight = FontWeight::NORMAL;
                colors.marker
            }
            Role::Metadata => colors.muted,
            Role::Code => {
                font = gpui::font(MONO);
                if line.kind == Block::Code {
                    colors.code_block
                } else {
                    colors.code
                }
            }
            Role::Syntax(role) => colors.syntax.color(role),
            Role::Heading | Role::Link => colors.heading,
            Role::Quote => colors.quote,
            Role::Bold | Role::Italic | Role::Body => match line.kind {
                Block::Heading(_) => colors.heading,
                Block::Quote => colors.quote,
                _ => colors.text,
            },
        };
        match span.role {
            Role::Bold => font.weight = FontWeight::BOLD,
            Role::Italic => font.style = FontStyle::Italic,
            _ => {}
        }
        let mut byte = line.range.start + start;
        let end = line.range.start + end;
        while byte < end {
            let label = line
                .links
                .get(line.links.partition_point(|link| link.label.end <= byte))
                .map(|link| &link.label);
            let mut stop = end;
            for range in [label, marked].into_iter().flatten() {
                if byte < range.start {
                    stop = stop.min(range.start);
                } else if byte < range.end {
                    stop = stop.min(range.end);
                }
            }
            let linked = label.is_some_and(|range| range.contains(&byte));
            let marked = marked.is_some_and(|range| range.contains(&byte));
            let color = rgb(if linked { colors.heading } else { color }).into();
            runs.push(TextRun {
                len: stop - byte,
                font: font.clone(),
                color,
                background_color: None,
                underline: (linked || marked).then_some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                strikethrough: None,
            });
            byte = stop;
        }
    }
    runs
}

struct WritingSurface {
    editor: Entity<Editor>,
    tag_popup: Option<gpui::AnyElement>,
    text: SharedString,
    header: header::Frame,
    colors: Palette,
}

impl Element for WritingSurface {
    type RequestLayoutState = Rc<RefCell<Option<Rc<Layout>>>>;
    type PrepaintState = Geometry;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let editor = self.editor.read(cx);
        let anchor = source::header_range(&self.text)
            .filter(|_| window.is_window_active() && editor.focus.is_focused(window))
            .and_then(|range| editor.header_anchor(range.end));
        self.header = header::Frame::next(
            editor
                .geometry
                .layout
                .as_ref()
                .and_then(|layout| layout.header.as_ref())
                .map(|_| editor.geometry.header),
            anchor.is_some(),
            anchor,
            cx.reduce_motion(),
            cx.background_executor().now(),
        );
        let renderer = math::Renderer::new(editor, window, cx);
        let cache = Rc::new(RefCell::new(
            editor
                .geometry
                .layout
                .as_ref()
                .filter(|layout| {
                    layout.text == self.text
                        && layout.colors == self.colors
                        && layout.math.matches(&renderer)
                        && layout.images.matches(&renderer)
                        && layout.links.matches(&renderer)
                })
                .cloned(),
        ));
        let measured = cache.clone();
        let text = self.text.clone();
        let frame = self.header;
        let marked = editor.marked_range();
        let colors = self.colors;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = writing_width(known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(width) => width,
                _ => px(Metrics::WIDTH),
            }));
            let mut layout = measured.borrow_mut();
            if let Some(layout) = layout
                .as_ref()
                .filter(|layout| layout.width == width && layout.marked == marked)
            {
                return size(width, layout.height_for(frame));
            }
            let new_layout = Layout::new(
                text.clone(),
                width,
                marked.clone(),
                colors,
                Some(&renderer),
                window,
            );
            let height = new_layout.height_for(frame);
            *layout = Some(Rc::new(new_layout));
            size(width, height)
        });
        (id, cache)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measured: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Geometry {
        let editor = self.editor.read(cx);
        let selection = editor.display_selection();
        let width = writing_width(bounds.size.width);
        let layout = measured
            .borrow_mut()
            .take()
            .filter(|layout| layout.width == width)
            .unwrap_or_else(|| {
                Rc::new(Layout::new(
                    self.text.clone(),
                    width,
                    editor.marked_range(),
                    self.colors,
                    Some(&math::Renderer::new(editor, window, cx)),
                    window,
                ))
            });
        let viewport = window.content_mask().bounds;
        let active = window.is_window_active();
        let editing = (active && editor.focus.is_focused(window)).then_some(selection);
        let reduce_motion = cx.reduce_motion() || !active;
        let now = cx.background_executor().now();
        let body_y = bounds.origin.y + layout.header_delta(self.header);
        let header_top = layout.header.as_ref().map_or(px(0.), |header| {
            let offset = self
                .header
                .anchor
                .filter(|offset| *offset <= header.end)
                .unwrap_or(0);
            let row = &layout.rows[layout.row_at(offset, editor.wrap_end).unwrap_or(0)];
            let height = header.height(self.header);
            (row.y + row.height - height).clamp(px(0.), (header.height - height).max(px(0.)))
        });
        let code_slide =
            editor
                .geometry
                .next_code_slide(&layout, viewport, body_y, editing, reduce_motion, now);
        let visible_y = viewport.top() - body_y..viewport.bottom() - body_y;
        let line_preview = editor.geometry.next_line_preview(
            &layout,
            visible_y.clone(),
            editing,
            reduce_motion,
            now,
        );
        let grid_preview = editor.geometry.next_grid_preview(
            &layout,
            visible_y.clone(),
            editing,
            reduce_motion,
            now,
        );
        let quote_preview =
            editor
                .geometry
                .next_quote_preview(&layout, visible_y, editing, reduce_motion, now);
        let grid_pan = layout.row_at(selection.head, false).and_then(|index| {
            let row = &layout.rows[index];
            let grid = row.grid.as_ref()?;
            Some(grid.pan(
                editor.geometry.grid_pan,
                row.x_at(selection.head),
                layout.width,
            ))
        });
        let mut geometry = Geometry {
            layout: Some(layout),
            grid_pan,
            origin: bounds.origin + point((bounds.size.width - width) / 2., px(0.)),
            viewport,
            head: Some((
                selection.head,
                editor.wrap_end
                    && editor.composition.is_none()
                    && (!self.header.shows_preview()
                        || !editor.unterminated_header_end(selection.head)),
            )),
            header: self.header,
            header_top,
            gutter_since: (editing.is_some() && editor.vim_line_numbers())
                .then(|| editor.geometry.gutter_since.unwrap_or(now)),
            code_slide,
            line_preview,
            quote_preview,
            grid_preview,
            link_hits: Vec::new(),
            task_hit_frame: None,
            task_edit_byte: None,
        };
        geometry.link_hits = geometry.link_hitboxes(window);
        if editing.is_some()
            && editor.tag_menu.is_some()
            && let Some(caret) = geometry.bounds_at(selection.head)
        {
            self.tag_popup =
                Editor::tag_popup(&self.editor, caret, viewport, self.colors, window, cx);
        }
        geometry
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        geometry: &mut Geometry,
        window: &mut Window,
        cx: &mut App,
    ) {
        let editor = self.editor.read(cx);
        let focused = editor.focus.is_focused(window);
        let selection = editor.display_selection();
        let reveal_caret = editor.geometry.head != geometry.head
            || (!editor.geometry.matches_text(&self.text)
                && !editor.geometry.matches_task_edit(&self.text));
        let block = editor.vim_block();
        let head = block.as_ref().map_or(selection.head, |range| range.start);
        let caret = geometry.bounds_at(head).filter(|caret| {
            reveal_caret
                || editor
                    .geometry
                    .bounds_at(selection.head)
                    .is_some_and(|previous| {
                        let viewport = editor.geometry.viewport;
                        previous.top() < viewport.bottom()
                            && previous.bottom() > viewport.top()
                            && (caret.top() - geometry.origin.y
                                != previous.top() - editor.geometry.origin.y
                                || caret.size.height != previous.size.height)
                    })
        });
        let scroll = editor.scroll.clone();
        window.handle_input(
            &editor.focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        let paint_focused = focused && window.is_window_active();
        geometry.task_hit_frame = Some(TaskHitFrame {
            selection,
            focused: paint_focused,
            scroll_offset: scroll.offset(),
            window_size: window.viewport_size(),
        });
        for hit in &geometry.link_hits {
            window.set_cursor_style(CursorStyle::PointingHand, &hit.hitbox);
        }
        paint_rows(geometry, selection, paint_focused, window, cx);
        if let Some(start) = geometry.gutter_since {
            geometry.paint_gutter(start, window, cx);
        }
        if paint_focused
            && let Some(block) = block
            && let Some(mut bounds) = geometry.bounds_at(block.start)
        {
            bounds.size.width = geometry
                .bounds_at(block.end)
                .filter(|end| end.top() == bounds.top())
                .map_or(px(8.), |end| (end.left() - bounds.left()).max(px(4.)));
            window.paint_quad(fill(bounds, rgb(self.colors.heading).opacity(0.45)));
        }
        if let Some(popup) = &mut self.tag_popup {
            popup.paint(window, cx);
        }
        let task_editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture && task_editor.read(cx).task_press.is_some() {
                task_editor.update(cx, |editor, _| editor.cancel_task_drag(event, window));
            }
        });
        if geometry.code_slide.animating()
            || geometry.line_preview.animating()
            || geometry.quote_preview.animating()
            || geometry.grid_preview.animating()
            || (geometry
                .layout
                .as_ref()
                .is_some_and(|layout| layout.header.is_some())
                && geometry.header.animating())
        {
            window.request_animation_frame();
        }
        if paint_focused && let Some(caret) = caret {
            let viewport = geometry.viewport;
            let delta = if caret.top() < viewport.top() {
                viewport.top() - caret.top()
            } else if caret.bottom() > viewport.bottom() {
                viewport.bottom() - caret.bottom()
            } else {
                px(0.)
            };
            if delta != px(0.) {
                let offset = scroll.offset();
                let y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
                if y != offset.y {
                    window.defer(cx, move |window, _| {
                        if scroll.offset() == offset {
                            scroll.set_offset(point(offset.x, y));
                            window.refresh();
                        }
                    });
                }
            }
        }
        self.editor.update(cx, |editor, cx| {
            editor.geometry = std::mem::take(geometry);
            if self.tag_popup.is_none() {
                editor.tag_menu = None;
            }
            editor.load_image(cx);
        });
    }
}

fn paint_rows(
    geometry: &Geometry,
    selection: Selection,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(layout) = geometry.layout.as_ref() else {
        return;
    };
    let mut rows = layout.rows.as_slice();
    if let Some(header) = &layout.header {
        let bounds = Bounds::new(
            geometry.origin,
            size(layout.width, header.height(geometry.header)),
        );
        if bounds.intersects(&geometry.viewport) {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if geometry.header.shows_preview() {
                    header.paint_preview(geometry.origin, layout.width, window, cx);
                } else {
                    paint_band(
                        geometry,
                        &rows[..header.row_count],
                        geometry.origin - point(px(0.), geometry.header_top),
                        selection,
                        focused,
                        window,
                        cx,
                    );
                }
            });
        }
        rows = &rows[header.row_count..];
    }
    paint_band(
        geometry,
        rows,
        geometry.body_origin(),
        selection,
        focused,
        window,
        cx,
    );
    if focused
        && selection.anchor == selection.head
        && let Some(caret) = geometry.bounds_at(selection.head)
    {
        window.paint_quad(fill(caret, rgb(layout.colors.heading)));
    }
}

fn paint_band(
    geometry: &Geometry,
    rows: &[Row],
    origin: Point<Pixels>,
    selection: Selection,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = geometry.layout.as_ref().unwrap();
    let start = selection.anchor.min(selection.head);
    let end = selection.anchor.max(selection.head);
    let viewport = window.content_mask().bounds;
    let top = viewport.top() - origin.y;
    let bottom = viewport.bottom() - origin.y;
    let first = rows.partition_point(|row| row.y + geometry.grid_band(row).end <= top);
    let mut decorations = Vec::new();
    let mut previous = first.checked_sub(1).map(|index| &rows[index]);
    for row in &rows[first..] {
        let quote_top = row.quote_top(previous);
        let guides = row
            .guides
            .as_ref()
            .filter(|guides| row.y + guides.top() < bottom);
        if quote_top >= bottom && guides.is_none() {
            break;
        }
        previous = Some(row);
        let origin = origin + point(px(0.), row.y);
        let shift = geometry.row_shift(row);
        let quote_dx = geometry.quote_offset(row);
        let preview = preview::Paint::new(row.preview.as_deref(), focused, selection).with_motion(
            shift,
            &geometry.code_slide,
            quote_dx,
        );
        let colors = layout.colors;
        let selection_fill = if colors.selection == colors.table_bg
            && (row.grid.is_some()
                || row
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.code_group().is_some()))
        {
            rgb(colors.selection).blend(rgb(colors.heading).opacity(0.18))
        } else {
            rgb(colors.selection)
        };
        if let Some(grid) = &row.grid {
            let progress = geometry.grid_preview.progress(&grid.range);
            let preview = preview.with_grid_progress(progress);
            let band = geometry.grid_band(row);
            let dy = (band.end - row.height) / 2.;
            let mask = ContentMask {
                bounds: Bounds::new(origin, size(layout.width, band.end)),
            };
            let origin = origin - point(geometry.grid_offset(row), px(0.));
            window.with_content_mask(Some(mask), |window| {
                if progress > 0. {
                    grid.paint(row, origin, band.clone(), progress, layout.colors, window);
                }
                let text = origin + point(px(0.), dy);
                preview.paint_inline_code(row, text, layout.colors, window);
                if !band.is_empty()
                    && let Some(mut bounds) =
                        row.selection_bounds(origin, start..end, shift, quote_dx)
                {
                    bounds.origin.y += band.start;
                    bounds.size.height = band.end - band.start;
                    window.paint_quad(fill(bounds, selection_fill));
                }
                preview.text(row, text, &layout.symbols, &mut decorations, window, cx);
            });
            continue;
        }
        if quote_top < bottom {
            preview.background(
                origin,
                layout.width,
                row,
                row.y - quote_top,
                layout.colors,
                window,
            );
        }
        if row.y < bottom
            && let Some(bounds) = row.selection_bounds(origin, start..end, shift, quote_dx)
        {
            window.paint_quad(fill(bounds, selection_fill));
        }
        if let Some(guides) = guides {
            guides.paint(
                origin,
                layout.colors,
                &geometry.line_preview,
                preview.shows_raw_list_marker(),
                window,
            );
        }
        if row.y >= bottom {
            break;
        }
        if let Some(bounds) = preview.rule_bounds(row, origin, layout.width) {
            window.paint_quad(fill(bounds, rgb(layout.colors.marker).opacity(0.6)));
        }
        preview.text(row, origin, &layout.symbols, &mut decorations, window, cx);
        for equation in &row.math {
            let dx = shift.map_or(px(0.), |shift| shift.offset_at(row, equation.range.start));
            equation.paint(row, origin + point(row.x + quote_dx + dx, px(0.)), window);
        }
    }
}

pub(crate) struct Drag {
    origin: Option<Point<Pixels>>,
    grid_header: Option<(Pixels, Pixels)>,
    link: Option<links::Press>,
}

impl Drag {
    fn new(position: Point<Pixels>, shifted_preview: bool) -> Self {
        Self {
            origin: shifted_preview.then_some(position),
            grid_header: None,
            link: None,
        }
    }

    fn grid_position(&mut self, mut position: Point<Pixels>, geometry: &Geometry) -> Point<Pixels> {
        if let Some((press, center)) = self.grid_header {
            let y = geometry.body_origin().y;
            if (position.y - y - press).abs() <= px(2.) {
                position.y = y + center;
            } else {
                self.grid_header = None;
            }
        }
        position
    }

    fn update(&mut self, position: Point<Pixels>) -> bool {
        const THRESHOLD: f64 = 2.;
        if self
            .origin
            .is_some_and(|press| (position - press).magnitude() <= THRESHOLD)
        {
            return false;
        }
        self.origin = None;
        true
    }
}

pub(super) struct TaskPress {
    byte: usize,
    text: SharedString,
    scroll_offset: Point<Pixels>,
}

impl TaskPress {
    fn hits(&self, editor: &Editor, position: Point<Pixels>, window: &Window) -> bool {
        self.scroll_offset == editor.scroll.offset()
            && editor.geometry.task_hit(position, editor, window) == Some(self.byte)
    }
}

impl Editor {
    fn surface_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.task_press = None;
        if !self.geometry.matches_text(&self.display_text())
            || !self.geometry.matches_scroll(self.scroll.offset())
        {
            self.drag = None;
            return;
        }
        if !event.modifiers.shift
            && let Some(byte) = self.geometry.task_hit(event.position, self, window)
            && let Some(layout) = &self.geometry.layout
        {
            self.task_press = Some(TaskPress {
                byte,
                text: layout.text.clone(),
                scroll_offset: self.scroll.offset(),
            });
            self.drag = None;
            return;
        }
        if let Some(index) = self.geometry.index_at(event.position) {
            let row = self
                .geometry
                .layout
                .as_ref()
                .zip(self.geometry.row_at(index))
                .map(|(layout, row)| &layout.rows[row]);
            let grid_header = row
                .filter(|row| self.geometry.grid_band(row).end > row.height)
                .map(|row| {
                    (
                        event.position.y - self.geometry.body_origin().y,
                        row.y + row.height / 2.,
                    )
                });
            if !event.modifiers.shift
                && !event.modifiers.alt
                && !event.first_mouse
                && event.click_count == 1
                && let Some(link) = self.geometry.link_hit(event.position, self, window)
            {
                self.drag = Some(Drag {
                    origin: Some(event.position),
                    grid_header,
                    link: Some(links::Press::new(link, index, self)),
                });
                return;
            }
            let shifted_hit = row.is_some_and(|row| {
                !row.math.is_empty()
                    || grid_header.is_some()
                    || row.quote_offset_at(index, self.geometry.quote_offset(row)) != px(0.)
                    || self.geometry.row_shift(row).is_some_and(|shift| {
                        shift.offset_at(row, index) != px(0.)
                            || shift.hits_widened_bullet_gap(
                                row,
                                index,
                                event.position.x - self.geometry.origin.x,
                            )
                    })
            });
            window.focus(&self.focus, cx);
            let in_header = self.geometry.pointer_in_header(event.position);
            let raw_end = in_header && self.unterminated_header_end(index);
            self.drag = Some(Drag {
                grid_header,
                ..Drag::new(
                    event.position,
                    shifted_hit || (in_header && self.geometry.header.targets_preview()),
                )
            });
            self.move_caret(index, event.modifiers.shift, raw_end, cx);
        }
    }

    fn surface_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(mut drag) = self.drag.take()
            && !drag.update(event.position)
            && let Some(press) = drag.link
            && !event.modifiers.shift
            && !event.modifiers.alt
            && window.is_window_active()
            && press.matches(self)
            && let Some(link) = self.geometry.link_hit(event.position, self, window)
            && link.range.start == press.start
        {
            cx.emit(crate::LinkClicked(link.destination.clone()));
        }
        if let Some(press) = self.task_press.take()
            && !event.modifiers.shift
            && window.is_window_active()
            && self.display_text().as_ref() == press.text.as_ref()
            && self.geometry.matches_text(&press.text)
            && press.hits(self, event.position, window)
            && self.toggle_task(press.byte, window, cx)
        {
            self.geometry.task_edit_byte = Some(press.byte);
        }
    }

    fn cancel_task_drag(&mut self, event: &MouseMoveEvent, window: &Window) {
        if self.task_press.as_ref().is_some_and(|press| {
            event.pressed_button != Some(MouseButton::Left)
                || !press.hits(self, event.position, window)
        }) {
            self.task_press = None;
        }
    }

    fn surface_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_some()
            && self.geometry.matches_text(&self.display_text())
            && let Some(drag) = self.drag.as_mut()
            && drag.update(event.position)
            && let Some(index) = self
                .geometry
                .index_near(drag.grid_position(event.position, &self.geometry))
        {
            if let Some(press) = drag.link.take() {
                if event.pressed_button != Some(MouseButton::Left) || !press.matches(self) {
                    self.drag = None;
                    return;
                }
                window.focus(&self.focus, cx);
                self.move_caret(press.anchor, false, false, cx);
            }
            let raw_end = self.geometry.pointer_in_header(event.position)
                && self.unterminated_header_end(index);
            self.move_caret(index, true, raw_end, cx);
        }
    }
}

fn writing_width(available: Pixels) -> Pixels {
    let pane = available + px(2. * Metrics::GUTTER);
    available.min((pane * 0.8).max(px(Metrics::WIDTH)))
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.track_vim_focus(window, cx);
        if !self.focus.is_focused(window) || !window.is_window_active() || self.vim_modal() {
            self.tag_menu = None;
        }
        let colors = Palette::current(window, cx).for_editor(self.blurred_backdrop);
        let display = self.display_text();
        let text = self
            .geometry
            .layout
            .as_ref()
            .filter(|layout| layout.text.as_ref() == display.as_ref())
            .map_or_else(
                || SharedString::from(display.into_owned()),
                |layout| layout.text.clone(),
            );
        let page = div().w_full().child(self.render_input_actions(
            div().track_focus(&self.focus).child(WritingSurface {
                editor: cx.entity(),
                tag_popup: None,
                text,
                header: header::Frame::default(),
                colors,
            }),
            cx,
        ));
        let standalone = window.root::<Self>().flatten().is_some();
        let top = if standalone || self.vault().is_single_file() {
            Metrics::TOP
        } else {
            4.
        };
        let scroll = div()
            .id("writing-scroll")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::surface_mouse_down))
            .on_mouse_move(cx.listener(Self::surface_mouse_move))
            .on_mouse_exit(cx.listener(|editor, _, _, _| {
                editor.task_press = None;
                if editor.drag.as_ref().is_some_and(|drag| drag.link.is_some()) {
                    editor.drag = None;
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::surface_mouse_up))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|editor, _, _, _| {
                    editor.drag = None;
                    editor.task_press = None;
                }),
            )
            .child(
                div()
                    .w_full()
                    .px(px(Metrics::GUTTER))
                    .pt(px(top))
                    .pb(px(Metrics::TOP))
                    .child(page),
            );
        let mut root: Div = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.))
            .when(standalone, |root| root.bg(rgb(colors.bg)))
            .font_family(PROSE)
            .child(scroll);
        if let Some(status) = &self.status {
            root = root.child(
                div()
                    .px(px(Metrics::GUTTER))
                    .py(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(colors.muted))
                    .child(status.clone()),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::WindowAppearance;

    #[test]
    fn linked_label_includes_nested_inline_markers_but_not_the_destination() {
        let source = "[**bold**](a.md) and [$x$](b.md)";
        let line = &source::lines(source)[0];
        let colors = Palette::for_appearance(WindowAppearance::Dark);
        let runs = text_runs(line, 0..source.len(), None, colors);
        let mut offset = 0;
        for run in runs {
            for byte in offset..offset + run.len {
                let linked = line.links.iter().any(|link| link.label.contains(&byte));
                assert_eq!(run.underline.is_some(), linked, "byte {byte}");
                if linked {
                    assert_eq!(run.color, gpui::Hsla::from(rgb(colors.heading)));
                }
            }
            offset += run.len;
        }
        assert_eq!(offset, source.len());
    }

    #[test]
    fn fenced_code_uses_theme_colors_without_changing_composition_ranges() {
        let source = "```rust\r\nlet café = \"雪\"; // notes\r\n```";
        let line = &source::highlighted_lines(source)[1];
        let from = source.find('雪').unwrap();
        let marked = from..from + '雪'.len_utf8();
        for (colors, string, comment) in [
            (crate::theme::KODA_GLADE, 0x448c27, 0x52555e),
            (crate::theme::KODA_MOSS, 0x95cb82, 0x6e7075),
        ] {
            let runs = text_runs(line, 0..line.range.len(), Some(&marked), colors);
            let mut offset = line.range.start;
            let mut composition = None;
            for run in runs {
                let end = offset + run.len;
                let value = &source[offset..end];
                assert_eq!(run.font.family.as_ref(), MONO);
                if run.underline.is_some() {
                    composition = Some(offset..end);
                    assert_eq!(value, "雪");
                    assert_eq!(run.color, gpui::Hsla::from(rgb(string)));
                }
                if value == "// notes" {
                    assert_eq!(run.color, gpui::Hsla::from(rgb(comment)));
                }
                offset = end;
            }
            assert_eq!(composition, Some(marked.clone()));
            assert_eq!(offset, line.range.end);
        }
    }

    #[test]
    fn inline_strike_leaves_the_shaping_runs_unchanged() {
        let before = source::lines("# **pre ++bold++ [++link++](path) post**");
        let struck = source::lines("# **pre ~~bold~~ [~~link~~](path) post**");
        let colors = Palette::for_appearance(WindowAppearance::Dark);
        let runs = |line: &SourceLine| text_runs(line, 0..line.range.len(), None, colors);
        let before = runs(&before[0]);
        let struck = runs(&struck[0]);
        assert_eq!(before.len(), struck.len());
        for (before, struck) in before.iter().zip(&struck) {
            assert_eq!(before.len, struck.len);
            assert_eq!(before.font, struck.font);
            assert_eq!(before.color, struck.color);
            assert!(struck.strikethrough.is_none());
        }
    }

    #[test]
    fn collapsed_header_has_no_editable_bounds() {
        let text = "---\ntags: []\n---\n";
        let offset = source::header_range(text).unwrap().end;
        let geometry = geometry(vec![row(offset..offset, 0.)], text, 50.);
        assert_eq!(geometry.index_at(point(px(70.), px(44.))), None);
        assert_eq!(geometry.bounds_at(3), None);
        assert_eq!(geometry.index_at(point(px(70.), px(52.))), Some(offset));
        assert_eq!(
            geometry.bounds_at(offset).unwrap().origin,
            point(px(40.), px(50.))
        );
    }

    #[test]
    fn soft_wrap_boundary_prefers_the_continuation_row() {
        let geometry = geometry(vec![row(0..4, 0.), row(4..8, 22.)], "abcdefgh", 50.);
        assert_eq!(geometry.bounds_at(4).unwrap().top(), px(72.));
        assert_eq!(
            geometry.vertical_target(4, false, -1, None),
            Some((0, px(40.)))
        );
        assert_eq!(geometry.index_at(point(px(40.), px(39.))), None);
    }

    pub(super) fn row(range: Range<usize>, y: f32) -> Row {
        let body = ShapedLine::default().with_len(range.len());
        Row {
            range,
            body,
            prefix: None,
            x: px(0.),
            y: px(y),
            height: px(22.),
            newline: false,
            preview: None,
            code_shift: None,
            quote_shift: None,
            list_label: None,
            guides: None,
            grid: None,
            math: Vec::new(),
        }
    }

    fn geometry(rows: Vec<Row>, text: &str, y: f32) -> Geometry {
        Geometry {
            layout: Some(Rc::new(Layout {
                rows,
                preview_lines: Vec::new(),
                text: text.to_owned().into(),
                width: px(200.),
                height: px(44.),
                header: None,
                marked: None,
                colors: Palette::for_appearance(WindowAppearance::Dark),
                symbols: preview::Symbols::default(),
                math: math::Previews::default(),
                images: images::Previews::default(),
                links: links::Previews::default(),
            })),
            origin: point(px(40.), px(y)),
            viewport: Bounds::new(point(px(0.), px(40.)), size(px(300.), px(100.))),
            head: None,
            ..Geometry::default()
        }
    }
}
