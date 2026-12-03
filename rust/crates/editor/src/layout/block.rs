use std::ops::Range;

use gpui::{App, Bounds, Hsla, ImageId, Pixels, Point, Window, point, px};

use crate::{
    EditorTheme, TagColourProvider,
    display_map::DisplayMap,
    document::Document,
    elements::table::GridRow,
    elements::{
        self, BlockMetrics, DecorationGeometry, MetricsInput, RowAnchors,
        chip::{self, Chip},
        code_block::CodeBand,
        image::{CanvasRow, ImageRow},
    },
    presentation::Presentation,
    preview::{BlockDecoration, Link},
    shaped::{BlockShaper, RowEdge, ShapedBlock, baseline},
};

use super::geometry::{GlyphPositions, Rows, SourceGeometry, SourceLine};

pub(crate) struct TextBlock {
    pub text: Option<ShapedBlock>,
    pub replacement: Option<Replacement>,
    pub has_underline: bool,
    pub(super) geometry: SourceGeometry,
    #[cfg(test)]
    pub(super) shape_count: usize,
    pub(super) code_band: Option<CodeBand>,
    pub(super) raw: bool,
    pub(super) links_meta: Vec<Link>,
    pub(super) chips: Vec<Placed<(Hsla, Pixels)>>,
    pub(super) links: Vec<Placed<usize>>,
    pub(super) marker: Option<DecorationGeometry>,
}

pub(crate) enum Replacement {
    Grid(GridRow),
    TableDelimiter,
    FencePadding { height: Pixels, indent: Pixels },
    Image(ImageRow),
    GeneratedImage(ImageRow),
    Canvas(CanvasRow),
}

pub(super) fn replacement_for(
    document: &Document,
    index: usize,
    raw: bool,
    width: Pixels,
    shaper: &BlockShaper<'_>,
    style: &super::LayoutStyle<'_>,
) -> Option<Replacement> {
    if raw {
        None
    } else if let Some((table, row)) = document.table_row(index) {
        Some(
            GridRow::shape(table, row, shaper, style.tag_colours)
                .map_or(Replacement::TableDelimiter, Replacement::Grid),
        )
    } else if let Some(generated) = document.generated(index)
        && let Some(replacement) = elements::generated_display(generated, width, style)
    {
        Some(replacement)
    } else {
        document
            .image(index)
            .and_then(|reference| style.images.ready(reference))
            .map(|image| Replacement::Image(ImageRow::new(image.clone(), shaper.theme.image)))
    }
}

impl Replacement {
    fn height(&self, theme: &EditorTheme) -> Pixels {
        match self {
            Self::Grid(_) => theme.table.row_height,
            Self::TableDelimiter => theme.table.delimiter_height,
            Self::FencePadding { height, .. } => *height,
            Self::Image(image) | Self::GeneratedImage(image) => image.height(),
            Self::Canvas(canvas) => canvas.height(),
        }
    }
}

pub(super) struct Placed<T> {
    pub(super) value: T,
    pub(super) bounds: Bounds<Pixels>,
}

pub(super) fn visible_placements<T>(items: &[Placed<T>], y: Range<Pixels>) -> &[Placed<T>] {
    let start = items.partition_point(|item| item.bounds.bottom() <= y.start);
    let end = items.partition_point(|item| item.bounds.top() < y.end);
    &items[start.min(end)..end]
}

