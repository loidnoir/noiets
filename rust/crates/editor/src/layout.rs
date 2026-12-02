use std::{ops::Range, sync::Arc};

use editor_core::{Buffer, EditorCore, Selection};
use gpui::{
    App, Bounds, Corners, Hsla, LineLayout, Pixels, Point, TextSystem, Window, WindowTextSystem,
    point, px, size,
};

use crate::{
    EditorPalette, EditorTheme, TagColourProvider,
    images::{ImageRow, Images},
    preview::{BlockDecoration, DisplayMap, Link, PreviewOptions},
    shaped::{BlockShaper, RowEdge, ShapedBlock, baseline},
    style::{CodeBand, Document, Face, Presentation},
    table::{self, GridRow},
};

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

#[derive(Clone, Copy)]
pub(crate) enum DecorationGeometry {
    Rule(Bounds<Pixels>),
    Marker {
        bounds: Bounds<Pixels>,
        radius: Pixels,
        task: Option<bool>,
    },
    Quote(Bounds<Pixels>, Corners<Pixels>),
}

fn symmetric_difference(a: Range<usize>, b: Range<usize>) -> [Range<usize>; 2] {
    let mut edges = [a.start, a.end, b.start, b.end];
    edges.sort_unstable();
    [edges[0]..edges[1], edges[2]..edges[3]]
}

const CODE_GAP: Pixels = px(8.);

struct VisualRow {
    block: usize,
    row: usize,
}

#[derive(Default)]
pub(crate) struct LayoutCache {
    width: Option<Pixels>,
    document: Document,
    scanned_version: Option<u64>,
    blocks: Vec<Option<TextBlock>>,
    dirty: Vec<usize>,
    tops: Vec<Pixels>,
    active: Range<usize>,
    pub freeze_active: bool,
    active_request: Option<(Selection, PreviewOptions, bool)>,
    #[cfg(test)]
    pub active_lookups: usize,
    #[cfg(test)]
    pub transition_candidates: usize,
    #[cfg(test)]
    pub(crate) top_writes: usize,
    #[cfg(test)]
    shape_count: usize,
}

pub(crate) struct TextBlock {
    pub text: Option<ShapedBlock>,
    pub replacement: Option<Replacement>,
    geometry: SourceGeometry,
    #[cfg(test)]
    shape_count: usize,
    code_band: Option<CodeBand>,
    raw: bool,
    decoration: BlockDecoration,
    links_meta: Vec<Link>,
    chips: Vec<Placed<(Hsla, Pixels)>>,
    links: Vec<Placed<usize>>,
    marker: Option<DecorationGeometry>,
}

pub(crate) enum Replacement {
    Grid(GridRow),
    TableDelimiter,
    FencePadding { height: Pixels, indent: Pixels },
    Image(ImageRow),
}

impl Replacement {
    fn height(&self) -> Pixels {
        match self {
            Self::Grid(_) => table::ROW_HEIGHT,
            Self::TableDelimiter => table::DELIMITER_HEIGHT,
            Self::FencePadding { height, .. } => *height,
            Self::Image(image) => image.height(),
        }
    }
}

struct SourceGeometry {
    height: Pixels,
    row_height: Pixels,
    before: Pixels,
    indent: Pixels,
    first_indent: Pixels,
    map: DisplayMap,
    rows: Rows,
}

enum Rows {
    Text {
        edges: Vec<RowEdge>,
        glyphs: GlyphPositions,
    },
    Replacement,
    Grid([RowEdge; 2]),
}

struct GlyphPositions {
    visual: Vec<RowEdge>,
    logical: Vec<(usize, usize)>,
}

impl GlyphPositions {
    fn new(layout: &LineLayout) -> Self {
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

struct Placed<T> {
    value: T,
    bounds: Bounds<Pixels>,
}

fn visible_placements<T>(items: &[Placed<T>], y: Range<Pixels>) -> &[Placed<T>] {
    let start = items.partition_point(|item| item.bounds.bottom() <= y.start);
    let end = items.partition_point(|item| item.bounds.top() < y.end);
    &items[start.min(end)..end]
}

pub(crate) struct LayoutStyle<'a> {
    pub theme: &'a EditorTheme,
    pub palette: EditorPalette,
    pub options: PreviewOptions,
    pub tag_colours: Option<&'a TagColourProvider>,
    pub images: &'a Images,
}

#[derive(Clone)]
struct SourceLine<'a> {
    buffer: &'a Buffer,
    range: Range<usize>,
}

