use std::ops::Range;

use gpui::{Bounds, Pixels, Point, Window, fill, point, px, rgb};

use super::{Row, SourceLine, code_slide::LinePreviewFrame, preview};
use crate::theme::Palette;

const STROKE: f32 = 1.;
const PARENT_GAP: f32 = 2.;
const CHILD_GAP: f32 = 5.;
const MIN_ELBOW: f32 = 2.;

#[derive(Default)]
pub(super) struct Builder(Option<Item>);

struct Item {
    key: usize,
    first: usize,
    line: Range<usize>,
    anchor: Bounds<Pixels>,
    raw: Option<Bounds<Pixels>>,
    left: Pixels,
    rail: Pixels,
}

impl Builder {
    pub(super) fn add_line(
        &mut self,
        line: &SourceLine,
        text: &str,
        first: usize,
        rows: &mut [Row],
        symbols: &preview::Symbols,
        window: &Window,
    ) {
        let previous = self.0.take();
        let Some(item) = &line.list_item else { return };
        let row = &rows[first];
        let marker = &item.marker;
        let symbol = row
            .preview
            .as_ref()
            .and_then(|preview| preview.symbol_bounds(row, symbols, window));
        let Some(anchor) = symbol.or_else(|| marker_bounds(row, text, marker, window)) else {
            return;
        };
        let raw = symbol.and_then(|_| {
            let marker = line
                .task
                .as_ref()
                .and_then(|task| task.marker.as_ref())
                .unwrap_or(&item.marker);
            marker_bounds(row, text, marker, window)
        });
        let preceding = text[..marker.start].trim_end_matches([' ', '\t']).len();
        let rail = line
            .quote
            .as_ref()
            .filter(|quote| !quote.markers.is_empty())
            .and_then(|_| row.preview.as_ref()?.quote_right())
            .unwrap_or(px(0.));
        let left = if preceding == 0 {
            rail
        } else {
            rail.max(row.x_at(line.range.start + preceding))
        };
        let current = Item {
            key: line.range.start + marker.start,
            first,
            line: line.range.clone(),
            anchor,
            raw,
            left,
            rail,
        };
        if let Some(parent) = previous.filter(|parent| Some(parent.key) == item.parent) {
            connect(&parent, &current, rows);
        }
        self.0 = Some(current);
    }
}

fn connect(parent: &Item, child: &Item, rows: &mut [Row]) {
    let half = px(STROKE / 2.);
    let x = parent.anchor.center().x;
    let y = child.anchor.center().y;
    let left = x - half;
    let right = x + half;
    let end = child.anchor.left() - px(CHILD_GAP);
    if left < parent.left.max(child.left)
        || end - right < px(MIN_ELBOW)
        || y <= half
        || y + half >= rows[child.first].height
        || rows[parent.first + 1..child.first].iter().any(|row| {
            let dx = row.list_label.map_or(px(0.), |shift| shift.offset());
            left < parent.rail || right + px(1.) > row.x + dx
        })
    {
        return;
    }
    let mut from = parent.anchor.bottom() + px(PARENT_GAP);
    for row in &mut rows[parent.first..child.first] {
        let to = row.height;
        if from < to {
            row_guides(row, parent)
                .strokes
                .push(Bounds::from_corners(point(left, from), point(right, to)));
        }
        from = px(0.);
    }
    let previous_bottom = rows[child.first - 1].y + rows[child.first - 1].height;
    let row = &mut rows[child.first];
    let from = previous_bottom - row.y;
    row_guides(row, child).strokes.extend([
        Bounds::from_corners(point(left, from), point(right, y + half)),
        Bounds::from_corners(point(right, y - half), point(end, y + half)),
    ]);
}

fn row_guides<'a>(row: &'a mut Row, item: &Item) -> &'a mut RowGuides {
    let raw = (row.range.start == item.line.start)
        .then_some(item.raw)
        .flatten();
    row.guides.get_or_insert_with(|| {
        Box::new(RowGuides {
            line: item.line.clone(),
            raw,
            strokes: Vec::new(),
        })
    })
}

