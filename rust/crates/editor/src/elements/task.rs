use crate::EditorPalette;
use crate::{
    FontRole,
    shaped::{BlockShaper, baseline},
};
use gpui::{
    App, Bounds, Pixels, Point, ShapedLine, TextAlign, TextRun, Window, fill, outline, point, px,
};

use crate::preview::{BlockDecoration, PreviewParts};
use std::ops::Range;

use crate::presentation::{Face, Ink, Runs, Style};

use super::{
    BlockMetrics,
    list::{self, ListAppearance},
    strikethrough,
};

#[derive(Clone, Debug, PartialEq)]
pub struct TaskAppearance {
    pub done_marker: String,
}

impl Default for TaskAppearance {
    fn default() -> Self {
        Self {
            done_marker: "✓".into(),
        }
    }
}

pub(crate) struct DoneGlyph {
    line: ShapedLine,
    ink: Bounds<Pixels>,
}

impl DoneGlyph {
    pub(super) fn shape(shaper: &BlockShaper<'_>, role: &FontRole) -> Option<Self> {
        let marker = &shaper.theme.task.done_marker;
        if marker.trim().is_empty() || marker.contains(['\n', '\r']) {
            return None;
        }
        let size = role.size.max(px(1.));
        let line = shaper.text_system.shape_line(
            marker.as_str().into(),
            size,
            &[TextRun {
                len: marker.len(),
                font: role.font.clone(),
                color: shaper.palette.muted,
                ..Default::default()
            }],
            None,
        );
        let mut ink: Option<Bounds<Pixels>> = None;
        for run in &line.runs {
            for glyph in &run.glyphs {
                if glyph.id.0 == 0 {
                    return None;
                }
                let ch = marker.get(glyph.index..)?.chars().next()?;
                if ch.is_whitespace() {
                    continue;
                }
                let bounds = shaper
                    .text_system
                    .typographic_bounds(run.font_id, size, ch)
                    .ok()?;
                if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                    let bounds = Bounds::new(
                        glyph.position + point(bounds.left(), -bounds.bottom()),
                        bounds.size,
                    );
                    ink = Some(ink.map_or(bounds, |ink| ink.union(&bounds)));
                }
            }
        }
        Some(Self { line, ink: ink? })
    }

    fn paint_origin(&self, center: Point<Pixels>, height: Pixels) -> Point<Pixels> {
        center - self.ink.center() - point(px(0.), baseline(height, &self.line))
    }

    pub(super) fn paint(&self, center: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let height = self.line.ascent + self.line.descent;
        let origin = self.paint_origin(center, height);
        let _ = self
            .line
            .paint(origin, height, TextAlign::Left, None, window, cx);
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Editor, EditorTheme, elements::DecorationGeometry};
    use gpui::{EntityInputHandler, TestAppContext};

    #[gpui::test]
    fn done_marker_caches_the_glyph_without_changing_task_geometry(cx: &mut TestAppContext) {
        let source = "body\n- [x] lower\n- [X] upper\n1. [x] ordered";
        let (view, cx) =
            cx.add_window_view(|_, cx| Editor::new(source, EditorTheme::standard(cx), cx));
        cx.run_until_parked();
        let snapshot = |cx: &mut gpui::VisualTestContext, marker: &str| {
            view.update_in(cx, |editor, window, cx| {
                let bounds = window.bounds();
                ["lower", "upper", "ordered"].map(|text| {
                    let at = source.find(text).unwrap();
                    let index = editor.core().buffer().offset_to_point(at).line;
                    let row = editor.bounds_for_range(at..at, bounds, window, cx).unwrap();
                    let decoration = editor
                        .layout
                        .block_decoration(index, bounds.size.width)
                        .unwrap();
                    let center = match decoration {
                        DecorationGeometry::DoneGlyph { center, glyph } => {
                            assert_eq!(glyph.line.text.as_ref(), marker);
                            assert!(
                                glyph
                                    .line
                                    .runs
                                    .iter()
                                    .flat_map(|run| &run.glyphs)
                                    .all(|glyph| glyph.id.0 != 0)
                            );
                            let height = glyph.line.ascent + glyph.line.descent;
                            let painted_ink = glyph.paint_origin(center, height)
                                + point(px(0.), baseline(height, &glyph.line))
                                + glyph.ink.center();
                            assert!((painted_ink.x - center.x).abs() <= px(0.5));
                            assert!((painted_ink.y - center.y).abs() <= px(0.5));
                            center
                        }
                        DecorationGeometry::Marker {
                            bounds,
                            task: Some(true),
                            ..
                        } if marker.is_empty() => bounds.center(),
                        _ => panic!("missing shaped task marker for {text:?}, marker={marker:?}"),
                    };
                    (row, center)
                })
            })
        };
        let default = snapshot(cx, "✓");
        for marker in ["OK", ""] {
            view.update_in(cx, |editor, _, cx| {
                let mut theme = editor.theme().clone();
                theme.task.done_marker = marker.into();
                editor.set_theme(theme, cx);
            });
            cx.run_until_parked();
            for ((row, center), (original_row, original_center)) in
                snapshot(cx, marker).into_iter().zip(default)
            {
                assert_eq!(row, original_row);
                assert!((center.x - original_center.x).abs() <= px(0.5));
                assert!((center.y - original_center.y).abs() <= px(0.5));
            }
        }
    }
}