impl<'a> SourceLine<'a> {
    fn new(buffer: &'a Buffer, index: usize) -> Self {
        Self {
            buffer,
            range: buffer.line_range(index),
        }
    }

    fn content_end(&self) -> usize {
        self.buffer.clip(self.range.end)
    }

    fn has_newline(&self) -> bool {
        self.range.end < self.buffer.len()
    }
}

impl TextBlock {
    fn replace(replacement: Replacement, source: &SourceLine<'_>) -> Self {
        let height = replacement.height();
        let indent = if let Replacement::FencePadding { indent, .. } = &replacement {
            *indent
        } else {
            px(0.)
        };
        let len = source.content_end() - source.range.start;
        let (map, rows) = if matches!(replacement, Replacement::Grid(_)) {
            (
                DisplayMap::default(),
                Rows::Grid([
                    RowEdge {
                        column: 0,
                        x: px(0.),
                    },
                    RowEdge {
                        column: len,
                        x: px(0.),
                    },
                ]),
            )
        } else {
            (DisplayMap::collapsed(len), Rows::Replacement)
        };
        Self {
            text: None,
            replacement: Some(replacement),
            geometry: SourceGeometry {
                height,
                row_height: height,
                before: px(0.),
                indent,
                first_indent: px(0.),
                map,
                rows,
            },
            #[cfg(test)]
            shape_count: 0,
            code_band: None,
            raw: false,
            decoration: BlockDecoration::None,
            links_meta: Vec::new(),
            links: Vec::new(),
            chips: Vec::new(),
            marker: None,
        }
    }

    fn shape(
        source: SourceLine<'_>,
        width: Pixels,
        presentation: Presentation,
        raw: bool,
        shaper: &BlockShaper<'_>,
        tag_colours: Option<&TagColourProvider>,
    ) -> Self {
        let theme = shaper.theme;
        let padding = theme.code_block.padding.max(px(0.));
        let code_band = presentation.code_band;
        let (before, after) = match presentation.base {
            Face::Heading(level) => {
                let heading = &theme.fonts.headings[level - 1];
                (heading.spacing_before, heading.spacing_after)
            }
            _ if let Some(band) = code_band => (
                if band.top { CODE_GAP + padding } else { px(0.) },
                if band.bottom { padding } else { px(0.) },
            ),
            _ => (px(0.), theme.paragraph_spacing),
        };
        if let Some(band) = code_band
            && !raw
            && band.fence
            && !band.label
        {
            let mut block = Self::replace(
                Replacement::FencePadding {
                    height: before + after,
                    indent: padding,
                },
                &source,
            );
            block.code_band = code_band;
            return block;
        }
        let decoration = presentation.preview.decoration;
        let list_inset = if matches!(
            decoration,
            BlockDecoration::Bullet(_)
                | BlockDecoration::Task(..)
                | BlockDecoration::Ordered(..)
                | BlockDecoration::Quote
        ) {
            shaper.list_inset()
        } else {
            px(0.)
        };
        let indent = if code_band.is_some() {
            padding
        } else if matches!(decoration, BlockDecoration::Quote) {
            list_inset
        } else {
            px(0.)
        };
        let task_reserve = if matches!(
            decoration,
            BlockDecoration::Task(..) | BlockDecoration::Ordered(_, Some(_))
        ) {
            shaper.task_reserve(list_inset)
        } else {
            px(0.)
        };
        let first_indent = match decoration {
            BlockDecoration::Bullet(_) => list_inset,
            BlockDecoration::Task(..) => task_reserve,
            _ => px(0.),
        };
        let (text, geometry) = if decoration == BlockDecoration::Rule {
            let row_height = px(24.);
            (
                None,
                SourceGeometry {
                    height: before + row_height + after,
                    row_height,
                    before,
                    indent,
                    first_indent,
                    map: presentation.preview.map,
                    rows: Rows::Replacement,
                },
            )
        } else {
            let (text, wraps, row_height) = shaper.shape(
                source.buffer,
                source.range.start,
                (width - indent - if code_band.is_some() { padding } else { px(0.) }).max(px(1.)),
                &presentation,
                list_inset,
                first_indent,
            );
            let layout = text.layout();
            let edges: Vec<_> = std::iter::once(RowEdge {
                column: 0,
                x: px(0.),
            })
            .chain(wraps)
            .chain([RowEdge {
                column: layout.len,
                x: layout.width,
            }])
            .collect();
            let geometry = SourceGeometry {
                height: before + row_height * (edges.len() - 1) + after,
                row_height,
                before,
                indent,
                first_indent,
                map: presentation.preview.map,
                rows: Rows::Text {
                    edges,
                    glyphs: GlyphPositions::new(layout),
                },
            };
            (Some(text), geometry)
        };
        let mut block = Self {
            text,
            replacement: None,
            geometry,
            #[cfg(test)]
            shape_count: 0,
            code_band,
            raw,
            decoration,
            links_meta: presentation.preview.links,
            chips: Vec::new(),
            links: Vec::new(),
            marker: None,
        };
        block.cache_decorations(source, &presentation.preview.chips, shaper, tag_colours);
        block.marker = block.local_marker(shaper, task_reserve);
        block
    }

