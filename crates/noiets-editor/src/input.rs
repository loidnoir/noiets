use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window,
    point,
};
use noiets_history::{EditKind, Selection};

use crate::editor::{Editor, selection_range};

mod paste;

pub(super) struct Composition {
    pub(super) source_range: Range<usize>,
    pub(super) text: String,
    pub(super) marked: Range<usize>,
    pub(super) selection: Selection,
    body_separator: &'static str,
}

impl Composition {
    fn replace(
        previous: Option<&Self>,
        display: &str,
        range: Range<usize>,
        separator: &'static str,
        replacement: &str,
    ) -> Self {
        let mut source_range = range.clone();
        let mut display_range = range.clone();
        if let Some(previous) = previous {
            let start = previous.source_range.start;
            let end = start + previous.text.len();
            display_range = start.min(range.start)..end.max(range.end);
            source_range =
                display_range.start..previous.source_range.end + range.end.saturating_sub(end);
        }
        let prefix = &display[display_range.start..range.start];
        let suffix = &display[range.end..display_range.end];
        let text = format!("{prefix}{separator}{replacement}{suffix}");
        let start = range.start + separator.len();
        let end = start + replacement.len();
        Self {
            source_range,
            text,
            marked: start..end,
            selection: Selection::caret(end),
            body_separator: previous.map_or(separator, |previous| previous.body_separator),
        }
    }

    pub(super) fn is_only_body_separator(&self) -> bool {
        self.source_range.is_empty()
            && !self.body_separator.is_empty()
            && self.text == self.body_separator
    }

    fn select_marked(&mut self, replacement: &str, selection: Option<Range<usize>>) {
        if let Some(range) = selection {
            let offsets = from_visual_utf16(replacement, range);
            self.selection = Selection {
                anchor: self.marked.start + offsets.start,
                head: self.marked.start + offsets.end,
            };
        }
    }

    pub(super) fn display_text(&self, source: &str) -> String {
        let mut text =
            String::with_capacity(source.len() - self.source_range.len() + self.text.len());
        text.push_str(&source[..self.source_range.start]);
        text.push_str(&self.text);
        text.push_str(&source[self.source_range.end..]);
        text
    }
}

impl Editor {
    fn native_replacement_range(
        &self,
        display: &str,
        range_utf16: Option<Range<usize>>,
    ) -> Range<usize> {
        let range = range_utf16
            .map(|range| from_visual_utf16(display, range))
            .or_else(|| self.marked_range())
            .unwrap_or_else(|| selection_range(self.display_selection()));
        let start = self.edit_start(display);
        range.start.max(start)..range.end.max(start)
    }
}

impl Editor {
    pub(super) fn paste_command(
        &mut self,
        item: ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_note() {
            return;
        }
        if let Some((bytes, extension)) = paste::image(&item) {
            match self.vault().store_image(&bytes, &extension) {
                Ok(path) => {
                    let markup = format!("![]({})", path.display());
                    if self.composition.is_some() {
                        self.replace_text_in_range(None, &markup, window, cx);
                    } else {
                        self.insert_command(&markup, window, cx);
                    }
                }
                Err(err) => self.report(Err(err), cx),
            }
        } else if let Some(text) = item.text() {
            self.insert_command(&text, window, cx);
        }
    }
}

