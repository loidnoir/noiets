use std::{ops::Range, rc::Rc, sync::Arc, time::Instant};

use gpui::{Bounds, LineLayout, Pixels, Point, ShapedLine, Window, fill, point, px, rgb, size};
use pulldown_cmark::Alignment;

use super::{Geometry, Layout, Metrics, Palette, Row, Selection, code_slide::LinePreviewFrame};
use crate::table;

const INSET: f32 = 12.;
const PIPE: f32 = 4.;

pub(super) struct Grid {
    pub range: Range<usize>,
    edges: Rc<[Pixels]>,
    separator: usize,
    stops: Vec<(usize, Pixels)>,
}

impl Geometry {
    pub(super) fn next_grid_preview(
        &self,
        layout: &Layout,
        y: Range<Pixels>,
        selection: Option<Selection>,
        reduce_motion: bool,
        now: Instant,
    ) -> LinePreviewFrame {
        let previous = self.layout.as_deref();
        let first = layout
            .rows
            .partition_point(|row| row.y + row.height <= y.start);
        let groups = layout.rows[first..]
            .iter()
            .take_while(|row| row.y < y.end)
            .enumerate()
            .filter_map(|(i, row)| {
                let group = &row.grid.as_ref()?.range;
                if i != 0 && row.range.start != group.start {
                    return None;
                }
                let previous = previous?;
                if std::ptr::eq(previous, layout) {
                    return Some((group, group));
                }
                let at = |start| {
                    let row = &previous.rows[previous.row_at(start, false)?];
                    let old = &row.grid.as_ref()?.range;
                    (old.start == start).then_some(old)
                };
                let delta = previous.text.len() as isize - layout.text.len() as isize;
                if delta != 0
                    && let Some(old) = group.start.checked_add_signed(delta).and_then(at)
                    && previous.text[old.clone()] == layout.text[group.clone()]
                {
                    return Some((old, group));
                }
                Some((at(group.start)?, group))
            });
        LinePreviewFrame::next(
            previous.map(|_| &self.grid_preview),
            selection,
            reduce_motion,
            now,
            groups,
        )
    }

    pub(super) fn grid_band(&self, row: &Row) -> Range<Pixels> {
        let mut band = px(0.)..row.height;
        if let Some(grid) = &row.grid {
            let extra = px(Metrics::TABLE_SEPARATOR) * self.grid_preview.progress(&grid.range);
            if row.range.start == grid.range.start {
                band.end += extra;
            } else if row.range.start == grid.separator {
                band.start += extra;
            }
        }
        band
    }
}

struct Measured {
    bounds: Vec<Range<Pixels>>,
    indent: Pixels,
}

impl Measured {
    fn new(line: &ShapedLine, source: &table::Row) -> Self {
        let mut bounds = vec![line.width()..px(0.); source.cells.len()];
        let indent = line.text.len() - line.text.trim_start_matches([' ', '\t']).len();
        let mut indent_width = px(0.);
        let mut glyphs = line.runs.iter().flat_map(|run| &run.glyphs).peekable();
        while let Some(glyph) = glyphs.next() {
            let left = glyph.position.x;
            let right = glyphs.peek().map_or(line.width(), |next| next.position.x);
            if glyph.index < indent {
                indent_width += right - left;
                continue;
            }
            let byte = source.range.start + glyph.index;
            let index = source.cells.partition_point(|cell| cell.end <= byte);
            if source
                .cells
                .get(index)
                .is_some_and(|cell| cell.contains(&byte))
            {
                let extent = &mut bounds[index];
                extent.start = extent.start.min(left);
                extent.end = extent.end.max(right);
            }
        }
        for extent in &mut bounds {
            if extent.end < extent.start {
                *extent = px(0.)..px(0.);
            }
        }
        Self {
            bounds,
            indent: indent_width,
        }
    }
}

impl Grid {
    pub fn align(rows: &mut [Row], table: &table::Table) {
        let mut widths = Vec::new();
        let mut left = px(0.);
        let measurements = rows
            .iter()
            .zip(&table.rows)
            .map(|(row, source)| {
                let measured = Measured::new(&row.body, source);
                left = left.max(measured.indent);
                if widths.len() < source.cells.len() {
                    widths.resize(source.cells.len(), px(Metrics::TABLE_MIN_WIDTH));
                }
                for (width, bounds) in widths.iter_mut().zip(&measured.bounds) {
                    *width = (*width).max(bounds.end - bounds.start + px(2. * INSET));
                }
                measured
            })
            .collect::<Vec<_>>();
        let mut edges = vec![left];
        for width in widths {
            left += width.ceil();
            edges.push(left);
        }
        let edges: Rc<[Pixels]> = edges.into();
        let range = rows[0].range.start..rows.last().unwrap().range.end;
        let separator = rows[1].range.start;
        for ((row, source), measured) in rows.iter_mut().zip(&table.rows).zip(measurements) {
            let mut grid = Self {
                edges: edges.clone(),
                range: range.clone(),
                separator,
                stops: Vec::new(),
            };
            grid.position(&mut row.body, source, &table.alignments, measured);
            row.grid = Some(Box::new(grid));
        }
    }