    fn cache_decorations(
        &mut self,
        source: SourceLine<'_>,
        chips: &[crate::preview::Chip],
        shaper: &BlockShaper<'_>,
        tag_colours: Option<&TagColourProvider>,
    ) {
        let start = source.range.start;
        self.chips = chips
            .iter()
            .flat_map(|chip| {
                let appearance = if chip.tag.is_some() {
                    shaper.theme.tag_chip.geometry
                } else {
                    shaper.theme.inline_code_chip
                };
                let padding = appearance.horizontal_padding.max(px(0.));
                let color = chip
                    .tag
                    .as_deref()
                    .map_or(shaper.palette.code_background, |tag| {
                        let color =
                            tag_colours.map_or(shaper.palette.primary, |provider| provider(tag));
                        Hsla {
                            a: shaper.theme.tag_chip.opacity.clamp(0., 1.),
                            ..color
                        }
                    });
                self.geometry
                    .fragments(
                        source.clone(),
                        start + chip.range.start..start + chip.range.end,
                        false,
                    )
                    .map(move |rect| {
                        let height = (rect.size.height
                            - shaper.theme.line_spacing
                            - appearance.height_inset)
                            .clamp(px(1.), rect.size.height);
                        Placed {
                            value: (color, appearance.corner_radius.max(px(0.))),
                            bounds: Bounds::new(
                                point(
                                    rect.left() - padding,
                                    rect.top() + (rect.size.height - height) / 2.,
                                ),
                                size(rect.size.width.max(px(1.)) + padding * 2., height),
                            ),
                        }
                    })
            })
            .collect();
        self.chips.sort_by_key(|item| item.bounds.top());
        self.links = self
            .links_meta
            .iter()
            .enumerate()
            .flat_map(|(value, link)| {
                self.geometry
                    .fragments(
                        source.clone(),
                        start + link.range.start..start + link.range.end,
                        false,
                    )
                    .map(move |bounds| Placed { value, bounds })
            })
            .collect();
        self.links.sort_by_key(|item| item.bounds.top());
    }

