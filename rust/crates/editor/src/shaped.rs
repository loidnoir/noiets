use std::{cell::OnceCell, ops::Range, sync::Arc};

use editor_core::Buffer;
use gpui::{
    App, Bounds, ImageId, LineLayout, Pixels, Point, RenderImage, ShapedLine, SharedString, Size,
    TextAlign, TextRun, Window, WindowTextSystem, WrappedLine, point, px,
};

use crate::{
    EditorPalette, EditorTheme, FontRole,
    display_map::DisplayMap,
    elements::{self, heading, highlight, strikethrough, underline},
    presentation::{Face, Presentation, RunPlacement},
};

#[derive(Clone, Copy)]
pub(crate) struct RowEdge {
    pub column: usize,
    pub x: Pixels,
}

pub(crate) enum ShapedBlock {
    Uniform(WrappedLine),
    Mixed(MixedLine),
}

pub(crate) struct MixedLine {
    #[cfg(test)]
    text: SharedString,
    geometry: Arc<LineLayout>,
    pieces: Vec<Piece>,
    boxes: Vec<InlinePlacement>,
    rows: Arc<[RowMetrics]>,
}

pub(crate) struct InlineBox {
    pub source: Range<usize>,
    pub image: Arc<RenderImage>,
    pub size: Size<Pixels>,
    pub ascent: Pixels,
    pub padding: Pixels,
}

#[derive(Clone)]
pub(crate) struct BoxEdges {
    pub source: Range<usize>,
    pub display: Range<usize>,
    pub x: Pixels,
    pub width: Pixels,
}

struct InlinePlacement {
    edges: BoxEdges,
    image: Arc<RenderImage>,
    size: Size<Pixels>,
    ascent: Pixels,
    padding: Pixels,
    row: usize,
    row_x: Pixels,
}

#[derive(Clone, Copy)]
pub(crate) struct RowMetrics {
    pub top: Pixels,
    pub height: Pixels,
    pub baseline: Pixels,
}

struct Piece {
    row: usize,
    x: Pixels,
    line: ShapedLine,
    centered_cap_height: Option<Pixels>,
}

struct SizeGroup<'a> {
    object: Option<&'a InlineBox>,
    size: Pixels,
    nominal_size: Pixels,
    placement: RunPlacement,
    end: usize,
    runs: Vec<TextRun>,
    minimum_width: Pixels,
    trailing_pad: Pixels,
}

pub(crate) struct BlockShaper<'a> {
    pub theme: &'a EditorTheme,
    pub palette: EditorPalette,
    pub text_system: WindowTextSystem,
    pub marker_text_system: Option<&'a dyn gpui::PlatformTextSystem>,
    pub dash: OnceCell<(Pixels, Pixels)>,
}