    fn position(
        &mut self,
        line: &mut ShapedLine,
        row: &table::Row,
        alignments: &[Alignment],
        measured: Measured,
    ) {
        let start = row.range.start;
        let leading = line.text.trim_start_matches([' ', '\t']).starts_with('|');
        let mut positions = vec![None; line.len() + 1];
        for glyph in line.runs.iter().flat_map(|run| &run.glyphs) {
            positions[glyph.index].get_or_insert(glyph.position.x);
        }
        positions[line.len()] = Some(line.width());
        for (i, (cell, bounds)) in row.cells.iter().zip(measured.bounds).enumerate() {
            let from = cell.start - start;
            let to = cell.end - start;
            let left = self.edges[i];
            let right = self.edges[i + 1];
            let width = bounds.end - bounds.start;
            let alignment = if start == self.separator {
                Alignment::Left
            } else {
                alignments.get(i).copied().unwrap_or(Alignment::None)
            };
            let x = match alignment {
                Alignment::Right => right - px(INSET) - width,
                Alignment::Center => (left + right - width) / 2.,
                _ => left + px(INSET),
            };
            let lo = if i == 0 && !leading {
                0
            } else {
                row.pipes[i - usize::from(!leading)] + 1 - start
            };
            let hi = row
                .pipes
                .get(i + usize::from(leading))
                .map_or(line.len(), |pipe| pipe - start);
            for (index, stop) in positions[lo..from].iter_mut().enumerate() {
                let fraction = index as f32 / (from - lo) as f32;
                *stop = Some(left + px(PIPE) + (x - left - px(PIPE)) * fraction);
            }
            for stop in positions[from..to].iter_mut().flatten() {
                *stop += x - bounds.start;
            }
            for (index, stop) in positions[to..hi].iter_mut().enumerate() {
                let fraction = index as f32 / (hi - to) as f32;
                *stop = Some(x + width + (right - x - width - px(PIPE)) * fraction);
            }
            if hi == line.len() {
                positions[hi] = Some(if hi == to {
                    x + width
                } else {
                    right - px(PIPE)
                });
            }
        }
        for (i, &pipe) in row.pipes.iter().enumerate() {
            let edge = self.edges[i + usize::from(!leading)];
            positions[pipe - start] = Some(edge);
            if i + 1 == row.pipes.len() && i + usize::from(!leading) == row.cells.len() {
                for (n, stop) in positions[pipe - start + 1..].iter_mut().enumerate() {
                    *stop = Some(edge + px(PIPE * (n + 1) as f32));
                }
            }
        }
        let mut runs = line.runs.clone();
        for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
            glyph.position.x = positions[glyph.index].unwrap();
        }
        let width = positions[line.len()].unwrap();
        **line = Arc::new(LineLayout {
            font_size: line.font_size,
            width,
            ascent: line.ascent,
            descent: line.descent,
            runs,
            len: line.len(),
        });
        for (index, cell) in row.cells.iter().enumerate() {
            if cell.is_empty() && line.text.as_bytes().get(cell.start - start) == Some(&b'|') {
                positions[cell.start - start] = Some(self.edges[index] + px(INSET));
            }
        }
        self.stops = positions
            .into_iter()
            .enumerate()
            .filter_map(|(byte, x)| Some((start + byte, x?)))
            .collect();
    }

    pub fn index_at(&self, x: Pixels) -> usize {
        self.stops
            .iter()
            .min_by_key(|(_, at)| (*at - x).abs())
            .unwrap()
            .0
    }

    pub fn x_at(&self, byte: usize) -> Pixels {
        let index = self.stops.partition_point(|(at, _)| *at < byte);
        self.stops[index.min(self.stops.len() - 1)].1
    }

    pub fn pan(
        &self,
        previous: Option<(usize, Pixels)>,
        caret: Pixels,
        width: Pixels,
    ) -> (usize, Pixels) {
        let right = *self.edges.last().unwrap() + px(PIPE);
        let max = (right.max(caret) + px(2.) - width).max(px(0.));
        let previous = self.offset(previous);
        let margin = px(48.).min(width / 3.);
        let offset = previous
            .clamp(caret + margin - width, caret - margin)
            .clamp(px(0.), max);
        (self.range.start, offset)
    }

    pub fn offset(&self, pan: Option<(usize, Pixels)>) -> Pixels {
        pan.filter(|(start, _)| *start == self.range.start)
            .map_or(px(0.), |(_, x)| x)
    }

    pub fn paint(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        band: Range<Pixels>,
        progress: f32,
        colors: Palette,
        window: &mut Window,
    ) {
        let first = row.range.start == self.range.start;
        let separator = row.range.start == self.separator;
        if band.is_empty() || (separator && row.range.end == self.range.end) {
            return;
        }
        let left = self.edges[0] + px(PIPE / 2.);
        let width = *self.edges.last().unwrap() - self.edges[0];
        let rule = rgb(colors.marker).opacity(0.4 * progress);
        let origin = origin + point(px(0.), band.start);
        let top = origin + point(left, px(0.));
        let height = band.end - band.start;
        let bounds = Bounds::new(top, size(width, height));
        if first {
            window.paint_quad(fill(bounds, rgb(colors.table_bg).opacity(progress)));
            window.paint_quad(fill(Bounds::new(top, size(width, px(1.))), rule));
        } else if let Some(tint) = colors.glass_overlay {
            window.paint_quad(fill(bounds, tint.opacity(progress)));
        }
        for x in self.edges.iter() {
            let pos = origin + point(*x + px(PIPE / 2.), px(0.));
            window.paint_quad(fill(Bounds::new(pos, size(px(1.), height)), rule));
        }
        if !separator {
            let bottom = top + point(px(0.), height - px(1.));
            window.paint_quad(fill(Bounds::new(bottom, size(width, px(1.))), rule));
        }
    }
}
