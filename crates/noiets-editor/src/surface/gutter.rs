use super::*;
use gpui::{TextAlign, ease_in_out};

impl Geometry {
    fn numbered_rows<'a>(&self, layout: &'a Layout) -> &'a [Row] {
        if self.header.targets_preview()
            && let Some(header) = &layout.header
        {
            &layout.rows[header.row_count..]
        } else {
            &layout.rows
        }
    }

    pub(crate) fn numbered_row(&self, text: &str, number: usize) -> Option<Range<usize>> {
        if !self.matches_text(text) {
            return None;
        }
        let rows = self.numbered_rows(self.layout.as_ref()?);
        let index = number.saturating_sub(1).min(rows.len().checked_sub(1)?);
        Some(rows[index].range.clone())
    }

    pub(super) fn paint_gutter(&self, start: Instant, window: &mut Window, cx: &mut App) {
        let Some(layout) = &self.layout else { return };
        let rows = self.numbered_rows(layout);
        if rows.is_empty() {
            return;
        }
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(start);
        let progress = if !cx.reduce_motion() && elapsed.as_millis() < 150 {
            window.request_animation_frame();
            ease_in_out(elapsed.as_secs_f32() / 0.15)
        } else {
            1.
        };
        let margin = self.origin.x - self.viewport.left();
        let digits = (rows.len().ilog10() + 1) as f32;
        let font_size = px(10.5).min((margin - px(4.)) / (digits * 0.62));
        if font_size <= px(0.) {
            return;
        }
        let gap = (margin - font_size * (digits * 0.62)).min(px(10.));
        let right = self.origin.x - gap - px(10.) * (1. - progress);
        let header_rows = layout
            .header
            .as_ref()
            .filter(|_| !self.header.targets_preview())
            .map_or(0, |header| header.row_count);
        let body_top = self.body_origin().y;
        let header_top = self.origin.y - self.header_top;
        let paint = |band: &[Row], base: usize, top: Pixels, window: &mut Window, cx: &mut App| {
            let clip = window.content_mask().bounds;
            let first = band.partition_point(|row| top + row.y + row.height <= clip.top());
            for (i, row) in band.iter().enumerate().skip(first) {
                let y = top + row.y;
                if y >= clip.bottom() {
                    break;
                }
                let label = (base + i + 1).to_string();
                let run = TextRun {
                    len: label.len(),
                    font: font(MONO),
                    color: rgb(layout.colors.muted).opacity(0.6 * progress).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(label.into(), font_size, &[run], None);
                let _ = line.paint(
                    point(right - line.width, y),
                    row.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        };
        if let Some(header) = &layout.header
            && header_rows > 0
        {
            let bounds = Bounds::new(
                point(self.viewport.left(), self.origin.y),
                size(margin, header.height(self.header)),
            );
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                paint(&rows[..header_rows], 0, header_top, window, cx);
            });
        }
        paint(&rows[header_rows..], header_rows, body_top, window, cx);
    }
}
