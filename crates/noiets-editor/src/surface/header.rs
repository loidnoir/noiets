use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Hsla, Pixels, Point, ShapedLine, SharedString, TextAlign, TextRun,
    TransformationMatrix, Window, ease_in_out, font, point, px, rgb, size,
};

use super::{Metrics, Palette, Row};
use crate::theme::PROSE;

const PREVIEW: &str = "Header...";
const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M4 2l4 4-4 4" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const ICON_SIZE: f32 = 12.;
const ICON_GAP: f32 = 6.;
const DURATION: Duration = Duration::from_millis(150);

pub(super) struct Header {
    pub(super) end: usize,
    pub(super) row_count: usize,
    pub(super) height: Pixels,
    pub(super) first_yaml: usize,
    preview: ShapedLine,
    ink: Hsla,
}

impl Header {
    pub(super) fn new(
        end: usize,
        rows: &[Row],
        text: &str,
        colors: Palette,
        window: &Window,
    ) -> Self {
        let row_count = rows.partition_point(|row| row.range.start < end);
        let last = &rows[row_count - 1];
        let header = &text[..end];
        let first_yaml = header.find('\n').unwrap() + 1;
        let ink = rgb(colors.muted).into();
        let preview = window.text_system().shape_line(
            PREVIEW.into(),
            px(Metrics::FONT),
            &[TextRun {
                len: PREVIEW.len(),
                font: font(PROSE),
                color: ink,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        Self {
            end,
            row_count,
            height: last.y + last.height,
            first_yaml,
            preview,
            ink,
        }
    }

    pub(super) fn height(&self, frame: Frame) -> Pixels {
        let folded = px(Metrics::LINE);
        folded + (self.height - folded) * frame.progress
    }

    pub(super) fn paint_preview(
        &self,
        origin: Point<Pixels>,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = px(Metrics::LINE);
        let icon = px(ICON_SIZE);
        let _ = window.paint_svg(
            Bounds::new(origin + point(px(0.), (line - icon) / 2.), size(icon, icon)),
            SharedString::new_static("noiets-editor/header-disclosure.svg"),
            Some(ICON),
            TransformationMatrix::unit(),
            self.ink,
            cx,
        );
        let indent = icon + px(ICON_GAP);
        let _ = self.preview.paint(
            origin + point(indent, px(0.)),
            line,
            TextAlign::Left,
            Some(width - indent),
            window,
            cx,
        );
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Frame {
    open: bool,
    progress: f32,
    transition: Option<(Instant, f32)>,
    pub(super) anchor: Option<usize>,
}

impl Frame {
    pub(super) fn next(
        previous: Option<Self>,
        open: bool,
        anchor: Option<usize>,
        reduce_motion: bool,
        now: Instant,
    ) -> Self {
        let target = f32::from(u8::from(open));
        let anchor = anchor.or_else(|| previous.and_then(|frame| frame.anchor));
        let transition = previous.filter(|_| !reduce_motion).and_then(|previous| {
            if previous.open == open {
                previous.transition
            } else {
                Some((now, previous.at(now)))
            }
        });
        let mut frame = Self {
            open,
            progress: target,
            transition,
            anchor,
        };
        frame.progress = frame.at(now);
        if frame.progress == target {
            frame.transition = None;
        }
        frame
    }

    fn at(self, now: Instant) -> f32 {
        let target = f32::from(u8::from(self.open));
        self.transition.map_or(target, |(started, from)| {
            let t = now.saturating_duration_since(started).as_secs_f32() / DURATION.as_secs_f32();
            from + (target - from) * ease_in_out(t.min(1.))
        })
    }

    pub(super) fn targets_preview(self) -> bool {
        !self.open
    }

    pub(super) fn shows_preview(self) -> bool {
        self.targets_preview() && self.progress == 0.
    }

    pub(super) fn animating(self) -> bool {
        self.transition.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_from_one_row_reverses_smoothly_and_skips_reduced_motion() {
        let header = Header {
            end: 16,
            row_count: 3,
            height: px(3. * Metrics::LINE),
            first_yaml: 4,
            preview: ShapedLine::default(),
            ink: Hsla::default(),
        };
        let now = Instant::now();
        let folded = Frame::next(None, false, None, false, now);
        let opening = Frame::next(Some(folded), true, Some(4), false, now);
        assert_eq!(header.height(opening), px(Metrics::LINE));
        let now = now + DURATION / 2;
        let mid = Frame::next(Some(opening), true, Some(4), false, now);
        let height = header.height(mid);
        assert!(height > px(Metrics::LINE) && height < header.height);
        let closing = Frame::next(Some(mid), false, None, false, now);
        assert_eq!(header.height(closing), height);
        let reduced = Frame::next(Some(closing), true, Some(4), true, now);
        assert!(!reduced.shows_preview());
        assert_eq!(header.height(reduced), header.height);
    }
}
