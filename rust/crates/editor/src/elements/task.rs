use crate::EditorPalette;
use crate::shaped::BlockShaper;
use gpui::{Bounds, Window, fill, outline};
use gpui::{Pixels, px};

use crate::preview::{BlockDecoration, PreviewParts};
use std::ops::Range;

use crate::presentation::{Face, Ink, Runs, Style};

use super::{
    BlockMetrics,
    list::{self, ListAppearance},
    strikethrough,
};

pub(super) fn token_style(style: &mut Style, checked: bool) {
    style.set_face(Face::Code);
    style.ink = if checked { Ink::Muted } else { Ink::Accent };
}

pub(super) fn line_overrides(
    task: &markdown::TaskMarker,
    content_start: usize,
    start: usize,
    len: usize,
    runs: &mut Runs,
) {
    if task.checked {
        runs.apply(content_start - start..len, strikethrough::token_style);
    }
}

pub(super) fn line_preview(
    marker: Range<usize>,
    ordered: bool,
    task: &markdown::TaskMarker,
    start: usize,
    parts: &mut PreviewParts,
) {
    let collapse_from = if ordered { marker.end } else { marker.start };
    parts.hidden.push(collapse_from..task.range.end - start);
    parts.decoration = if ordered {
        BlockDecoration::Ordered(marker.end, Some(task.checked))
    } else {
        BlockDecoration::Task(marker.start, task.checked)
    };
}

pub(super) fn reserve(shaper: &BlockShaper<'_>, inset: Pixels) -> Pixels {
    let body = &shaper.theme.fonts.body;
    let font = shaper.text_system.resolve_font(&body.font);
    (inset - shaper.text_system.layout_width(font, body.size, ' ')).max(px(0.))
}

pub(super) fn paint(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    checked: bool,
    palette: &EditorPalette,
    appearance: ListAppearance,
    window: &mut Window,
) {
    let mut quad = if checked {
        fill(bounds, palette.muted)
    } else {
        let mut quad = outline(bounds, palette.primary, Default::default());
        quad.border_widths = appearance.checkbox_border.into();
        quad
    };
    quad.corner_radii = radius.into();
    window.paint_quad(quad);
}

pub(super) fn block_metrics(metrics: &mut BlockMetrics, shaper: &BlockShaper<'_>) {
    metrics.task_reserve = reserve(shaper, list::dash_metrics(shaper).1);
    metrics.first_indent = metrics.task_reserve;
}
