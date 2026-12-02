use super::{BlockMetrics, DecorationGeometry};
use crate::EditorPalette;
use crate::shaped::BlockShaper;
use gpui::{Bounds, Pixels, TextRun, point, px, size};
use gpui::{Window, fill};

use super::task;
use crate::preview::{BlockDecoration, LineCx, PreviewParts};
use markdown::TaskMarker;
use std::ops::Range;

use crate::presentation::{ColumnStop, Face, Ink, Style};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListAppearance {
    pub inset_padding: Pixels,
    pub inset_scale: f32,
    pub marker_radius_scale: f32,
    pub checkbox_border: Pixels,
}

impl Default for ListAppearance {
    fn default() -> Self {
        Self {
            inset_padding: px(4.),
            inset_scale: 0.77,
            marker_radius_scale: 0.2015,
            checkbox_border: px(1.5),
        }
    }
}

pub(super) fn token_style(style: &mut Style, ordered: bool) {
    style.set_face(if ordered {
        Face::Ordered
    } else {
        Face::Unordered
    });
    style.ink = Ink::Accent;
}

pub(super) fn line_preview(
    marker: &Range<usize>,
    ordered: bool,
    task: Option<&TaskMarker>,
    cx: &LineCx<'_>,
    parts: &mut PreviewParts,
) {
    let marker = cx.local(marker);
    if let Some(task) = task {
        task::line_preview(marker, ordered, task, cx.start, parts);
    } else if ordered {
        parts.decoration = BlockDecoration::Ordered(marker.end, None);
    } else {
        parts.decoration = BlockDecoration::Bullet(marker.start);
        parts.hidden.push(marker);
    }
}

pub(super) fn dash_metrics(shaper: &BlockShaper<'_>) -> (Pixels, Pixels) {
    *shaper.dash.get_or_init(|| {
        let marker = &shaper.theme.fonts.unordered_marker;
        let font = shaper.text_system.resolve_font(&marker.font);
        let half = shaper.text_system.layout_width(font, marker.size, '-') / 2.;
        let dash = shaper.text_system.shape_line(
            "- ".into(),
            marker.size,
            &[TextRun {
                len: 2,
                font: marker.font.clone(),
                ..Default::default()
            }],
            None,
        );
        let appearance = shaper.theme.list;
        (
            half,
            (dash.width + appearance.inset_padding) * appearance.inset_scale,
        )
    })
}

fn column_stop(column: usize, task: bool, shaper: &BlockShaper<'_>) -> ColumnStop {
    let minimum_width = dash_metrics(shaper).1;
    let trailing_pad = if task {
        task::reserve(shaper, minimum_width)
    } else {
        px(0.)
    };
    ColumnStop {
        column,
        minimum_width,
        trailing_pad,
    }
}

pub(super) fn marker_geometry(
    mut x: Pixels,
    first_baseline: Pixels,
    ordered: bool,
    task_reserve: Pixels,
    checked: Option<bool>,
    shaper: &BlockShaper<'_>,
) -> DecorationGeometry {
    let body = &shaper.theme.fonts.body;
    let font = shaper.text_system.resolve_font(&body.font);
    let radius = body.size * shaper.theme.list.marker_radius_scale;
    x = x + dash_metrics(shaper).0 - if ordered { task_reserve } else { px(0.) };
    let center = point(
        x,
        first_baseline - shaper.text_system.x_height(font, body.size) / 2.,
    );
    let bounds = Bounds::new(
        center - point(radius, radius),
        size(radius * 2., radius * 2.),
    );
    DecorationGeometry::Marker {
        bounds,
        radius,
        task: checked,
    }
}

pub(super) fn place_marker(
    mut bounds: Bounds<Pixels>,
    radius: Pixels,
    task: Option<bool>,
    top: Pixels,
) -> DecorationGeometry {
    bounds.origin.y += top;
    DecorationGeometry::Marker {
        bounds,
        radius,
        task,
    }
}

pub(super) fn paint(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    palette: &EditorPalette,
    window: &mut Window,
) {
    let mut quad = fill(bounds, palette.primary);
    quad.corner_radii = radius.into();
    window.paint_quad(quad);
}

pub(super) fn bullet_metrics(metrics: &mut BlockMetrics, shaper: &BlockShaper<'_>) {
    metrics.first_indent = dash_metrics(shaper).1;
}

pub(super) fn ordered_metrics(
    metrics: &mut BlockMetrics,
    column: usize,
    task: bool,
    shaper: &BlockShaper<'_>,
) {
    let stop = column_stop(column, task, shaper);
    metrics.task_reserve = stop.trailing_pad;
    metrics.source_column_stop = Some(stop);
}
