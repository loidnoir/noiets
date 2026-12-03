use std::{ops::Range, sync::Arc};

use editor_core::Buffer;
use gpui::{Bounds, LineLayout, Pixels, Point, point, px, size};

use crate::{
    display_map::DisplayMap,
    shaped::{BoxEdges, RowEdge, RowMetrics},
};

use super::{LayoutCache, Replacement};

const CARET_WIDTH: Pixels = px(1.5);
const NEWLINE_TAIL_DIVISOR: f32 = 3.;

#[derive(Clone, Copy, Default)]
pub(crate) enum Affinity {
    Upstream,
    #[default]
    Downstream,
}

#[derive(Clone, Copy)]
pub(crate) struct Hit {
    pub offset: usize,
    pub affinity: Affinity,
}

pub(super) struct VisualRow {
    pub(super) block: usize,
    row: usize,
}

pub(super) struct SourceGeometry {
    pub(super) height: Pixels,
    pub(super) row_height: Pixels,
    pub(super) before: Pixels,
    pub(super) indent: Pixels,
    pub(super) first_indent: Pixels,
    pub(super) map: DisplayMap,
    pub(super) rows: Rows,
    pub(super) expanded: Arc<[RowMetrics]>,
}

pub(super) enum Rows {
    Text {
        edges: Vec<RowEdge>,
        glyphs: GlyphPositions,
        boxes: Vec<BoxEdges>,
    },
    Replacement,
    Grid([RowEdge; 2]),
}

pub(super) struct GlyphPositions {
    visual: Vec<RowEdge>,
    logical: Vec<(usize, usize)>,
}

impl GlyphPositions {
    pub(super) fn new(layout: &LineLayout) -> Self {
        let visual: Vec<_> = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| RowEdge {
                column: glyph.index,
                x: glyph.position.x,
            })
            .collect();
        let mut logical = Vec::new();
        if !visual.iter().map(|glyph| glyph.column).is_sorted() {
            logical = visual
                .iter()
                .enumerate()
                .map(|(index, glyph)| (glyph.column, index))
                .collect();
            logical.sort_unstable();
            let mut first = visual.len();
            for (_, index) in logical.iter_mut().rev() {
                first = first.min(*index);
                *index = first;
            }
        }
        Self { visual, logical }
    }

    fn x_at(&self, column: usize, width: Pixels) -> Pixels {
        if self.logical.is_empty() {
            let index = self.visual.partition_point(|glyph| glyph.column < column);
            self.visual.get(index).map_or(width, |glyph| glyph.x)
        } else {
            let index = self.logical.partition_point(|&(at, _)| at < column);
            self.logical
                .get(index)
                .map_or(width, |&(_, visual)| self.visual[visual].x)
        }
    }

    fn column_at(&self, x: Pixels) -> usize {
        self.visual
            .iter()
            .rev()
            .find(|glyph| glyph.x <= x)
            .map_or(0, |glyph| glyph.column)
    }
}
#[derive(Clone)]
pub(super) struct SourceLine<'a> {
    pub(super) buffer: &'a Buffer,
    pub(super) range: Range<usize>,
}

impl<'a> SourceLine<'a> {
    pub(super) fn new(buffer: &'a Buffer, index: usize) -> Self {
        Self {
            buffer,
            range: buffer.line_range(index),
        }
    }

    pub(super) fn content_end(&self) -> usize {
        self.buffer.clip(self.range.end)
    }

    fn has_newline(&self) -> bool {
        self.range.end < self.buffer.len()
    }
}

impl SourceGeometry {
    fn edges(&self) -> &[RowEdge] {
        const EMPTY: [RowEdge; 2] = [RowEdge {
            column: 0,
            x: px(0.),
        }; 2];
        match &self.rows {
            Rows::Text { edges, .. } => edges,
            Rows::Grid(edges) => edges,
            Rows::Replacement => &EMPTY,
        }
    }

    fn end(&self) -> RowEdge {
        *self.edges().last().unwrap()
    }