    fn local_marker(
        &self,
        shaper: &BlockShaper<'_>,
        task_reserve: Pixels,
    ) -> Option<DecorationGeometry> {
        let metrics =
            |role: &crate::FontRole| (shaper.text_system.resolve_font(&role.font), role.size);
        let geometry = &self.geometry;
        let first_baseline =
            geometry.before + baseline(geometry.row_height, self.text.as_ref()?.layout());
        match self.decoration {
            BlockDecoration::Bullet(anchor)
            | BlockDecoration::Task(anchor, _)
            | BlockDecoration::Ordered(anchor, Some(_)) => {
                let (body, font_size) = metrics(&shaper.theme.fonts.body);
                let column = geometry.map.to_display(anchor);
                let radius = font_size * 0.2015;
                let x = geometry.x_for_column(0, column) + shaper.dash_half()
                    - if matches!(self.decoration, BlockDecoration::Ordered(..)) {
                        task_reserve
                    } else {
                        px(0.)
                    };
                let center = point(
                    x,
                    first_baseline - shaper.text_system.x_height(body, font_size) / 2.,
                );
                let bounds = Bounds::new(
                    center - point(radius, radius),
                    size(radius * 2., radius * 2.),
                );
                let task = match self.decoration {
                    BlockDecoration::Task(_, checked)
                    | BlockDecoration::Ordered(_, Some(checked)) => Some(checked),
                    _ => None,
                };
                Some(DecorationGeometry::Marker {
                    bounds,
                    radius,
                    task,
                })
            }
            BlockDecoration::Quote => {
                let (font, font_size) = metrics(&shaper.theme.fonts.quote);
                let radius = px(1.5);
                let y1 = first_baseline - shaper.text_system.cap_height(font, font_size) - radius;
                let y2 = first_baseline
                    + geometry.row_height * (geometry.row_count() - 1)
                    + shaper.text_system.descent(font, font_size).abs()
                    + radius;
                let bounds = Bounds::new(
                    point((shaper.dash_half() - radius).max(px(0.)), y1),
                    size(px(3.), y2 - y1),
                );
                Some(DecorationGeometry::Quote(bounds, radius.into()))
            }
            _ => None,
        }
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        background: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(text) = &self.text {
            let geometry = &self.geometry;
            text.paint(
                origin + point(geometry.indent, geometry.before),
                geometry.row_height,
                geometry.first_indent,
                background,
                window,
                cx,
            );
        }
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

    fn row_count(&self) -> usize {
        self.edges().len() - 1
    }

    fn row_at_y(&self, y: Pixels) -> usize {
        (((y - self.before) / self.row_height) as usize).min(self.row_count() - 1)
    }

    fn row_indent(&self, row: usize) -> Pixels {
        self.indent + if row == 0 { self.first_indent } else { px(0.) }
    }

    fn row_bounds(&self, row: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(self.row_indent(row), self.before + self.row_height * row),
            size(
                (self.edges()[row + 1].x - self.edges()[row].x).max(px(0.)),
                self.row_height,
            ),
        )
    }

    fn x_for_column(&self, row: usize, column: usize) -> Pixels {
        let left = self.edges()[row];
        let right = self.edges()[row + 1];
        let x = if column == left.column {
            left.x
        } else if column == right.column {
            right.x
        } else {
            match &self.rows {
                Rows::Text { glyphs, .. } => glyphs.x_at(column, self.end().x),
                Rows::Replacement | Rows::Grid(_) => px(0.),
            }
        };
        x - left.x
    }

    fn caret_bounds(&self, source: &SourceLine<'_>, row: usize, offset: usize) -> Bounds<Pixels> {
        let mut bounds = self.row_bounds(row);
        bounds.origin.x += self.x_for_column(row, self.display_column(source, offset));
        bounds.size.width = px(1.5);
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
        let left = self.row_edge(source, row, false);
        let right = self.row_edge(source, row, true);
        if x <= px(0.) || self.edges()[row].column == self.edges()[row + 1].column {
            return left;
        }
        if nearest && x >= self.row_bounds(row).size.width {
            return right;
        }
        let buffer = source.buffer;
        let absolute_x = x + self.edges()[row].x;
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

    fn fragments<'a>(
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
                    bounds.size.width += bounds.size.height / 3.;
                }
                Some(bounds)
            })
    }
}

impl LayoutCache {
    pub fn invalidate(&mut self) {
        self.width = None;
    }

    pub fn invalidate_all_blocks(&mut self) {
        self.dirty.clear();
        self.dirty.extend(0..self.blocks.len());
    }

    pub fn invalidate_block(&mut self, index: usize) {
        self.dirty.push(index);
    }

    pub fn width_changed(&self, width: Pixels) -> bool {
        self.width != Some(width)
    }

    pub fn can_anchor_images(
        &self,
        core: &EditorCore,
        options: PreviewOptions,
        width: Pixels,
    ) -> bool {
        self.scanned_version == Some(core.version())
            && self.active_request == Some((core.selection(), options, self.freeze_active))
            && !self.width_changed(width)
            && self.dirty.is_empty()
    }

