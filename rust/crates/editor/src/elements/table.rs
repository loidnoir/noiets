use crate::presentation::{Face, Ink, Style};

use std::{cell::RefCell, ops::Range, sync::Arc};

use editor_core::Buffer;
use gpui::{
    App, Bounds, ContentMask, FontWeight, Pixels, Point, ShapedLine, TextAlign, TextRun, Window,
    fill, point, px, size,
};
use markdown::{Line, LineKind, TokenKind, inline_tokens};

use crate::{
    EditorPalette, FontRole, TagChipAppearance, TagColourProvider,
    preview::{LineCx, Link, TokenCx},
    shaped::BlockShaper,
};

use super::{chip, tag};

#[derive(Debug, Hash, PartialEq, Eq)]
pub(crate) struct Cell {
    pub text: String,
    pub range: Range<usize>,
}

#[derive(Debug, Hash, PartialEq, Eq)]
pub(crate) enum TableRow {
    Cells(Vec<Cell>),
    Delimiter,
}

impl TableRow {
    pub fn cells(text: &str) -> Self {
        let mut start = 0;
        let mut cells: Vec<_> = text
            .split('|')
            .map(|piece| {
                let trimmed = piece.trim_matches(whitespace);
                let left = piece.len() - piece.trim_start_matches(whitespace).len();
                let at = start + left;
                start += piece.len() + 1;
                Cell {
                    text: trimmed.to_owned(),
                    range: at..at + trimmed.len(),
                }
            })
            .collect();
        if cells.first().is_some_and(|cell| cell.text.is_empty()) {
            cells.remove(0);
        }
        if cells.last().is_some_and(|cell| cell.text.is_empty()) {
            cells.pop();
        }
        Self::Cells(cells)
    }
}

pub(crate) fn extract(text: &str, lines: &[Line], #[cfg(test)] parsed: &mut usize) -> Table {
    let rows = lines
        .iter()
        .map(|line| {
            if line.kind == LineKind::TableDelimiterRow {
                TableRow::Delimiter
            } else {
                #[cfg(test)]
                {
                    *parsed += 1;
                }
                TableRow::cells(&text[line.content_range.clone()])
            }
        })
        .collect();
    Table::new(rows)
}

pub(crate) fn whitespace(ch: char) -> bool {
    ch == '\t'
        || ch == ' '
        || matches!(
            ch,
            '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
        )
}

pub(crate) struct Table {
    pub rows: Vec<TableRow>,
    columns: RefCell<Option<MeasuredColumns>>,
    #[cfg(test)]
    pub measurements: std::cell::Cell<usize>,
}

struct MeasuredColumns {
    body: FontRole,
    header: FontRole,
    min_width: Pixels,
    padding: Pixels,
    columns: Columns,
}

#[derive(Clone)]
struct Columns {
    widths: Arc<[Pixels]>,
    total: Pixels,
}

impl Table {
    pub fn new(rows: Vec<TableRow>) -> Self {
        Self {
            rows,
            columns: RefCell::default(),
            #[cfg(test)]
            measurements: Default::default(),
        }
    }

    pub fn has_header(&self) -> bool {
        matches!(
            self.rows.as_slice(),
            [TableRow::Cells(_), TableRow::Delimiter, ..]
        )
    }