    fn display_column(&self, source: &SourceLine<'_>, offset: usize) -> usize {
        self.map
            .to_display(offset.saturating_sub(source.range.start))
            .min(self.end().column)
    }

    fn source_offset(&self, source: &SourceLine<'_>, column: usize, forward: bool) -> usize {
        source.range.start + self.map.to_source(column, forward)
    }

    fn visible_boundary(&self, source: &SourceLine<'_>, column: usize, forward: bool) -> usize {
        let mut offset = self.source_offset(source, column, forward);
        while source.buffer.clip(offset) != offset {
            let edge = if forward {
                source.buffer.next_grapheme_boundary(offset)
            } else {
                source.buffer.clip(offset)
            };
            offset = source.range.start + self.map.snap(edge - source.range.start, forward);
        }
        offset
    }

    fn row_for_column(&self, column: usize, affinity: Affinity) -> usize {
        self.edges()[..self.row_count()]
            .partition_point(|edge| {
                edge.column < column
                    || (edge.column == column && matches!(affinity, Affinity::Downstream))
            })
            .saturating_sub(1)
    }

    pub(super) fn row_count(&self) -> usize {
        self.edges().len() - 1
    }

    fn row_at_y(&self, y: Pixels) -> usize {
        let y = y - self.before;
        if self.expanded.is_empty() {
            ((y / self.row_height) as usize).min(self.row_count() - 1)
        } else {
            self.expanded
                .partition_point(|row| row.top <= y)
                .saturating_sub(1)
        }
    }

    fn row_indent(&self, row: usize) -> Pixels {
        self.indent + if row == 0 { self.first_indent } else { px(0.) }
    }

    fn row_bounds(&self, row: usize) -> Bounds<Pixels> {
        let (top, height) = self
            .expanded
            .get(row)
            .map_or((self.row_height * row, self.row_height), |row| {
                (row.top, row.height)
            });
        Bounds::new(
            point(self.row_indent(row), self.before + top),
            size(
                (self.edges()[row + 1].x - self.edges()[row].x).max(px(0.)),
                height,
            ),
        )
    }

    pub(super) fn x_for_column(&self, row: usize, column: usize) -> Pixels {
        let left = self.edges()[row];
        let right = self.edges()[row + 1];
        let x = if column == left.column {
            left.x
        } else if column == right.column {
            right.x
        } else {
            match &self.rows {
                Rows::Text { glyphs, boxes, .. } => {
                    let index = boxes.partition_point(|item| item.display.end < column);
                    match boxes.get(index) {
                        Some(item) if item.display.start == column => item.x,
                        Some(item) if item.display.end == column => item.x + item.width,
                        _ => glyphs.x_at(column, self.end().x),
                    }
                }
                Rows::Replacement | Rows::Grid(_) => px(0.),
            }
        };
        x - left.x
    }

    fn caret_bounds(&self, source: &SourceLine<'_>, row: usize, offset: usize) -> Bounds<Pixels> {
        let mut bounds = self.row_bounds(row);
        bounds.origin.x += self.x_for_column(row, self.display_column(source, offset));
        bounds.size.width = CARET_WIDTH;
        bounds
    }