fn marker_bounds(
    row: &Row,
    text: &str,
    marker: &Range<usize>,
    window: &Window,
) -> Option<Bounds<Pixels>> {
    let (shaped, offset, x) = if let Some(prefix) = row
        .prefix
        .as_ref()
        .filter(|prefix| marker.end <= prefix.len())
    {
        (prefix, 0, px(0.))
    } else {
        let offset = row.range.len() - row.body.len();
        if marker.start < offset || marker.end > row.range.len() || row.range.is_empty() {
            return None;
        }
        (&row.body, offset, row.x)
    };
    let baseline = (row.height + shaped.ascent - shaped.descent) / 2.;
    let mut ink: Option<Bounds<Pixels>> = None;
    for run in &shaped.runs {
        for glyph in &run.glyphs {
            let byte = offset + glyph.index;
            if !marker.contains(&byte) {
                continue;
            }
            let character = text[byte..].chars().next()?;
            if let Ok(bounds) =
                window
                    .text_system()
                    .typographic_bounds(run.font_id, shaped.font_size, character)
                && !bounds.is_empty()
            {
                let bounds = Bounds::from_corners(
                    point(
                        x + glyph.position.x + bounds.left(),
                        baseline + glyph.position.y - bounds.bottom(),
                    ),
                    point(
                        x + glyph.position.x + bounds.right(),
                        baseline + glyph.position.y - bounds.top(),
                    ),
                );
                ink = Some(ink.map_or(bounds, |ink| ink.union(&bounds)));
            }
        }
    }
    ink
}

pub(super) struct RowGuides {
    line: Range<usize>,
    raw: Option<Bounds<Pixels>>,
    strokes: Vec<Bounds<Pixels>>,
}

impl RowGuides {
    pub(super) fn top(&self) -> Pixels {
        self.strokes
            .iter()
            .fold(px(0.), |top, stroke| top.min(stroke.top()))
    }

    pub(super) fn paint(
        &self,
        origin: Point<Pixels>,
        colors: Palette,
        frame: &LinePreviewFrame,
        shows_raw_marker: bool,
        window: &mut Window,
    ) {
        let opacity = frame.progress(&self.line) * 0.55;
        if opacity == 0. {
            return;
        }
        let color = rgb(colors.marker).opacity(opacity);
        for stroke in &self.strokes {
            let mut paint = |mut bounds: Bounds<Pixels>| {
                if !bounds.is_empty() {
                    bounds.origin += origin;
                    window.paint_quad(fill(bounds, color));
                }
            };
            let Some(ink) = self
                .raw
                .filter(|_| shows_raw_marker)
                .map(|ink| ink.intersect(stroke))
                .filter(|ink| !ink.is_empty())
            else {
                paint(*stroke);
                continue;
            };
            paint(Bounds::from_corners(
                stroke.origin,
                point(stroke.right(), ink.top()),
            ));
            paint(Bounds::from_corners(
                point(stroke.left(), ink.bottom()),
                stroke.bottom_right(),
            ));
            paint(Bounds::from_corners(
                point(stroke.left(), ink.top()),
                point(ink.left(), ink.bottom()),
            ));
            paint(Bounds::from_corners(
                point(ink.right(), ink.top()),
                point(stroke.right(), ink.bottom()),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::row;
    use super::*;

    #[test]
    fn uses_the_marker_center_across_wraps_and_leaves_five_pixels_before_child_ink() {
        let item = |first, line, left, right| Item {
            key: first,
            first,
            line,
            anchor: Bounds::from_corners(point(px(left), px(6.)), point(px(right), px(16.))),
            raw: None,
            left: px(0.),
            rail: px(0.),
        };
        let parent = item(0, 0..2, 9., 21.);
        let child = item(2, 2..4, 30., 40.);
        let mut rows: Vec<_> = (0..4).map(|i| row(i..i + 1, 22. * i as f32)).collect();
        rows[1].x = px(15.);
        connect(&parent, &child, &mut rows);
        assert!(rows.iter().all(|row| row.guides.is_none()));
        rows[1].x = px(25.);
        connect(&parent, &child, &mut rows);
        let guides = |index: usize| rows[index].guides.as_ref().unwrap();
        assert_eq!(guides(1).line, 0..2);
        for index in 0..3 {
            assert_eq!(guides(index).strokes[0].center().x, px(15.));
        }
        assert_eq!(guides(0).strokes[0].top(), px(18.));
        assert_eq!(guides(1).strokes[0].bottom(), px(22.));
        assert_eq!(guides(2).strokes[1].right(), px(25.));
        assert_eq!(guides(2).strokes[0].bottom(), px(11.5));
        assert!(rows[3].guides.is_none());
    }
}