    fn columns(&self, shaper: &BlockShaper<'_>) -> Columns {
        let font = &shaper.theme.fonts.body;
        let appearance = shaper.theme.table;
        let default = TableAppearance::default();
        let legacy = appearance.size_delta == default.size_delta
            && appearance.header_weight == default.header_weight;
        let (body, header) = if legacy {
            (font.clone(), font.clone())
        } else {
            (
                appearance.cell_role(font, false),
                appearance.cell_role(font, self.has_header()),
            )
        };
        let mut cache = self.columns.borrow_mut();
        if let Some(measured) = &*cache
            && measured.body == body
            && measured.header == header
            && measured.min_width == appearance.min_column_width
            && measured.padding == appearance.column_padding
        {
            return measured.columns.clone();
        }
        let mut widths = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let TableRow::Cells(cells) = row else {
                continue;
            };
            widths.resize(widths.len().max(cells.len()), appearance.min_column_width);
            let font = if index == 0 { &header } else { &body };
            for (cell, width) in cells.iter().zip(&mut widths) {
                let measured =
                    gpui_line(shaper, &cell.text, font, shaper.palette.editor_text).width;
                *width = (*width).max(measured + appearance.column_padding);
            }
        }
        #[cfg(test)]
        self.measurements.set(self.measurements.get() + 1);
        let columns = Columns {
            total: widths.iter().sum::<Pixels>().max(MIN_GRID_WIDTH),
            widths: widths.into(),
        };
        *cache = Some(MeasuredColumns {
            body,
            header,
            min_width: appearance.min_column_width,
            padding: appearance.column_padding,
            columns: columns.clone(),
        });
        columns
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableAppearance {
    pub row_height: Pixels,
    pub delimiter_height: Pixels,
    pub min_column_width: Pixels,
    pub column_padding: Pixels,
    pub size_delta: Pixels,
    pub header_weight: FontWeight,
    pub body_text_opacity: f32,
    pub header_hairline_thickness: Pixels,
    pub body_hairline_thickness: Pixels,
    pub header_hairline_opacity: f32,
    pub body_hairline_opacity: f32,
}

impl Default for TableAppearance {
    fn default() -> Self {
        Self {
            row_height: px(30.),
            delimiter_height: px(4.),
            min_column_width: px(64.),
            column_padding: px(26.),
            size_delta: px(-1.),
            header_weight: FontWeight::SEMIBOLD,
            body_text_opacity: 0.92,
            header_hairline_thickness: px(1.5),
            body_hairline_thickness: px(1.),
            header_hairline_opacity: 0.55,
            body_hairline_opacity: 0.25,
        }
    }
}

impl TableAppearance {
    fn cell_role(self, body: &FontRole, header: bool) -> FontRole {
        let mut role = body.clone();
        role.size = (role.size + self.size_delta).max(px(1.));
        if header {
            role.font.weight = self.header_weight;
        }
        role
    }
}

const MIN_GRID_WIDTH: Pixels = px(120.);
const CELL_LEFT_INSET: Pixels = px(8.);
const CELL_WIDTH_DEDUCTION: Pixels = px(20.);
const CELL_HIT_GUTTER: Pixels = px(12.);
const GRID_LEFT: Pixels = px(2.);
const CELL_HEIGHT: Pixels = px(20.);
const CELL_CENTER_OFFSET: Pixels = px(1.);
const HAIRLINE_BOTTOM_INSET: Pixels = px(1.);

pub(crate) struct GridRow {
    cells: Vec<GridCell>,
    hairline: Bounds<Pixels>,
    hairline_ink: gpui::Hsla,
    chip_radius: Pixels,
}

struct GridCell {
    range: Range<usize>,
    rect: Bounds<Pixels>,
    line: ShapedLine,
    chips: Vec<CellChip>,
}

struct CellChip {
    bounds: Bounds<Pixels>,
    color: gpui::Hsla,
    link: Link,
    text_bounds: Bounds<Pixels>,
}

impl GridRow {
    pub fn shape(
        table: &Table,
        index: usize,
        shaper: &BlockShaper<'_>,
        provider: Option<&TagColourProvider>,
    ) -> Option<Self> {
        let TableRow::Cells(cells) = &table.rows[index] else {
            return None;
        };
        let header = index == 0 && table.has_header();
        let columns = table.columns(shaper);
        let table_appearance = shaper.theme.table;
        let role = table_appearance.cell_role(&shaper.theme.fonts.body, header);
        let palette = shaper.palette;
        let color = if header {
            palette.editor_text
        } else {
            gpui::Hsla {
                a: table_appearance.body_text_opacity,
                ..palette.editor_text
            }
        };
        let appearance = shaper.theme.tag_chip;
        let row_height = table_appearance.row_height;
        let cell_height = CELL_HEIGHT.min(row_height);
        let cell_top =
            ((row_height - cell_height) / 2. + CELL_CENTER_OFFSET).min(row_height - cell_height);
        let mut x = GRID_LEFT;
        let cells = cells
            .iter()
            .zip(columns.widths.iter())
            .map(|(cell, &width)| {
                let rect = Bounds::new(
                    point(x + CELL_LEFT_INSET, cell_top),
                    size(width - CELL_WIDTH_DEDUCTION, cell_height),
                );
                x += width;
                let line = cell_line(shaper, &cell.text, &role, color, rect.size.width);
                let chips = cell_chips(cell, &line, rect, palette, appearance, provider);
                GridCell {
                    range: cell.range.clone(),
                    rect,
                    line,
                    chips,
                }
            })
            .collect();
        Some(Self {
            cells,
            hairline: Bounds::new(
                point(GRID_LEFT, (row_height - HAIRLINE_BOTTOM_INSET).max(px(0.))),
                size(
                    columns.total,
                    if header {
                        table_appearance.header_hairline_thickness
                    } else {
                        table_appearance.body_hairline_thickness
                    },
                ),
            ),
            hairline_ink: gpui::Hsla {
                a: if header {
                    table_appearance.header_hairline_opacity
                } else {
                    table_appearance.body_hairline_opacity
                },
                ..palette.muted
            },
            chip_radius: appearance.geometry.corner_radius.max(px(0.)),
        })
    }

