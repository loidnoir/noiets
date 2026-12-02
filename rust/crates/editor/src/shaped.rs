use std::{cell::OnceCell, sync::Arc};

use editor_core::Buffer;
use gpui::{
    App, LineLayout, Pixels, Point, ShapedLine, SharedString, StrikethroughStyle, TextAlign,
    TextRun, Window, WindowTextSystem, WrappedLine, point, px,
};

use crate::{
    EditorPalette, EditorTheme, FontRole,
    code::CodeKind,
    preview::{BlockDecoration, DisplayMap},
    style::{Face, Ink, Presentation},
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
}

struct Piece {
    row: usize,
    x: Pixels,
    line: ShapedLine,
}

struct SizeGroup {
    size: Pixels,
    end: usize,
    runs: Vec<TextRun>,
    minimum_width: Pixels,
    trailing_pad: Pixels,
}

pub(crate) struct BlockShaper<'a> {
    pub theme: &'a EditorTheme,
    pub palette: EditorPalette,
    pub text_system: WindowTextSystem,
    pub dash: OnceCell<(Pixels, Pixels)>,
}

impl BlockShaper<'_> {
    fn dash_metrics(&self) -> (Pixels, Pixels) {
        *self.dash.get_or_init(|| {
            let marker = &self.theme.fonts.unordered_marker;
            let font = self.text_system.resolve_font(&marker.font);
            let half = self.text_system.layout_width(font, marker.size, '-') / 2.;
            let dash = self.text_system.shape_line(
                "- ".into(),
                marker.size,
                &[TextRun {
                    len: 2,
                    font: marker.font.clone(),
                    ..Default::default()
                }],
                None,
            );
            (half, (dash.width + px(4.)) * 0.77)
        })
    }

    pub fn dash_half(&self) -> Pixels {
        self.dash_metrics().0
    }

    pub fn list_inset(&self) -> Pixels {
        self.dash_metrics().1
    }

    pub fn task_reserve(&self, inset: Pixels) -> Pixels {
        let body = &self.theme.fonts.body;
        let font = self.text_system.resolve_font(&body.font);
        (inset - self.text_system.layout_width(font, body.size, ' ')).max(px(0.))
    }

    pub fn shape(
        &self,
        buffer: &Buffer,
        start: usize,
        width: Pixels,
        presentation: &Presentation,
        list_inset: Pixels,
        first_inset: Pixels,
    ) -> (ShapedBlock, Vec<RowEdge>, Pixels) {
        let text: SharedString = presentation.text.clone().into();
        let (ordered_end, ordered_task) = match presentation.preview.decoration {
            BlockDecoration::Ordered(end, task) => (
                Some(presentation.preview.map.to_display(end)),
                task.is_some(),
            ),
            _ => (None, false),
        };
        let Self {
            theme,
            palette,
            text_system,
            ..
        } = self;
        let base = role(theme, presentation.base);
        let mut groups = Vec::<SizeGroup>::new();
        let mut offset = 0;
        for styled in &presentation.runs {
            let role = role(theme, styled.style.face);
            let mut font = role.font.clone();
            if styled.style.bold {
                font = font.bold();
            }
            if styled.style.italic {
                font = font.italic();
            }
            let color = match styled.style.ink {
                Ink::Text => palette.editor_text,
                Ink::Muted => palette.muted,
                Ink::Accent => palette.primary,
                Ink::Math => palette.inline_code,
                Ink::Syntax(kind) => match kind {
                    CodeKind::Keyword => palette.code_keyword,
                    CodeKind::Type => palette.code_type,
                    CodeKind::String => palette.code_string,
                    CodeKind::Comment => palette.code_comment,
                    CodeKind::Number => palette.code_number,
                },
            };
            let size = role.size.max(px(1.));
            if groups
                .last()
                .is_none_or(|group| group.size != size || ordered_end == Some(offset))
            {
                groups.push(SizeGroup {
                    size,
                    end: offset,
                    runs: Vec::new(),
                    minimum_width: px(0.),
                    trailing_pad: px(0.),
                });
            }
            let group = groups.last_mut().unwrap();
            group.runs.push(TextRun {
                len: styled.end - offset,
                font,
                color,
                background_color: styled
                    .style
                    .highlight
                    .then_some(palette.highlight_background),
                strikethrough: styled.style.strike.then_some(StrikethroughStyle {
                    color: None,
                    thickness: px(1.),
                }),
                ..Default::default()
            });
            offset = styled.end;
            group.end = offset;
            if ordered_end == Some(offset) {
                group.minimum_width = list_inset;
                if ordered_task {
                    group.trailing_pad = self.task_reserve(list_inset);
                }
            }
        }
        if let Some(group) = groups.last_mut()
            && group.end < text.len()
        {
            group.runs.last_mut().unwrap().len += text.len() - group.end;
            group.end = text.len();
        }
        let base_size = base.size.max(px(1.));
        let base_font = text_system.resolve_font(&base.font);
        let ascent = text_system.ascent(base_font, base_size);
        let descent = text_system.descent(base_font, base_size).abs();
        let (shaped, edges, ascent, descent) =
            if groups.len() <= 1 && ordered_end.is_none() && first_inset == px(0.) {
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
        (shaped, edges, row_height)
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
                let row_baseline = baseline(row_height, &mixed.geometry);
                for piece in &mixed.pieces {
                    let inset = if piece.row == 0 { first_inset } else { px(0.) };
                    let row = origin + point(piece.x + inset, row_height * piece.row);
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
                        let offset = row_baseline - baseline(row_height, &piece.line);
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
        groups: Vec<SizeGroup>,
        text_system: &WindowTextSystem,
        map: &DisplayMap,
    ) -> (Self, Vec<RowEdge>) {
        let mut geometry = LineLayout {
            len: text.len(),
            ..Default::default()
        };
        let mut offset = 0;
        let mut shaped_groups = Vec::with_capacity(groups.len());
        for group in groups {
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
            geometry.ascent = geometry.ascent.max(line.ascent);
            geometry.descent = geometry.descent.max(line.descent);
            shaped_groups.push((offset, group.end, x, line));
            offset = group.end;
        }
        let breaks = mixed_wraps(&geometry, buffer, start, &text, widths, map);
        let mut pieces = Vec::new();
        let mut row = 0;
        let mut row_x = px(0.);
        for (start, end, x, line) in shaped_groups {
            let mut cursor = line.cursor();
            let mut from = start;
            while let Some(edge) = breaks.get(row).filter(|edge| edge.column <= end) {
                if edge.column > from {
                    let x = x + cursor.x_offset() - row_x;
                    pieces.push(Piece {
                        row,
                        x,
                        line: cursor.take_until(edge.column - start),
                    });
                }
                from = edge.column;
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
                pieces.push(Piece { row, x, line });
            }
        }
        (
            Self {
                #[cfg(test)]
                text,
                geometry: Arc::new(geometry),
                pieces,
            },
            breaks,
        )
    }
}

fn mixed_wraps(
    layout: &LineLayout,
    buffer: &Buffer,
    start: usize,
    text: &str,
    (width, first_inset): (Pixels, Pixels),
    map: &DisplayMap,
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
    let mut clusters = glyphs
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
        .peekable();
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
            row_start = word_edge
                .take()
                .filter(|word| right - word.x <= width)
                .unwrap_or(edge);
            edges.push(row_start);
        }
    }
    edges
}

fn role(theme: &EditorTheme, face: Face) -> &FontRole {
    match face {
        Face::Body => &theme.fonts.body,
        Face::Heading(level) => &theme.fonts.headings[level - 1].font,
        Face::Quote => &theme.fonts.quote,
        Face::Code => &theme.fonts.code,
        Face::Ordered => &theme.fonts.ordered_list_number,
        Face::Unordered => &theme.fonts.unordered_marker,
    }
}