impl BlockShaper<'_> {
    pub fn shape(
        &self,
        buffer: &Buffer,
        start: usize,
        width: Pixels,
        presentation: &Presentation,
        first_inset: Pixels,
    ) -> (ShapedBlock, Vec<RowEdge>, Pixels) {
        let text: SharedString = presentation.text.clone().into();
        let stop = presentation.column_stop;
        let Self {
            theme, text_system, ..
        } = self;
        let base = role(theme, presentation.base);
        let groups = self.size_groups(presentation, text.len());
        let base_size = base.size.max(px(1.));
        let base_font = text_system.resolve_font(&base.font);
        let ascent = text_system.ascent(base_font, base_size);
        let descent = text_system.descent(base_font, base_size).abs();
        let (mut shaped, edges, ascent, descent) = if presentation.boxes.is_empty()
            && groups.len() <= 1
            && groups
                .first()
                .is_none_or(|group| group.placement == RunPlacement::Baseline)
            && stop.is_none()
            && first_inset == px(0.)
        {
            let (size, runs) = groups.first().map_or((base_size, &[][..]), |group| {
                (group.size, group.runs.as_slice())
            });
            let wrapped = text_system
                .shape_text(text, size, runs, Some(width), None)
                .expect("could not shape editor line")
                .remove(0);
            let edges = wrapped
                .wrap_boundaries()
                .iter()
                .map(|boundary| {
                    let glyph = &wrapped.runs()[boundary.run_ix].glyphs[boundary.glyph_ix];
                    RowEdge {
                        column: glyph.index,
                        x: glyph.position.x,
                    }
                })
                .collect();
            let ascent = ascent.max(wrapped.ascent());
            let descent = descent.max(wrapped.descent());
            (ShapedBlock::Uniform(wrapped), edges, ascent, descent)
        } else {
            let (mixed, edges) = MixedLine::shape(
                buffer,
                start,
                text,
                (width, first_inset),
                groups,
                text_system,
                &presentation.preview.map,
            );
            let ascent = ascent.max(mixed.geometry.ascent);
            let descent = descent.max(mixed.geometry.descent);
            (ShapedBlock::Mixed(mixed), edges, ascent, descent)
        };
        let row_height = ((ascent + descent).ceil() + theme.line_spacing).max(px(1.));
        if let ShapedBlock::Mixed(mixed) = &mut shaped {
            mixed.measure_rows(
                edges.len() + 1,
                ascent,
                descent,
                row_height,
                theme.line_spacing,
            );
        }
        (shaped, edges, row_height)
    }

    fn size_groups<'a>(
        &self,
        presentation: &'a Presentation,
        text_len: usize,
    ) -> Vec<SizeGroup<'a>> {
        let stop = presentation.column_stop;
        let Self { theme, palette, .. } = self;
        let mut groups = Vec::<SizeGroup>::new();
        let mut offset = 0;
        let map = &presentation.preview.map;
        let mut boxes = presentation
            .boxes
            .iter()
            .map(|item| {
                (
                    map.to_display(item.source.start)..map.to_display(item.source.end),
                    item,
                )
            })
            .peekable();
        let mut runs = presentation.runs.iter().peekable();
        while let Some(styled) = runs.peek() {
            if let Some((span, item)) = boxes.peek().filter(|(span, _)| span.start == offset) {
                groups.push(SizeGroup {
                    object: Some(item),
                    size: px(0.),
                    nominal_size: px(0.),
                    placement: RunPlacement::Baseline,
                    end: span.end,
                    runs: Vec::new(),
                    minimum_width: px(0.),
                    trailing_pad: px(0.),
                });
                offset = span.end;
                boxes.next();
                continue;
            }
            if styled.end <= offset {
                runs.next();
                continue;
            }
            let end = boxes
                .peek()
                .map_or(styled.end, |(span, _)| span.start.min(styled.end));
            let role = role(theme, styled.style.face);
            let mut font = role.font.clone();
            if styled.style.bold {
                font = font.bold();
            }
            if styled.style.italic {
                font = font.italic();
            }
            let color = elements::ink_colour(styled.style.ink, palette);
            let nominal_size = role.size.max(px(1.));
            let placement = styled.style.placement;
            let size = placement.size(nominal_size);
            if groups.last().is_none_or(|group| {
                group.object.is_some()
                    || group.size != size
                    || group.nominal_size != nominal_size
                    || group.placement != placement
                    || stop.is_some_and(|stop| stop.column == offset)
            }) {
                groups.push(SizeGroup {
                    object: None,
                    size,
                    nominal_size,
                    placement,
                    end: offset,
                    runs: Vec::new(),
                    minimum_width: px(0.),
                    trailing_pad: px(0.),
                });
            }
            let group = groups.last_mut().unwrap();
            group.runs.push(TextRun {
                len: end - offset,
                font,
                color,
                background_color: highlight::background(styled.style.highlight, palette),
                strikethrough: strikethrough::text_style(styled.style.strike, theme.strikethrough),
                underline: underline::text_style(styled.style.underline, theme.underline, color),
            });
            offset = end;
            group.end = offset;
            if let Some(stop) = stop.filter(|stop| stop.column == offset) {
                group.minimum_width = stop.minimum_width;
                group.trailing_pad = stop.trailing_pad;
            }
        }
        if let Some(group) = groups.last_mut()
            && group.end < text_len
        {
            group.runs.last_mut().unwrap().len += text_len - group.end;
            group.end = text_len;
        }
        groups
    }
}