    pub fn sync(
        &mut self,
        core: &mut EditorCore,
        width: Pixels,
        style: LayoutStyle<'_>,
        text_system: &Arc<TextSystem>,
    ) -> bool {
        let LayoutStyle {
            theme,
            palette,
            options,
            tag_colours,
            images,
        } = style;
        let request = (core.selection(), options, self.freeze_active);
        let version = core.version();
        let active_changed =
            self.active_request != Some(request) || self.scanned_version != Some(version);
        if !active_changed && !self.width_changed(width) && self.dirty.is_empty() {
            return false;
        }
        let edits = core.take_line_edits();
        let buffer = core.buffer();
        let structure_changed = if self.scanned_version != Some(version) {
            let changed = if self.scanned_version.replace(version).is_none() {
                self.document = Document::new(buffer.text());
                (0..buffer.line_count(), Vec::new())
            } else {
                self.document.update(buffer.text(), &edits)
            };
            debug_assert_eq!(self.document.line_count(), buffer.line_count());
            changed
        } else {
            (0..0, Vec::new())
        };
        let (structure_changed, table_changes) = structure_changed;
        self.active_request = Some(request);
        let active = if self.freeze_active || !active_changed {
            self.active.clone()
        } else {
            #[cfg(test)]
            {
                self.active_lookups += 1;
            }
            self.document
                .active_lines(core.selection().range(), options)
        };
        let previous_active = std::mem::replace(&mut self.active, active.clone());
        let line_count_changed = edits
            .iter()
            .any(|edit| edit.old_lines.len() != edit.new_lines.len());
        let mut first_changed_top = None;
        if self.width_changed(width) {
            self.width = Some(width);
            self.blocks.clear();
            self.blocks.resize_with(buffer.line_count(), || None);
            self.invalidate_all_blocks();
            first_changed_top = Some(0);
        } else {
            for edit in edits {
                if edit.old_lines.len() != edit.new_lines.len() {
                    let start = edit.old_lines.start;
                    first_changed_top =
                        Some(first_changed_top.map_or(start, |index: usize| index.min(start)));
                    self.dirty.retain_mut(|index| {
                        if *index >= edit.old_lines.end {
                            *index = *index - edit.old_lines.end + edit.new_lines.end;
                            true
                        } else {
                            *index < start
                        }
                    });
                    self.blocks
                        .splice(edit.old_lines, (0..edit.new_lines.len()).map(|_| None));
                }
                let end = edit.new_lines.end.saturating_add(1).min(self.blocks.len());
                self.dirty.extend(edit.new_lines.start..end);
            }
            if line_count_changed {
                self.dirty
                    .extend(self.blocks.iter().enumerate().filter_map(|(index, block)| {
                        block
                            .as_ref()
                            .filter(|block| block.raw != active.contains(&index))
                            .map(|_| index)
                    }));
            } else if active != previous_active {
                for range in symmetric_difference(previous_active, active.clone()) {
                    let candidates = self.document.preview_lines(range);
                    #[cfg(test)]
                    {
                        self.transition_candidates += candidates.len();
                    }
                    self.dirty.extend_from_slice(candidates);
                }
            }
            self.dirty.extend(
                table_changes
                    .into_iter()
                    .filter(|index| !active.contains(index)),
            );
            if !structure_changed.is_empty() {
                let edges = [
                    structure_changed.start.saturating_sub(1),
                    structure_changed.end,
                ];
                self.dirty.extend(structure_changed);
                for edge in edges {
                    if let Some(Some(block)) = self.blocks.get(edge)
                        && block.code_band != self.document.code_band(edge)
                    {
                        self.invalidate_block(edge);
                    }
                }
            }
        }
        if self.dirty.is_empty() {
            return true;
        }
        debug_assert_eq!(self.blocks.len(), buffer.line_count());
        self.dirty.sort_unstable();
        self.dirty.dedup();
        let shaper = BlockShaper {
            theme,
            palette,
            text_system: WindowTextSystem::new(text_system.clone()),
            dash: Default::default(),
        };
        for index in self.dirty.drain(..) {
            let slot = &mut self.blocks[index];
            let source = SourceLine::new(buffer, index);
            let raw = active.contains(&index);
            let replacement = if raw {
                None
            } else if let Some((table, row)) = self.document.table_row(index) {
                Some(
                    GridRow::shape(table, row, &shaper, tag_colours)
                        .map_or(Replacement::TableDelimiter, Replacement::Grid),
                )
            } else {
                self.document
                    .image(index)
                    .and_then(|reference| images.ready(reference))
                    .map(|image| Replacement::Image(ImageRow::new(image.clone())))
            };
            let block = if let Some(replacement) = replacement {
                TextBlock::replace(replacement, &source)
            } else {
                TextBlock::shape(
                    source,
                    width,
                    self.document.presentation(index, raw),
                    raw,
                    &shaper,
                    tag_colours,
                )
            };
            #[cfg(test)]
            let block = {
                self.shape_count += 1;
                TextBlock {
                    shape_count: self.shape_count,
                    ..block
                }
            };
            if slot
                .as_ref()
                .is_none_or(|old| old.geometry.height != block.geometry.height)
            {
                first_changed_top = Some(first_changed_top.map_or(index, |first| first.min(index)));
            }
            *slot = Some(block);
        }
        if let Some(index) = first_changed_top {
            self.rebuild_tops(index);
        }
        true
    }