impl EntityInputHandler for Editor {
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.has_note() && !self.vim_modal()
    }

    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.display_text();
        let range = from_utf16(&text, range_utf16);
        *actual_range = Some(to_utf16(&text, range.clone()));
        Some(text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.display_selection();
        self.has_note().then(|| UTF16Selection {
            range: to_utf16(&self.display_text(), selection_range(selection)),
            reversed: selection.anchor > selection.head,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = from_visual_utf16(&self.display_text(), range_utf16);
        let selection = Selection {
            anchor: range.start,
            head: range.end,
        };
        let result = if let Some(overlay) = &mut self.composition {
            overlay.selection = selection;
            Ok(())
        } else {
            let raw_end = self.wrap_end
                && selection == self.display_selection()
                && self.unterminated_header_end(selection.head);
            self.set_selection(selection)
                .map(|()| self.wrap_end = raw_end)
        };
        window.notify_text_selection_changed(&self.focus);
        self.report(result, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.display_text().encode_utf16().count())
    }

    fn text_input_editable_range(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let text = self.display_text();
        Some(to_utf16(&text, self.edit_start(&text)..text.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range()
            .map(|range| to_utf16(&self.display_text(), range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composition.is_some() {
            let result = self.commit_composition();
            if result.is_ok() {
                self.suggest_tags();
            }
            self.text_changed(window);
            self.report(result, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vim_modal() {
            return;
        }
        let explicit_range = range_utf16.is_some();
        let range_utf16 = if cfg!(target_os = "macos") && self.composition.is_some() {
            None
        } else {
            range_utf16
        };
        let display = self.display_text();
        let range = self.native_replacement_range(&display, range_utf16);
        let result = if let Some(previous) = &self.composition {
            self.composition = Some(Composition::replace(
                Some(previous),
                &display,
                range,
                "",
                new_text,
            ));
            self.commit_composition()
        } else {
            let kind = if explicit_range || new_text.contains(['\n', '\r']) {
                EditKind::Command
            } else {
                self.typing()
            };
            self.replace(range, new_text, kind)
        };
        if result.is_ok() {
            self.suggest_tags();
        }
        self.text_changed(window);
        self.report(result, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        mut range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_note() || self.vim_modal() {
            return;
        }
        self.tag_menu = None;
        if new_text.is_empty() {
            self.composition = None;
        } else {
            let display = self.display_text();
            if cfg!(target_os = "macos")
                && let (Some(range), Some(mark)) = (&mut range_utf16, self.marked_range())
            {
                let base = display[..mark.start].encode_utf16().count();
                *range = base.saturating_add(range.start)..base.saturating_add(range.end);
            }
            let range = self.native_replacement_range(&display, range_utf16);
            let separator = if self.composition.is_none() {
                self.body_separator(&range, new_text)
            } else {
                ""
            };
            let mut overlay = Composition::replace(
                self.composition.as_ref(),
                &display,
                range,
                separator,
                new_text,
            );
            overlay.select_marked(new_text, new_selected_range);
            self.composition = Some(overlay);
        }
        self.text_changed(window);
        cx.notify();
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.accepts_text_input(window, cx) {
            self.paste_command(item, window, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let display = self.display_text();
        if !self.geometry.matches_text(&display) {
            return None;
        }
        let range = from_visual_utf16(&display, range_utf16);
        let start = self.geometry.bounds_at(range.start)?;
        if let Some(end) = self.geometry.bounds_at(range.end)
            && start.top() == end.top()
        {
            Some(Bounds::from_corners(
                point(start.left().min(end.left()), start.top()),
                point(start.right().max(end.right()), start.bottom()),
            ))
        } else {
            Some(start)
        }
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let text = self.display_text();
        if !self.geometry.matches_text(&text) {
            return None;
        }
        let index = self.geometry.index_at(point)?;
        Some(
            text[..text.floor_char_boundary(index)]
                .encode_utf16()
                .count(),
        )
    }
}

fn to_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].encode_utf16().count();
    let end = start + text[range].encode_utf16().count();
    start..end
}

fn from_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let mut units = 0;
    let mut start = None;
    for (offset, ch) in text.char_indices() {
        if units >= range.end {
            return start.unwrap_or(offset)..offset;
        }
        units += ch.len_utf16();
        if start.is_none() && units > range.start {
            if range.start >= range.end {
                return offset..offset;
            }
            start = Some(offset);
        }
    }
    start.unwrap_or(text.len())..text.len()
}

pub(super) fn splits_crlf(text: &str, offset: usize) -> bool {
    offset > 0 && text.as_bytes().get(offset - 1..=offset) == Some(b"\r\n")
}

fn from_visual_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let range = from_utf16(text, range);
    let start = range.start - usize::from(splits_crlf(text, range.start));
    let end = if range.is_empty() {
        start
    } else {
        range.end + usize::from(splits_crlf(text, range.end))
    };
    start..end
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