impl ShapedBlock {
    #[cfg(test)]
    pub fn source(&self) -> &str {
        match self {
            Self::Uniform(line) => &line.text,
            Self::Mixed(line) => &line.text,
        }
    }

    pub fn layout(&self) -> &Arc<LineLayout> {
        match self {
            Self::Uniform(line) => &line.unwrapped_layout,
            Self::Mixed(line) => &line.geometry,
        }
    }

    pub fn row_metrics(&self) -> Arc<[RowMetrics]> {
        match self {
            Self::Mixed(mixed) => mixed.rows.clone(),
            Self::Uniform(_) => Arc::from([]),
        }
    }

    pub fn boxes(&self) -> impl Iterator<Item = &BoxEdges> {
        match self {
            Self::Mixed(mixed) => mixed.boxes.as_slice(),
            Self::Uniform(_) => &[],
        }
        .iter()
        .map(|placement| &placement.edges)
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        row_height: Pixels,
        first_inset: Pixels,
        background: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        match self {
            Self::Uniform(line) => {
                if background {
                    let _ = line.paint_background(
                        origin,
                        row_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                } else {
                    let _ = line.paint(origin, row_height, TextAlign::Left, None, window, cx);
                }
            }
            Self::Mixed(mixed) => {
                for piece in &mixed.pieces {
                    let inset = if piece.row == 0 { first_inset } else { px(0.) };
                    let metrics =
                        mixed
                            .rows
                            .get(piece.row)
                            .copied()
                            .unwrap_or_else(|| RowMetrics {
                                top: row_height * piece.row,
                                height: row_height,
                                baseline: baseline(row_height, &mixed.geometry),
                            });
                    let row_height = metrics.height;
                    let row = origin + point(piece.x + inset, metrics.top);
                    if background {
                        let _ = piece.line.paint_background(
                            row,
                            row_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    } else {
                        let target = piece
                            .centered_cap_height
                            .map_or(metrics.baseline, |cap| (row_height + cap) / 2.);
                        let offset = target - baseline(row_height, &piece.line);
                        let _ = piece.line.paint(
                            row + point(px(0.), offset),
                            row_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }

    pub fn paint_boxes(
        &self,
        origin: Point<Pixels>,
        first_inset: Pixels,
        window: &mut Window,
        failed: &mut Vec<ImageId>,
    ) {
        let Self::Mixed(mixed) = self else {
            return;
        };
        for item in &mixed.boxes {
            let bounds = item.bounds(origin, first_inset, mixed.rows[item.row]);
            if window
                .paint_image(
                    bounds,
                    bounds,
                    Default::default(),
                    item.image.clone(),
                    0,
                    false,
                )
                .is_err()
            {
                failed.push(item.image.id);
            }
        }
    }
}

impl InlinePlacement {
    fn bounds(
        &self,
        origin: Point<Pixels>,
        first_inset: Pixels,
        metrics: RowMetrics,
    ) -> Bounds<Pixels> {
        let inset = if self.row == 0 { first_inset } else { px(0.) };
        Bounds::new(
            origin
                + point(
                    self.edges.x - self.row_x + inset + self.padding,
                    metrics.top + metrics.baseline - self.ascent,
                ),
            self.size,
        )
    }
}

pub(crate) fn baseline(height: Pixels, layout: &LineLayout) -> Pixels {
    (height + layout.ascent - layout.descent) / 2.
}

impl MixedLine {
    fn shape(
        buffer: &Buffer,
        start: usize,
        text: SharedString,
        widths: (Pixels, Pixels),
        groups: Vec<SizeGroup<'_>>,
        text_system: &WindowTextSystem,
        map: &DisplayMap,
    ) -> (Self, Vec<RowEdge>) {
        let (geometry, groups, mut boxes) = shape_mixed_groups(&text, groups, text_system);
        let breaks = mixed_wraps(&geometry, buffer, start, &text, widths, map, &boxes);
        let pieces = split_mixed_groups(groups, &breaks, text_system);
        for item in &mut boxes {
            item.row = breaks.partition_point(|edge| edge.column <= item.edges.display.start);
            item.row_x = item
                .row
                .checked_sub(1)
                .map_or(px(0.), |index| breaks[index].x);
        }
        (
            Self {
                #[cfg(test)]
                text,
                geometry: Arc::new(geometry),
                pieces,
                boxes,
                rows: Arc::from([]),
            },
            breaks,
        )
    }

    fn measure_rows(
        &mut self,
        count: usize,
        ascent: Pixels,
        descent: Pixels,
        normal: Pixels,
        spacing: Pixels,
    ) {
        if self.boxes.is_empty() {
            return;
        }
        let mut metrics = vec![(ascent, descent, px(0.)); count];
        for item in &self.boxes {
            let (above, below, tallest) = &mut metrics[item.row];
            *above = (*above).max(item.ascent);
            *below = (*below).max(item.size.height - item.ascent);
            *tallest = (*tallest).max(item.size.height);
        }
        let mut top = px(0.);
        self.rows = metrics
            .into_iter()
            .map(|(ascent, descent, tallest)| {
                let height = ((ascent + descent).ceil() + spacing)
                    .max(tallest)
                    .max(normal);
                let baseline = (height + ascent - descent) / 2.;
                let row = RowMetrics {
                    top,
                    height,
                    baseline,
                };
                top += height;
                row
            })
            .collect();
    }
}

struct ShapedGroup {
    start: usize,
    end: usize,
    x: Pixels,
    line: ShapedLine,
    cap_centered: bool,
}

impl Piece {
    fn new(
        row: usize,
        x: Pixels,
        line: ShapedLine,
        cap_centered: bool,
        text_system: &WindowTextSystem,
    ) -> Self {
        let centered_cap_height = if cap_centered {
            line.runs
                .iter()
                .map(|run| text_system.cap_height(run.font_id, line.font_size))
                .max()
        } else {
            None
        };
        Self {
            row,
            x,
            line,
            centered_cap_height,
        }
    }
}

fn shape_mixed_groups(
    text: &str,
    groups: Vec<SizeGroup<'_>>,
    text_system: &WindowTextSystem,
) -> (LineLayout, Vec<ShapedGroup>, Vec<InlinePlacement>) {
    let mut geometry = LineLayout {
        len: text.len(),
        ..Default::default()
    };
    let mut offset = 0;
    let mut shaped_groups = Vec::with_capacity(groups.len());
    let mut boxes = Vec::new();
    for group in groups {
        if let Some(item) = group.object {
            let width = item.size.width + item.padding * 2.;
            boxes.push(InlinePlacement {
                edges: BoxEdges {
                    source: item.source.clone(),
                    display: offset..group.end,
                    x: geometry.width,
                    width,
                },
                image: item.image.clone(),
                size: item.size,
                ascent: item.ascent,
                padding: item.padding,
                row: 0,
                row_x: px(0.),
            });
            geometry.width += width;
            offset = group.end;
            continue;
        }
        let line = text_system.shape_line(
            text[offset..group.end].to_owned().into(),
            group.size,
            &group.runs,
            None,
        );
        let x = geometry.width;
        geometry
            .runs
            .extend(line.runs.iter().cloned().map(|mut run| {
                for glyph in &mut run.glyphs {
                    glyph.index += offset;
                    glyph.position.x += x;
                }
                run
            }));
        geometry.width += line.width.max(group.minimum_width) + group.trailing_pad;
        let cap_centered = matches!(group.placement, RunPlacement::CapCentered { .. });
        if !cap_centered {
            geometry.ascent = geometry.ascent.max(line.ascent);
            geometry.descent = geometry.descent.max(line.descent);
        }
        shaped_groups.push(ShapedGroup {
            start: offset,
            end: group.end,
            x,
            line,
            cap_centered,
        });
        offset = group.end;
    }
    (geometry, shaped_groups, boxes)
}

fn split_mixed_groups(
    shaped_groups: Vec<ShapedGroup>,
    breaks: &[RowEdge],
    text_system: &WindowTextSystem,
) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut row = 0;
    let mut row_x = px(0.);
    for ShapedGroup {
        start,
        end,
        x,
        line,
        cap_centered,
    } in shaped_groups
    {
        let mut cursor = line.cursor();
        let mut from = start;
        while let Some(edge) = breaks.get(row).filter(|edge| edge.column <= end) {
            if edge.column > from {
                let x = x + cursor.x_offset() - row_x;
                pieces.push(Piece::new(
                    row,
                    x,
                    cursor.take_until(edge.column - start),
                    cap_centered,
                    text_system,
                ));
            }
            from = from.max(edge.column);
            row_x = edge.x;
            row += 1;
        }
        if from < end {
            let x = x + cursor.x_offset() - row_x;
            let line = if from == start {
                line
            } else {
                cursor.take_until(end - start)
            };
            pieces.push(Piece::new(row, x, line, cap_centered, text_system));
        }
    }
    pieces
}

fn mixed_wraps(
    layout: &LineLayout,
    buffer: &Buffer,
    start: usize,
    text: &str,
    (width, first_inset): (Pixels, Pixels),
    map: &DisplayMap,
    boxes: &[InlinePlacement],
) -> Vec<RowEdge> {
    if layout.width + first_inset <= width {
        return Vec::new();
    }
    let mut glyphs = layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .collect::<Vec<_>>();
    glyphs.sort_by_key(|glyph| glyph.index);
    glyphs.dedup_by_key(|glyph| glyph.index);
    let mut edges = Vec::new();
    let mut grapheme = start;
    let mut last_x = px(0.);
    let mut clusters: Vec<_> = glyphs
        .into_iter()
        .filter_map(|glyph| {
            let source = start + map.to_source(glyph.index, true);
            while grapheme < source {
                grapheme = buffer.next_grapheme_boundary(grapheme);
            }
            if grapheme != source || glyph.position.x < last_x {
                return None;
            }
            last_x = glyph.position.x;
            Some(RowEdge {
                column: glyph.index,
                x: last_x,
            })
        })
        .collect();
    if !boxes.is_empty() {
        let anchors = boxes.iter().flat_map(|item| {
            let edge = &item.edges;
            [
                RowEdge {
                    column: edge.display.start,
                    x: edge.x,
                },
                RowEdge {
                    column: edge.display.end,
                    x: edge.x + edge.width,
                },
            ]
        });
        clusters = anchors
            .filter(|edge| edge.column < layout.len)
            .chain(clusters)
            .collect();
        clusters.sort_by_key(|edge| edge.column);
        clusters.dedup_by_key(|edge| edge.column);
    }
    let mut clusters = clusters.into_iter().peekable();
    let mut row_start = RowEdge {
        column: 0,
        x: px(0.),
    };
    let mut word_edge = None;
    while let Some(edge) = clusters.next() {
        if edge.column > row_start.column && text[..edge.column].ends_with(char::is_whitespace) {
            word_edge = Some(edge);
        }
        let right = clusters.peek().map_or(layout.width, |next| next.x);
        let available = if edges.is_empty() {
            (width - first_inset).max(px(1.))
        } else {
            width
        };
        if right - row_start.x > available && edge.column > row_start.column {
            let entering_box = boxes
                .binary_search_by_key(&edge.column, |item| item.edges.display.start)
                .is_ok();
            let follows_oversized = !boxes.is_empty() && edge.x - row_start.x > available;
            row_start = word_edge
                .take()
                .filter(|word| !entering_box && !follows_oversized && right - word.x <= width)
                .unwrap_or(edge);
            edges.push(row_start);
        }
    }
    edges
}

pub(crate) fn role(theme: &EditorTheme, face: Face) -> &FontRole {
    match face {
        Face::Body => &theme.fonts.body,
        Face::Heading(level) => heading::font(theme, level),
        Face::Quote => &theme.fonts.quote,
        Face::Code => &theme.fonts.code,
        Face::Ordered => &theme.fonts.ordered_list_number,
        Face::Unordered => &theme.fonts.unordered_marker,
    }
}
