use std::{ops::Range, sync::Arc};

use gpui::{Bounds, Hitbox, LineLayout, Pixels, Point, ShapedLine, Window, point, px, size};

use super::{Editor, Geometry, SourceLine, math, preview};
use crate::source::Link;

#[derive(Default)]
pub(super) struct Previews {
    visible: Vec<Link>,
    editing: Vec<Range<usize>>,
}

impl Previews {
    pub fn line(&mut self, line: &mut SourceLine, renderer: Option<&math::Renderer>) {
        line.links.retain(|link| {
            let Some(renderer) = renderer else {
                return false;
            };
            if renderer.reveals(&link.range) {
                self.editing.push(link.range.clone());
                false
            } else {
                true
            }
        });
    }

    pub fn append(&mut self, links: Vec<Link>) {
        self.visible.extend(links);
    }

    pub fn matches(&self, renderer: &math::Renderer) -> bool {
        self.editing.iter().all(|range| renderer.reveals(range))
            && !self
                .visible
                .iter()
                .any(|link| renderer.reveals(&link.range))
    }

    pub fn folded_at(&self, offset: usize) -> bool {
        self.visible
            .get(self.visible.partition_point(|link| link.range.end < offset))
            .is_some_and(|link| link.range.start <= offset)
    }
}

pub(super) fn collapse(body: &mut ShapedLine, start: usize, links: &[Link], grid: bool) {
    let links = &links[links.partition_point(|link| link.range.end <= start)..];
    if !links
        .first()
        .is_some_and(|link| link.range.start < start + body.len())
    {
        return;
    }
    let mut runs = body.runs.clone();
    let mut next = body.runs.iter().flat_map(|run| &run.glyphs).skip(1);
    let mut removed = px(0.);
    for run in &mut runs {
        run.glyphs.retain_mut(|glyph| {
            let byte = start + glyph.index;
            let right = next.next().map_or(body.width(), |next| next.position.x);
            let link = links.get(links.partition_point(|link| link.range.end <= byte));
            let advance = right - glyph.position.x;
            glyph.position.x -= removed;
            if let Some(link) =
                link.filter(|link| link.range.contains(&byte) && !link.label.contains(&byte))
            {
                removed += advance;
                return grid && byte == link.label.end;
            }
            true
        });
    }
    **body = Arc::new(LineLayout {
        font_size: body.font_size,
        width: body.width() - removed,
        ascent: body.ascent,
        descent: body.descent,
        runs,
        len: body.len(),
    });
}

pub(super) struct Press {
    pub start: usize,
    pub anchor: usize,
    revision: u64,
    selection: noiets_history::Selection,
    scroll: Point<Pixels>,
}

impl Press {
    pub fn new(link: &Link, anchor: usize, editor: &Editor) -> Self {
        Self {
            start: link.range.start,
            anchor,
            revision: editor.revision(),
            selection: editor.display_selection(),
            scroll: editor.scroll.offset(),
        }
    }

    pub fn matches(&self, editor: &Editor) -> bool {
        self.revision == editor.revision()
            && self.selection == editor.display_selection()
            && self.scroll == editor.scroll.offset()
            && editor.composition.is_none()
            && editor.geometry.matches_text(&editor.display_text())
    }
}

pub(super) struct Hit {
    pub hitbox: Hitbox,
    index: usize,
}

impl Geometry {
    pub(super) fn link_hitboxes(&self, window: &mut Window) -> Vec<Hit> {
        let mut hits = Vec::new();
        let Some(layout) = &self.layout else {
            return hits;
        };
        if layout.links.visible.is_empty() || layout.marked.is_some() {
            return hits;
        }
        let origin = self.body_origin();
        let first = layout.rows.partition_point(|row| {
            origin.y + row.y + self.grid_band(row).end <= self.viewport.top()
        });
        for row in &layout.rows[first..] {
            let top = origin.y + row.y;
            if top >= self.viewport.bottom() {
                break;
            }
            let links = &layout.links.visible;
            let first = links.partition_point(|link| link.label.end <= row.range.start);
            for (index, link) in links
                .iter()
                .enumerate()
                .skip(first)
                .take_while(|(_, link)| link.label.start < row.range.end)
            {
                let x = |offset| {
                    origin.x
                        + row.x_at_with_shift(offset, self.row_shift(row))
                        + row.quote_offset_at(offset, self.quote_offset(row))
                        - self.grid_offset(row)
                };
                let left = x(link.label.start.max(row.range.start)).max(origin.x);
                let right = x(link.label.end.min(row.range.end)).min(origin.x + layout.width);
                if left < right {
                    let bounds = Bounds::new(
                        point(left, top),
                        size(right - left, self.grid_band(row).end),
                    );
                    hits.push(Hit {
                        hitbox: window.insert_hitbox(bounds, Default::default()),
                        index,
                    });
                }
            }
        }
        hits
    }

    pub(super) fn link_hit(
        &self,
        position: Point<Pixels>,
        editor: &Editor,
        window: &Window,
    ) -> Option<&Link> {
        let frame = self.task_hit_frame.as_ref()?;
        if !self.viewport.contains(&position)
            || self.pointer_in_header(position)
            || editor.composition.is_some()
            || frame.selection != editor.display_selection()
            || !self.matches_scroll(editor.scroll.offset())
            || frame.window_size != window.viewport_size()
        {
            return None;
        }
        let hit = self
            .link_hits
            .iter()
            .find(|hit| hit.hitbox.bounds.contains(&position))?;
        let link = &self.layout.as_ref()?.links.visible[hit.index];
        let focused = window.is_window_active() && editor.focus.is_focused(window);
        (!preview::reveals(focused, frame.selection, &link.range)).then_some(link)
    }
}