impl TextBlock {
    pub(super) fn replace(
        replacement: Replacement,
        source: &SourceLine<'_>,
        theme: &EditorTheme,
    ) -> Self {
        let height = replacement.height(theme);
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
            has_underline: false,
            geometry: SourceGeometry {
                height,
                row_height: height,
                before: px(0.),
                indent,
                first_indent: px(0.),
                map,
                rows,
                expanded: Default::default(),
            },
            #[cfg(test)]
            shape_count: 0,
            code_band: None,
            raw: false,
            links_meta: Vec::new(),
            links: Vec::new(),
            chips: Vec::new(),
            marker: None,
        }
    }

    pub(super) fn shape(
        source: SourceLine<'_>,
        width: Pixels,
        mut presentation: Presentation,
        raw: bool,
        shaper: &BlockShaper<'_>,
        tag_colours: Option<&TagColourProvider>,
    ) -> Self {
        let code_band = presentation.code_band;
        let decoration = presentation.preview.decoration;
        let metrics = elements::block_metrics(
            &MetricsInput {
                face: presentation.base,
                code_band,
                decoration,
                raw,
            },
            shaper,
        );
        let before = metrics.before;
        let after = metrics.after;
        let indent = metrics.indent;
        if metrics.fence_padding {
            let mut block = Self::replace(
                Replacement::FencePadding {
                    height: before + after,
                    indent,
                },
                &source,
                shaper.theme,
            );
            block.code_band = code_band;
            return block;
        }
        let (text, geometry) =
            Self::shape_rows(&source, width, &mut presentation, shaper, &metrics);
        let mut block = Self {
            text,
            replacement: None,
            has_underline: presentation.runs.iter().any(|run| run.style.underline),
            geometry,
            #[cfg(test)]
            shape_count: 0,
            code_band,
            raw,
            links_meta: presentation.preview.links,
            chips: Vec::new(),
            links: Vec::new(),
            marker: None,
        };
        block.cache_chips(
            source.clone(),
            &presentation.preview.chips,
            shaper,
            tag_colours,
        );
        block.cache_links(source);
        block.marker = elements::decoration_geometry(
            decoration,
            block.row_anchors(decoration),
            shaper,
            metrics.task_reserve,
            presentation.base,
        );
        block
    }

    fn shape_rows(
        source: &SourceLine<'_>,
        width: Pixels,
        presentation: &mut Presentation,
        shaper: &BlockShaper<'_>,
        metrics: &BlockMetrics,
    ) -> (Option<ShapedBlock>, SourceGeometry) {
        let BlockMetrics {
            before,
            after,
            indent,
            first_indent,
            ..
        } = *metrics;
        if let Some(row_height) = metrics.row_height {
            (
                None,
                SourceGeometry {
                    height: before + row_height + after,
                    row_height,
                    before,
                    indent,
                    first_indent,
                    map: std::mem::take(&mut presentation.preview.map),
                    rows: Rows::Replacement,
                    expanded: Default::default(),
                },
            )
        } else {
            presentation.column_stop = metrics.source_column_stop.map(|mut stop| {
                stop.column = presentation.preview.map.to_display(stop.column);
                stop
            });
            let (text, wraps, row_height) = shaper.shape(
                source.buffer,
                source.range.start,
                (width - indent - metrics.wrap_inset).max(px(1.)),
                presentation,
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
            let expanded = text.row_metrics();
            let height = expanded
                .last()
                .map_or(row_height * (edges.len() - 1), |row| row.top + row.height);
            let geometry = SourceGeometry {
                height: before + height + after,
                row_height,
                before,
                indent,
                first_indent,
                map: std::mem::take(&mut presentation.preview.map),
                rows: Rows::Text {
                    edges,
                    glyphs: GlyphPositions::new(layout),
                    boxes: text.boxes().cloned().collect(),
                },
                expanded,
            };
            (Some(text), geometry)
        }
    }

    fn row_anchors(&self, decoration: BlockDecoration) -> Option<RowAnchors> {
        self.text.as_ref().map(|text| {
            let geometry = &self.geometry;
            RowAnchors {
                first_baseline: geometry.before
                    + geometry.expanded.first().map_or_else(
                        || baseline(geometry.row_height, text.layout()),
                        |row| row.baseline,
                    ),
                marker_x: elements::marker_anchor(decoration).map_or(px(0.), |anchor| {
                    geometry.x_for_column(0, geometry.map.to_display(anchor))
                }),
                row_count: geometry.row_count(),
                row_height: geometry
                    .expanded
                    .first()
                    .map_or(geometry.row_height, |row| row.height),
            }
        })
    }

    fn cache_chips(
        &mut self,
        source: SourceLine<'_>,
        chips: &[Chip],
        shaper: &BlockShaper<'_>,
        tag_colours: Option<&TagColourProvider>,
    ) {
        let start = source.range.start;
        self.chips = chips
            .iter()
            .flat_map(|chip| {
                let (appearance, color) =
                    chip.kind
                        .appearance(shaper.theme, shaper.palette, tag_colours);
                self.geometry
                    .fragments(
                        source.clone(),
                        start + chip.range.start..start + chip.range.end,
                        false,
                    )
                    .map(move |rect| Placed {
                        value: (color, appearance.corner_radius.max(px(0.))),
                        bounds: chip::prose_bounds(rect, shaper.theme.line_spacing, appearance),
                    })
            })
            .collect();
        self.chips.sort_by_key(|item| item.bounds.top());
    }

    fn cache_links(&mut self, source: SourceLine<'_>) {
        let start = source.range.start;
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

    pub fn paint_boxes(
        &self,
        origin: Point<Pixels>,
        window: &mut Window,
        failed: &mut Vec<ImageId>,
    ) {
        if let Some(text) = &self.text {
            let geometry = &self.geometry;
            text.paint_boxes(
                origin + point(geometry.indent, geometry.before),
                geometry.first_indent,
                window,
                failed,
            );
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