    fn row_edge(&self, source: &SourceLine<'_>, row: usize, end: bool) -> Hit {
        let column = self.edges()[row + usize::from(end)].column;
        Hit {
            offset: self.visible_boundary(source, column, !end || self.end().column == 0),
            affinity: if end {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
        }
    }

    fn hit(&self, source: &SourceLine<'_>, row: usize, x: Pixels, nearest: bool) -> Hit {
        let x = x - self.row_indent(row);
        let absolute_x = x + self.edges()[row].x;
        if let Rows::Text { boxes, .. } = &self.rows {
            let index = boxes.partition_point(|item| item.x + item.width < absolute_x);
            if let Some(item) = boxes.get(index)
                && item.x <= absolute_x
                && item.display.start >= self.edges()[row].column
                && item.display.end <= self.edges()[row + 1].column
            {
                let end = absolute_x - item.x > item.width / 2.;
                return Hit {
                    offset: source.range.start
                        + if end {
                            item.source.end
                        } else {
                            item.source.start
                        },
                    affinity: if end && item.display.end == self.edges()[row + 1].column {
                        Affinity::Upstream
                    } else {
                        Affinity::Downstream
                    },
                };
            }
        }
        let left = self.row_edge(source, row, false);
        let right = self.row_edge(source, row, true);
        if x <= px(0.) || self.edges()[row].column == self.edges()[row + 1].column {
            return left;
        }
        if nearest && x >= self.row_bounds(row).size.width {
            return right;
        }
        let buffer = source.buffer;
        let offset = match &self.rows {
            Rows::Text { glyphs, .. } if absolute_x < self.end().x => {
                self.source_offset(source, glyphs.column_at(absolute_x), true)
            }
            _ => buffer.prev_grapheme_boundary(right.offset),
        };
        let mut offset = buffer
            .clip(offset)
            .clamp(left.offset.min(right.offset), left.offset.max(right.offset));
        if nearest && left.offset < right.offset && offset < right.offset {
            let next = buffer.next_grapheme_boundary(offset).min(right.offset);
            let a = self.x_for_column(row, self.display_column(source, offset));
            let b = self.x_for_column(row, self.display_column(source, next));
            if x - a > b - x {
                offset = next;
            }
        }
        let offset = self.visible_boundary(
            source,
            self.display_column(source, offset),
            offset != right.offset,
        );
        Hit {
            offset,
            affinity: if offset == right.offset {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
        }
    }

    pub(super) fn fragments<'a>(
        &'a self,
        source: SourceLine<'_>,
        range: Range<usize>,
        newline: bool,
    ) -> impl Iterator<Item = Bounds<Pixels>> + use<'a> {
        let start = range.start.max(source.range.start);
        let crosses_newline = newline && source.has_newline() && range.end > source.range.end;
        let text_end = self.source_offset(&source, self.end().column, true);
        let end = range.end.min(text_end);
        let local_start = self.display_column(&source, start);
        let local_end = self.display_column(&source, end);
        let first = self.row_for_column(local_start, Affinity::Downstream);
        let last = if crosses_newline {
            self.row_count() - 1
        } else {
            self.row_for_column(local_end, Affinity::Upstream)
        };
        (start <= end)
            .then_some(first..=last)
            .into_iter()
            .flatten()
            .filter_map(move |row| {
                let left = local_start.max(self.edges()[row].column);
                let right = local_end.min(self.edges()[row + 1].column);
                let tail = crosses_newline && row + 1 == self.row_count();
                if left >= right && !tail {
                    return None;
                }
                let mut bounds = self.row_bounds(row);
                let left = self.x_for_column(row, left);
                let right = self.x_for_column(row, right);
                bounds.origin.x += left;
                bounds.size.width = (right - left).max(px(0.));
                if tail {
                    bounds.size.width += bounds.size.height / NEWLINE_TAIL_DIVISOR;
                }
                Some(bounds)
            })
    }
}

impl LayoutCache {
    pub(super) fn row_at_y(&self, y: Pixels, visible: Option<Range<Pixels>>) -> VisualRow {
        let block = self
            .tops
            .partition_point(|top| *top <= y)
            .saturating_sub(1)
            .min(self.blocks.len() - 1);
        let row = self.block(block).geometry.row_at_y(y - self.top(block));
        let current = VisualRow { block, row };
        let row_span = |block, row| {
            let bounds = self.block(block).geometry.row_bounds(row);
            let top = self.top(block);
            top + bounds.top()..top + bounds.bottom()
        };
        let rank = |span: Range<Pixels>| {
            let hidden = visible
                .as_ref()
                .is_some_and(|view| span.end <= view.start || span.start >= view.end);
            (hidden, (span.start - y).max(y - span.end).max(px(0.)))
        };
        let span = row_span(block, row);
        if y < span.start && block > 0 {
            let previous = block - 1;
            let row = self.block(previous).geometry.row_count() - 1;
            if rank(row_span(previous, row)) < rank(span) {
                return VisualRow {
                    block: previous,
                    row,
                };
            }
        } else if y >= span.end && block + 1 < self.blocks.len() {
            let next = block + 1;
            if rank(row_span(next, 0)) <= rank(span) {
                return VisualRow {
                    block: next,
                    row: 0,
                };
            }
        }
        current
    }