    pub fn nearest_offset(&self, buffer: &Buffer, start: usize, x: Pixels, nearest: bool) -> usize {
        let index = self
            .cells
            .partition_point(|cell| cell.rect.right() + CELL_HIT_GUTTER <= x);
        let Some(cell) = self.cells.get(index).or_else(|| self.cells.last()) else {
            return start;
        };
        let start = start + cell.range.start;
        let end = buffer.clip(start + cell.line.len());
        let x = (x - cell.rect.left()).min(cell.rect.size.width);
        let Some(column) = cell.line.index_for_x(x) else {
            return if nearest || end == start {
                end
            } else {
                buffer.prev_grapheme_boundary(end)
            };
        };
        let leading = buffer.clip(start + column).min(end);
        if !nearest || leading == end {
            return leading;
        }
        let trailing = buffer.next_grapheme_boundary(leading).min(end);
        let left = cell.line.x_for_index(leading.saturating_sub(start));
        let right = cell
            .line
            .x_for_index(trailing.saturating_sub(start))
            .min(cell.rect.size.width);
        if x - left > right - x {
            trailing
        } else {
            leading
        }
    }

    pub fn fragments(&self, range: Range<usize>) -> impl Iterator<Item = Bounds<Pixels>> {
        self.cells.iter().filter_map(move |cell| {
            let start = range.start.max(cell.range.start);
            let end = range.end.min(cell.range.start + cell.line.len());
            if start >= end {
                return None;
            }
            let x = |at| {
                cell.line
                    .x_for_index(at - cell.range.start)
                    .min(cell.rect.size.width)
            };
            let (left, right) = (x(start), x(end));
            (left < right).then(|| {
                Bounds::new(
                    cell.rect.origin + point(left, px(0.)),
                    size(right - left, cell.rect.size.height),
                )
            })
        })
    }

    pub fn x_for_column(&self, column: usize) -> Pixels {
        self.cells
            .iter()
            .min_by_key(|cell| {
                cell.range
                    .start
                    .saturating_sub(column)
                    .max(column.saturating_sub(cell.range.end))
            })
            .map_or(px(0.), |cell| {
                cell.rect.left()
                    + cell
                        .line
                        .x_for_index(column.saturating_sub(cell.range.start))
                        .min(cell.rect.size.width)
            })
    }

    pub fn links(&self) -> impl Iterator<Item = (&Link, Bounds<Pixels>)> {
        self.cells
            .iter()
            .flat_map(|cell| cell.chips.iter().map(|chip| (&chip.link, chip.text_bounds)))
    }

    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        for cell in &self.cells {
            let mut rect = cell.rect;
            rect.origin += origin;
            for chip in &cell.chips {
                chip::paint(chip.bounds, origin, chip.color, self.chip_radius, window);
            }
            window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
                let height = cell.line.ascent + cell.line.descent;
                let _ = cell
                    .line
                    .paint(rect.origin, height, TextAlign::Left, None, window, cx);
            });
        }
        let mut rule = self.hairline;
        rule.origin += origin;
        window.paint_quad(fill(rule, self.hairline_ink));
    }
}

