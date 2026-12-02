use std::ops::Range;

use editor_core::{Buffer, Selection};
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};

use crate::{
    Editor,
    layout::{Affinity, Hit},
};

fn from_utf16(buffer: &Buffer, range: Range<usize>) -> Range<usize> {
    let start = buffer.utf16_to_offset(range.start);
    start..buffer.utf16_to_offset(range.end).max(start)
}

fn to_utf16(buffer: &Buffer, range: Range<usize>) -> Range<usize> {
    buffer.offset_to_utf16(range.start)..buffer.offset_to_utf16(range.end)
}

impl Editor {
    fn replacement_range(&self, range_utf16: Option<Range<usize>>) -> Option<Range<usize>> {
        let range = range_utf16?;
        if self.core.marked_range_utf16().as_ref() == Some(&range) {
            None
        } else {
            Some(from_utf16(self.core.buffer(), range))
        }
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let buffer = self.core.buffer();
        let range = from_utf16(buffer, range_utf16);
        *actual_range = Some(to_utf16(buffer, range.clone()));
        Some(buffer.slice(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.core.selection();
        Some(UTF16Selection {
            range: to_utf16(self.core.buffer(), selection.range()),
            reversed: selection.is_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = from_utf16(self.core.buffer(), range_utf16);
        self.change(window, cx, |core| {
            core.set_ime_selection(Selection {
                anchor: range.start,
                head: range.end,
            })
        });
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.core.buffer().len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.core.marked_range_utf16()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |core| core.unmark());
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replacement_range(range_utf16);
        self.change(window, cx, |core| core.commit_text(range, text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replacement_range(range_utf16);
        let selected = selected_utf16.map(|range| {
            let inserted = Buffer::new(text);
            let start = inserted.utf16_to_char_boundary(range.start);
            start..inserted.utf16_to_char_boundary(range.end).max(start)
        });
        self.change(window, cx, |core| {
            core.replace_and_mark(range, text, selected)
        });
    }

    fn paste(&mut self, item: gpui::ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.paste_text(&text, window, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let origin = self.content_origin(self.viewport()?);
        let buffer = self.core.buffer();
        let range = from_utf16(buffer, range_utf16);
        if !range.is_empty()
            && let Some(mut fragment) = self.layout.first_fragment(buffer, range.clone())
        {
            fragment.origin += origin;
            return Some(fragment);
        }
        let hit = Hit {
            offset: range.start,
            affinity: if range.start == self.core.selection().head {
                self.affinity
            } else {
                Affinity::Downstream
            },
        };
        let mut bounds = self.layout.caret_bounds(buffer, hit);
        bounds.origin += origin;
        Some(bounds)
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let Some(viewport) = self.viewport() else {
            return Vec::new();
        };
        let buffer = self.core.buffer();
        let range = from_utf16(buffer, range_utf16);
        let origin = self.content_origin(viewport);
        self.layout
            .intersecting_blocks(self.scroll..self.scroll + viewport.size.height)
            .flat_map(|index| {
                let clip = self.line_viewport(index, viewport);
                self.layout
                    .fragments(buffer, index, range.clone(), true)
                    .filter_map(move |mut fragment| {
                        fragment.origin += origin;
                        fragment
                            .intersects(&clip)
                            .then(|| fragment.intersect(&clip))
                    })
            })
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.bounds?.localize(&position)?;
        let relative = position - self.content_origin(self.viewport()?);
        let buffer = self.core.buffer();
        let hit = self.layout.hit(buffer, relative, true);
        Some(buffer.offset_to_utf16(hit.offset))
    }
}
