use std::ops::Range;

use gpui::{App, Bounds, Hsla, Pixels, Point, Window, point, px};

use crate::{
    EditorTheme, TagColourProvider,
    display_map::DisplayMap,
    elements::table::GridRow,
    elements::{
        self, DecorationGeometry, MetricsInput, RowAnchors, chip, code_block::CodeBand,
        image::ImageRow, tag,
    },
    presentation::Presentation,
    preview::Link,
    shaped::{BlockShaper, RowEdge, ShapedBlock, baseline},
};

use super::geometry::{GlyphPositions, Rows, SourceGeometry, SourceLine};

pub(crate) struct TextBlock {
    pub text: Option<ShapedBlock>,
    pub replacement: Option<Replacement>,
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
}

impl Replacement {
    fn height(&self, theme: &EditorTheme) -> Pixels {
        match self {
            Self::Grid(_) => theme.table.row_height,
            Self::TableDelimiter => theme.table.delimiter_height,
            Self::FencePadding { height, .. } => *height,
            Self::Image(image) => image.height(),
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
        let first_indent = metrics.first_indent;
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
        let (text, geometry) = if let Some(row_height) = metrics.row_height {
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
            presentation.column_stop = metrics.source_column_stop.map(|mut stop| {
                stop.column = presentation.preview.map.to_display(stop.column);
                stop
            });
            let (text, wraps, row_height) = shaper.shape(
                source.buffer,
                source.range.start,
                (width - indent - metrics.wrap_inset).max(px(1.)),
                &presentation,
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
            links_meta: presentation.preview.links,
            chips: Vec::new(),
            links: Vec::new(),
            marker: None,
        };
        block.cache_decorations(source, &presentation.preview.chips, shaper, tag_colours);
        let anchors = block.text.as_ref().map(|text| {
            let geometry = &block.geometry;
            RowAnchors {
                first_baseline: geometry.before + baseline(geometry.row_height, text.layout()),
                marker_x: elements::marker_anchor(decoration).map_or(px(0.), |anchor| {
                    geometry.x_for_column(0, geometry.map.to_display(anchor))
                }),
                row_count: geometry.row_count(),
                row_height: geometry.row_height,
            }
        });
        block.marker =
            elements::decoration_geometry(decoration, anchors, shaper, metrics.task_reserve);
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
                let (appearance, color) = match chip.tag.as_deref() {
                    Some(name) => {
                        let appearance = shaper.theme.tag_chip;
                        let color = tag::chip_colour(
                            tag_colours.map(|provider| provider(name)),
                            shaper.palette.primary,
                            appearance.opacity,
                        );
                        (appearance.geometry, color)
                    }
                    None => (
                        shaper.theme.inline_code_chip,
                        shaper.palette.code_background,
                    ),
                };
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
                            bounds: chip::bounds(
                                rect.origin,
                                px(0.),
                                rect.size.width,
                                rect.size.height,
                                height,
                                appearance,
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
