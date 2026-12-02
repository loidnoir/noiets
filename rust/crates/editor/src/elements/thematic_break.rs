use super::{BlockMetrics, DecorationGeometry};
use crate::EditorPalette;
use gpui::{Bounds, Pixels, point, px, size};
use gpui::{Hsla, Window, fill};

use crate::preview::{BlockDecoration, PreviewParts};

use crate::presentation::{Ink, Style};

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn line_preview(len: usize, parts: &mut PreviewParts) {
    parts.hidden.push(0..len);
    parts.decoration = BlockDecoration::Rule;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleAppearance {
    pub row_height: Pixels,
    pub thickness: Pixels,
    pub opacity: f32,
}

impl Default for RuleAppearance {
    fn default() -> Self {
        Self {
            row_height: px(24.),
            thickness: px(1.),
            opacity: 0.35,
        }
    }
}

pub(super) fn geometry(appearance: RuleAppearance) -> DecorationGeometry {
    DecorationGeometry::Rule(Bounds::new(
        point(px(0.), appearance.row_height / 2.),
        size(px(0.), appearance.thickness),
    ))
}

pub(super) fn place<G>(
    mut bounds: Bounds<Pixels>,
    top: Pixels,
    width: Pixels,
) -> DecorationGeometry<G> {
    bounds.origin.y += top;
    bounds.size.width = width;
    DecorationGeometry::Rule(bounds)
}

pub(super) fn paint(
    bounds: Bounds<Pixels>,
    palette: &EditorPalette,
    appearance: RuleAppearance,
    window: &mut Window,
) {
    window.paint_quad(fill(
        bounds,
        Hsla {
            a: appearance.opacity,
            ..palette.muted
        },
    ));
}

pub(super) fn block_metrics(metrics: &mut BlockMetrics, appearance: RuleAppearance) {
    metrics.row_height = Some(appearance.row_height);
}