    fn rebuild_tops(&mut self, index: usize) {
        self.tops.truncate(index + 1);
        let mut top = self.tops.last().copied().unwrap_or_default();
        if self.tops.is_empty() {
            self.tops.push(top);
        }
        for block in &self.blocks[index..] {
            top += block.as_ref().unwrap().geometry.height;
            self.tops.push(top);
        }
        #[cfg(test)]
        {
            self.top_writes += self.blocks.len() - index;
        }
    }

    #[cfg(test)]
    pub fn table_for_test(&self, index: usize) -> std::rc::Rc<table::Table> {
        self.document.table(index).unwrap().clone()
    }

    pub fn has_image_reference(&self, reference: &str) -> bool {
        !self.document.image_lines(reference).is_empty()
    }

    pub fn image_reference(&self, index: usize) -> Option<&str> {
        self.document.image(index)
    }

    pub fn image_open_reference(&self, index: usize) -> Option<&str> {
        self.document.open_image(index)
    }

    pub fn invalidate_images(&mut self) {
        for reference in self.document.image_references() {
            self.dirty.extend(self.document.image_lines(reference));
        }
    }

    pub fn image_loaded(&mut self, reference: &str) {
        self.dirty.extend(
            self.document
                .image_lines(reference)
                .iter()
                .copied()
                .filter(|&index| {
                    !self.active.contains(&index) && self.document.image(index) == Some(reference)
                }),
        );
    }

    pub fn image_at(&self, position: Point<Pixels>, double: bool) -> Option<&str> {
        if position.y < px(0.) || position.y >= self.height() {
            return None;
        }
        let row = self.row_at_y(position.y, None);
        let top = self.top(row.block);
        if position.y < top || position.y >= self.top(row.block + 1) {
            return None;
        }
        if double {
            return self
                .image_open_reference(row.block)
                .or_else(|| self.image_reference(row.block));
        }
        let at = position - point(px(0.), top);
        if let Some(Replacement::Image(image)) = &self.block(row.block).replacement
            && image.bounds.contains(&at)
        {
            return self.image_reference(row.block);
        }
        None
    }

    pub fn active_lines(&self) -> &Range<usize> {
        &self.active
    }

    pub fn height(&self) -> Pixels {
        self.tops.last().copied().unwrap_or_default()
    }

    pub fn block(&self, index: usize) -> &TextBlock {
        self.blocks[index].as_ref().unwrap()
    }

    pub fn top(&self, index: usize) -> Pixels {
        self.tops[index]
    }

    pub fn intersecting_blocks(&self, y: Range<Pixels>) -> Range<usize> {
        let start = self
            .tops
            .partition_point(|top| *top <= y.start)
            .saturating_sub(1);
        let end = self
            .tops
            .partition_point(|top| *top < y.end)
            .min(self.blocks.len());
        start.min(end)..end
    }