    pub fn snap_interior(&self, buffer: &Buffer, offset: usize, forward: bool) -> usize {
        let point = buffer.offset_to_point(offset);
        let Some(Some(block)) = self.blocks.get(point.line) else {
            return offset;
        };
        if block.geometry.map.hides_interior(point.column) {
            self.snap(buffer, offset, forward)
        } else {
            offset
        }
    }

    pub fn snap(&self, buffer: &Buffer, offset: usize, forward: bool) -> usize {
        let point = buffer.offset_to_point(offset);
        self.blocks
            .get(point.line)
            .and_then(Option::as_ref)
            .map_or(offset, |block| {
                let source = SourceLine::new(buffer, point.line);
                block
                    .geometry
                    .map
                    .snap_box(point.column, forward)
                    .map_or_else(
                        || {
                            block.geometry.visible_boundary(
                                &source,
                                block.geometry.display_column(&source, offset),
                                forward,
                            )
                        },
                        |column| source.range.start + column,
                    )
            })
    }

    fn block_for_offset(&self, buffer: &Buffer, offset: usize) -> usize {
        buffer.offset_to_point(offset).line
    }

    fn row_for_offset(&self, buffer: &Buffer, hit: Hit) -> VisualRow {
        let index = self.block_for_offset(buffer, hit.offset);
        let block = self.block(index);
        let column = block
            .geometry
            .display_column(&SourceLine::new(buffer, index), hit.offset);
        VisualRow {
            block: index,
            row: block.geometry.row_for_column(column, hit.affinity),
        }
    }

    pub fn caret_bounds(&self, buffer: &Buffer, hit: Hit) -> Bounds<Pixels> {
        let row = self.row_for_offset(buffer, hit);
        let block = self.block(row.block);
        let source = SourceLine::new(buffer, row.block);
        let mut bounds = block.geometry.caret_bounds(&source, row.row, hit.offset);
        if let Some(Replacement::Grid(grid)) = &block.replacement {
            bounds.origin.x = grid.x_for_column(hit.offset.saturating_sub(source.range.start));
        }
        bounds.origin.y += self.top(row.block);
        if bounds.size.height == px(0.) {
            if let Some(index) = (0..row.block)
                .rev()
                .find(|&index| self.top(index + 1) > self.top(index))
            {
                let geometry = &self.block(index).geometry;
                let visible = geometry.row_bounds(geometry.row_count() - 1);
                bounds.origin.y = self.top(index) + visible.top();
                bounds.size.height = visible.size.height;
            } else if let Some(index) = (row.block + 1..self.blocks.len())
                .find(|&index| self.top(index + 1) > self.top(index))
            {
                let visible = self.block(index).geometry.row_bounds(0);
                bounds.origin.y = self.top(index) + visible.top();
                bounds.size.height = visible.size.height;
            }
        }
        bounds
    }

    pub fn row_edge(&self, buffer: &Buffer, head: Hit, end: bool) -> Hit {
        let row = self.row_for_offset(buffer, head);
        self.block(row.block)
            .geometry
            .row_edge(&SourceLine::new(buffer, row.block), row.row, end)
    }

