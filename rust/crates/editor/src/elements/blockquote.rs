use super::{BlockMetrics, DecorationGeometry, RowAnchors, list};
use crate::EditorPalette;
use crate::shaped::BlockShaper;
use gpui::{Bounds, Corners, Pixels, point, px, size};
use gpui::{Hsla, Window, fill};

use crate::preview::{BlockDecoration, LineCx, PreviewParts};
use std::ops::Range;

use crate::presentation::{Face, Ink, Style};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuoteAppearance {
    pub bar_width: Pixels,
    pub bar_radius: Pixels,
    pub bar_opacity: f32,
}

impl Default for QuoteAppearance {
    fn default() -> Self {
        Self {
            bar_width: px(3.),
            bar_radius: px(1.5),
            bar_opacity: 0.5,
        }
    }
}

pub(super) fn line_style() -> Style {
    Style {
        ink: Ink::Muted,
        ..Style::with_face(Face::Quote)
    }
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn line_preview(marker: &Range<usize>, cx: &LineCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.local(marker));
    parts.decoration = BlockDecoration::Quote;
}

pub(super) fn geometry(anchors: RowAnchors, shaper: &BlockShaper<'_>) -> DecorationGeometry {
    let dash_half = list::dash_metrics(shaper).0;
    let role = &shaper.theme.fonts.quote;
    let font = shaper.text_system.resolve_font(&role.font);
    let appearance = shaper.theme.quote;
    let radius = appearance.bar_radius;
    let y1 = anchors.first_baseline - shaper.text_system.cap_height(font, role.size) - radius;
    let y2 = anchors.first_baseline
        + anchors.row_height * (anchors.row_count - 1)
        + shaper.text_system.descent(font, role.size).abs()
        + radius;
    let bounds = Bounds::new(
        point((dash_half - radius).max(px(0.)), y1),
        size(appearance.bar_width, y2 - y1),
    );
    DecorationGeometry::Quote(bounds, radius.into())
}

pub(super) fn place<G>(
    mut bounds: Bounds<Pixels>,
    mut corners: Corners<Pixels>,
    top: Pixels,
    height: Pixels,
    joins: (bool, bool),
) -> DecorationGeometry<G> {
    if joins.0 {
        bounds.size.height += bounds.origin.y;
        bounds.origin.y = px(0.);
        corners.top_left = px(0.);
        corners.top_right = px(0.);
    }
    if joins.1 {
        bounds.size.height = height - bounds.origin.y;
        corners.bottom_left = px(0.);
        corners.bottom_right = px(0.);
    }
    bounds.origin.y += top;
    DecorationGeometry::Quote(bounds, corners)
}

pub(super) fn paint(
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    palette: &EditorPalette,
    appearance: QuoteAppearance,
    window: &mut Window,
) {
    let mut quad = fill(
        bounds,
        Hsla {
            a: appearance.bar_opacity,
            ..palette.muted
        },
    );
    quad.corner_radii = corners;
    window.paint_quad(quad);
}

pub(super) fn block_metrics(metrics: &mut BlockMetrics, shaper: &BlockShaper<'_>) {
    metrics.indent = list::dash_metrics(shaper).1;
}
