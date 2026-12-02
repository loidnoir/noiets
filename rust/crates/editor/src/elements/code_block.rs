use gpui::{Hsla, Point, Window, fill};
use std::ops::Range;

use gpui::{Bounds, Corners, Pixels, point, px, size};
use markdown::LineKind;

use crate::preview::PreviewParts;

use crate::presentation::{Face, Ink, Style};

pub(super) fn line_style() -> Style {
    Style::with_face(Face::Code)
}

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Text;
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn line_preview(text: &str, parts: &mut PreviewParts) {
    let concealed = text.char_indices().nth(3).map_or(text.len(), |(at, _)| at);
    parts.hidden.push(0..concealed);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CodeBand {
    pub top: bool,
    pub bottom: bool,
    pub fence: bool,
    pub label: bool,
}

pub(crate) fn band(kind: &LineKind, index: usize, run: &Range<usize>) -> Option<CodeBand> {
    if !matches!(
        kind,
        LineKind::Code { .. } | LineKind::FenceDelimiter { .. }
    ) {
        return None;
    }
    Some(CodeBand {
        top: index == run.start,
        bottom: index + 1 == run.end,
        fence: matches!(kind, LineKind::FenceDelimiter { .. }),
        label: index == run.start && matches!(kind, LineKind::FenceDelimiter { language: Some(_) }),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeBlockAppearance {
    pub padding: Pixels,
    pub gap: Pixels,
    pub corner_radius: Pixels,
}

impl Default for CodeBlockAppearance {
    fn default() -> Self {
        Self {
            padding: px(10.),
            gap: px(8.),
            corner_radius: px(4.),
        }
    }
}

impl CodeBlockAppearance {
    pub(super) fn padding(self) -> Pixels {
        self.padding.max(px(0.))
    }
}

use super::BlockMetrics;

impl CodeBand {
    pub(super) fn spacing(self, appearance: CodeBlockAppearance) -> (Pixels, Pixels) {
        let padding = appearance.padding();
        (
            if self.top {
                appearance.gap + padding
            } else {
                px(0.)
            },
            if self.bottom { padding } else { px(0.) },
        )
    }

    pub(super) fn block_metrics(
        self,
        metrics: &mut BlockMetrics,
        appearance: CodeBlockAppearance,
        raw: bool,
    ) {
        let padding = appearance.padding();
        metrics.indent = padding;
        metrics.wrap_inset = padding;
        metrics.fence_padding = !raw && self.fence && !self.label;
    }

    pub(crate) fn geometry(
        self,
        top: Pixels,
        height: Pixels,
        width: Pixels,
        appearance: CodeBlockAppearance,
    ) -> (Bounds<Pixels>, Corners<Pixels>) {
        let gap = if self.top { appearance.gap } else { px(0.) };
        let top_radius = if self.top {
            appearance.corner_radius
        } else {
            px(0.)
        };
        let bottom_radius = if self.bottom {
            appearance.corner_radius
        } else {
            px(0.)
        };
        (
            Bounds::new(point(px(0.), top + gap), size(width, height - gap)),
            Corners {
                top_left: top_radius,
                top_right: top_radius,
                bottom_left: bottom_radius,
                bottom_right: bottom_radius,
            },
        )
    }
}

pub(crate) fn paint(
    mut bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    origin: Point<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    bounds.origin += origin;
    let mut quad = fill(bounds, color);
    quad.corner_radii = corners;
    window.paint_quad(quad);
}