    pub fn vertical_hit(
        &self,
        buffer: &Buffer,
        head: Hit,
        x: Pixels,
        down: bool,
        page: Option<Pixels>,
        skip_collapsed: bool,
    ) -> Hit {
        let row = self.row_for_offset(buffer, head);
        let block = self.block(row.block);
        if let Some(page) = page.filter(|_| block.geometry.row_height > px(0.)) {
            let bounds = block.geometry.row_bounds(row.row);
            let row_height = bounds.size.height;
            let distance = row_height * (page / row_height).floor();
            if distance > px(0.) {
                let y = self.top(row.block) + bounds.top() + row_height / 2.;
                let hit = self.hit(
                    buffer,
                    point(x, y + if down { distance } else { -distance }),
                    true,
                );
                if !skip_collapsed
                    || self
                        .block(self.block_for_offset(buffer, hit.offset))
                        .geometry
                        .height
                        > px(0.)
                {
                    return hit;
                }
            }
        }
        let is_target =
            |&index: &usize| !skip_collapsed || self.block(index).geometry.height > px(0.);
        let target = match (down, row.row, row.block) {
            (true, index, block_index) if index + 1 < block.geometry.row_count() => VisualRow {
                block: block_index,
                row: index + 1,
            },
            (true, _, block_index) => {
                let Some(index) = (block_index + 1..self.blocks.len()).find(is_target) else {
                    return if skip_collapsed
                        && self.block(self.blocks.len() - 1).geometry.height == px(0.)
                    {
                        block.geometry.row_edge(
                            &SourceLine::new(buffer, block_index),
                            row.row,
                            true,
                        )
                    } else {
                        Self::document_edge(buffer, down)
                    };
                };
                VisualRow {
                    block: index,
                    row: 0,
                }
            }
            (false, index, block_index) if index > 0 => VisualRow {
                block: block_index,
                row: index - 1,
            },
            (false, _, block_index) => {
                let Some(index) = (0..block_index).rev().find(is_target) else {
                    return Self::document_edge(buffer, down);
                };
                VisualRow {
                    block: index,
                    row: self.block(index).geometry.row_count() - 1,
                }
            }
        };
        self.hit_row(buffer, target, x, true)
    }

    fn document_edge(buffer: &Buffer, end: bool) -> Hit {
        Hit {
            offset: if end { buffer.len() } else { 0 },
            affinity: Affinity::Downstream,
        }
    }

    fn hit_row(&self, buffer: &Buffer, row: VisualRow, x: Pixels, nearest: bool) -> Hit {
        let block = self.block(row.block);
        let source = SourceLine::new(buffer, row.block);
        if let Some(Replacement::Grid(grid)) = &block.replacement {
            return Hit {
                offset: grid.nearest_offset(buffer, source.range.start, x, nearest),
                affinity: Affinity::Downstream,
            };
        }
        block.geometry.hit(&source, row.row, x, nearest)
    }

    pub fn hit(&self, buffer: &Buffer, position: Point<Pixels>, nearest: bool) -> Hit {
        if position.y < px(0.) || position.y >= self.height() {
            return Self::document_edge(buffer, position.y >= self.height());
        }
        self.hit_row(buffer, self.row_at_y(position.y, None), position.x, nearest)
    }

    pub fn drag_hit(
        &self,
        buffer: &Buffer,
        position: Point<Pixels>,
        visible_y: Range<Pixels>,
    ) -> Hit {
        let bottom = px(visible_y.end.as_f32().next_down()).max(visible_y.start);
        let row = self.row_at_y(position.y.clamp(visible_y.start, bottom), Some(visible_y));
        self.hit_row(buffer, row, position.x, true)
    }

    pub fn first_fragment(&self, buffer: &Buffer, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let index = self.block_for_offset(buffer, range.start);
        self.fragments(buffer, index, range, true).next()
    }

    pub fn fragments<'a>(
        &'a self,
        buffer: &Buffer,
        index: usize,
        range: Range<usize>,
        newline: bool,
    ) -> impl Iterator<Item = Bounds<Pixels>> + use<'a> {
        let block = self.block(index);
        let source = SourceLine::new(buffer, index);
        let local = range.start.saturating_sub(source.range.start)
            ..range.end.saturating_sub(source.range.start);
        let grid = match &block.replacement {
            Some(Replacement::Grid(grid)) => Some(grid),
            _ => None,
        };
        let selectable = block.replacement.is_none();
        block
            .geometry
            .fragments(source, range, newline)
            .filter(move |_| selectable)
            .chain(
                grid.into_iter()
                    .flat_map(move |grid| grid.fragments(local.clone())),
            )
            .map(move |mut bounds| {
                bounds.origin.y += self.top(index);
                bounds
            })
    }
}