fn cell_chips(
    cell: &Cell,
    line: &ShapedLine,
    rect: Bounds<Pixels>,
    palette: EditorPalette,
    appearance: TagChipAppearance,
    provider: Option<&TagColourProvider>,
) -> Vec<CellChip> {
    let tokens = inline_tokens(&cell.text, 0..cell.text.len());
    let source = LineCx {
        text: &cell.text,
        start: 0,
    };
    tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| token.kind == TokenKind::TagName)
        .filter_map(|(index, _)| {
            let cx = TokenCx {
                line: &source,
                tokens: &tokens,
                index,
            };
            let tag = tag::span(&cx);
            let start = tag.range.start;
            if start >= line.len() {
                return None;
            }
            let left = line.x_for_index(start);
            let width = line
                .x_for_index(tag.range.end.min(line.len()))
                .min(rect.size.width)
                - left;
            if width <= px(0.) {
                return None;
            }
            let row = (line.ascent + line.descent).ceil().max(px(1.));
            let bounds = chip::table_bounds(rect.origin, left, width, row, appearance.geometry);
            Some(CellChip {
                bounds,
                color: tag.chip_colour(palette, appearance, provider),
                link: tag.link(cell.range.start),
                text_bounds: Bounds::new(
                    rect.origin + point(left, px(0.)),
                    size(width, row.min(rect.size.height)),
                ),
            })
        })
        .collect()
}

fn cell_line(
    shaper: &BlockShaper<'_>,
    text: &str,
    role: &FontRole,
    color: gpui::Hsla,
    width: Pixels,
) -> ShapedLine {
    let line = gpui_line(shaper, text, role, color);
    if line.width <= width {
        return line;
    }
    let wrapped = shaper
        .text_system
        .shape_text(
            text.to_owned().into(),
            role.size,
            &[cell_run(text, role, color)],
            Some(width),
            None,
        )
        .expect("could not shape table cell")
        .remove(0);
    if let Some(split) = wrapped.wrap_boundaries().first() {
        let end = wrapped.runs()[split.run_ix].glyphs[split.glyph_ix].index;
        line.split_at(end).0
    } else {
        line
    }
}

fn cell_run(text: &str, role: &FontRole, color: gpui::Hsla) -> TextRun {
    TextRun {
        len: text.len(),
        font: role.font.clone(),
        color,
        ..Default::default()
    }
}

fn gpui_line(
    shaper: &BlockShaper<'_>,
    text: &str,
    role: &FontRole,
    color: gpui::Hsla,
) -> ShapedLine {
    shaper.text_system.shape_line(
        text.to_owned().into(),
        role.size,
        &[cell_run(text, role, color)],
        None,
    )
}

pub(super) fn line_style() -> Style {
    Style::with_face(Face::Code)
}

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    #[test]
    fn table_uses_swift_cell_and_header_rules() {
        let doc = Document::new(" | **猫** | a\\|b | `x|y` |  \n|---|---|\n| one |\n| two || three | four |\n\n| no header |\n| second |\n\n|---|\n| body |\n|---|".into());
        let table = doc.table(0).unwrap();
        assert!(table.has_header());
        let TableRow::Cells(cells) = &table.rows[0] else {
            panic!("missing header")
        };
        assert_eq!(
            cells
                .iter()
                .map(|cell| cell.text.as_str())
                .collect::<Vec<_>>(),
            ["**猫**", "a\\", "b", "`x", "y`"]
        );
        assert_eq!(cells[0].range, 3..10);
        assert!(matches!(table.rows[1], TableRow::Delimiter));
        assert!(matches!(&table.rows[2], TableRow::Cells(cells) if cells.len() == 1));
        assert!(
            matches!(&table.rows[3], TableRow::Cells(cells) if cells.len() == 4 && cells[1].text.is_empty())
        );
        assert!(!doc.table(5).unwrap().has_header());
        assert!(!doc.table(8).unwrap().has_header());
    }
}