    fn row_at_y(&self, y: Pixels, visible: Option<Range<Pixels>>) -> VisualRow {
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
                block.geometry.visible_boundary(
                    &source,
                    block.geometry.display_column(&source, offset),
                    forward,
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

    pub fn links(
        &self,
        index: usize,
        y: Range<Pixels>,
    ) -> impl Iterator<Item = (&Link, Bounds<Pixels>)> {
        let top = self.top(index);
        let block = self.block(index);
        let grid = match &block.replacement {
            Some(Replacement::Grid(grid)) => Some(grid),
            _ => None,
        };
        visible_placements(&block.links, y.start - top..y.end - top)
            .iter()
            .map(|placed| (&block.links_meta[placed.value], placed.bounds))
            .chain(
                grid.into_iter()
                    .flat_map(GridRow::links)
                    .filter(move |(_, bounds)| {
                        bounds.bottom() > y.start - top && bounds.top() < y.end - top
                    }),
            )
            .map(move |(link, mut bounds)| {
                bounds.origin.y += top;
                (link, bounds)
            })
    }

    pub fn link_at(&self, position: Point<Pixels>) -> Option<(usize, &Link)> {
        if position.y < px(0.) || position.y >= self.height() {
            return None;
        }
        let index = self.row_at_y(position.y, None).block;
        self.links(index, position.y..px(position.y.as_f32().next_up()))
            .filter(|(_, rect)| rect.contains(&position))
            .last()
            .map(|(link, _)| (index, link))
    }

    pub fn chips(
        &self,
        index: usize,
        y: Range<Pixels>,
    ) -> impl Iterator<Item = ((Hsla, Pixels), Bounds<Pixels>)> {
        let top = self.top(index);
        visible_placements(&self.block(index).chips, y.start - top..y.end - top)
            .iter()
            .map(move |placed| {
                let mut bounds = placed.bounds;
                bounds.origin.y += top;
                (placed.value, bounds)
            })
    }

    pub fn block_decoration(&self, index: usize, width: Pixels) -> Option<DecorationGeometry> {
        let block = self.block(index);
        let top = self.top(index);
        if block.decoration == BlockDecoration::Rule {
            return Some(DecorationGeometry::Rule(Bounds::new(
                point(px(0.), top + px(12.)),
                size(width, px(1.)),
            )));
        }
        match block.marker? {
            DecorationGeometry::Marker {
                mut bounds,
                radius,
                task,
            } => {
                bounds.origin.y += top;
                Some(DecorationGeometry::Marker {
                    bounds,
                    radius,
                    task,
                })
            }
            DecorationGeometry::Quote(mut bounds, mut corners) => {
                let joins = |at: usize| {
                    self.blocks
                        .get(at)
                        .and_then(Option::as_ref)
                        .is_some_and(|block| block.decoration == BlockDecoration::Quote)
                };
                if index.checked_sub(1).is_some_and(joins) {
                    bounds.size.height += bounds.origin.y;
                    bounds.origin.y = px(0.);
                    corners.top_left = px(0.);
                    corners.top_right = px(0.);
                }
                if joins(index + 1) {
                    bounds.size.height = block.geometry.height - bounds.origin.y;
                    corners.bottom_left = px(0.);
                    corners.bottom_right = px(0.);
                }
                bounds.origin.y += top;
                Some(DecorationGeometry::Quote(bounds, corners))
            }
            rule => Some(rule),
        }
    }

    pub fn code_band(
        &self,
        index: usize,
        width: Pixels,
    ) -> Option<(Bounds<Pixels>, Corners<Pixels>)> {
        let CodeBand { top, bottom, .. } = self.block(index).code_band?;
        let gap = if top { CODE_GAP } else { px(0.) };
        let top_radius = if top { px(4.) } else { px(0.) };
        let bottom_radius = if bottom { px(4.) } else { px(0.) };
        Some((
            Bounds::new(
                point(px(0.), self.top(index) + gap),
                size(width, self.block(index).geometry.height - gap),
            ),
            Corners {
                top_left: top_radius,
                top_right: top_radius,
                bottom_left: bottom_radius,
                bottom_right: bottom_radius,
            },
        ))
    }

    #[cfg(test)]
    pub fn is_code(&self, index: usize) -> bool {
        self.document.code_band(index).is_some()
    }

    #[cfg(test)]
    pub fn shape_counts(&self) -> Vec<usize> {
        self.blocks
            .iter()
            .map(|block| block.as_ref().unwrap().shape_count)
            .collect()
    }

    #[cfg(test)]
    pub fn reshaped_since(&self, previous: &[usize]) -> Vec<usize> {
        let last = previous.iter().max().copied().unwrap_or_default();
        self.shape_counts()
            .into_iter()
            .enumerate()
            .filter_map(|(index, count)| (count > last).then_some(index))
            .collect()
    }

    #[cfg(test)]
    pub fn assert_matches(&self, buffer: &Buffer) {
        assert_eq!(self.blocks.len(), buffer.line_count());
        let mut y = px(0.);
        for index in 0..buffer.line_count() {
            let block = self.block(index);
            let display = block
                .geometry
                .map
                .visible_text(&buffer.slice(buffer.line_range(index)));
            if block.replacement.is_none() {
                assert_eq!(block.text.as_ref().map_or("", ShapedBlock::source), display);
            }
            assert_eq!(self.top(index), y);
            y += block.geometry.height;
        }
        assert_eq!(self.height(), y);
    }
}
