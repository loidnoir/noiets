use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use crate::Buffer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    pub fn is_reversed(self) -> bool {
        self.anchor > self.head
    }

    fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granularity {
    Grapheme,
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEdit {
    pub old_lines: Range<usize>,
    pub new_lines: Range<usize>,
}

pub struct EditorCore {
    buffer: Buffer,
    selection: Selection,
    marked: Option<Range<usize>>,
    undo: Vec<UndoStep>,
    redo: Vec<UndoStep>,
    group: UndoGroup,
    transaction: Option<UndoStep>,
    version: u64,
    line_edits: Vec<LineEdit>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UndoGroup {
    Closed,
    Typing,
    Composition,
}

struct UndoStep {
    before: Selection,
    after: Selection,
    edits: Vec<Edit>,
}

impl UndoStep {
    fn new(before: Selection) -> Self {
        Self {
            before,
            after: before,
            edits: Vec::new(),
        }
    }

    fn push(&mut self, edit: Edit) {
        if let Some(last) = self.edits.last_mut() {
            if last.start == edit.start && last.inserted == edit.removed {
                last.inserted = edit.inserted;
                if last.inserted == last.removed {
                    self.edits.pop();
                }
                return;
            }
            if edit.removed.is_empty() && last.start + last.inserted.len() == edit.start {
                last.inserted.push_str(&edit.inserted);
                return;
            }
        }
        self.edits.push(edit);
    }
}

struct Edit {
    start: usize,
    removed: String,
    inserted: String,
}

impl EditorCore {
    pub fn new(text: &str) -> Self {
        Self {
            buffer: Buffer::new(text),
            selection: Selection::default(),
            marked: None,
            undo: Vec::new(),
            redo: Vec::new(),
            group: UndoGroup::Closed,
            transaction: None,
            version: 0,
            line_edits: Vec::new(),
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn marked_range_utf16(&self) -> Option<Range<usize>> {
        let range = self.marked.as_ref()?;
        Some(
            self.buffer.offset_to_utf16_at_char_boundary(range.start)
                ..self.buffer.offset_to_utf16_at_char_boundary(range.end),
        )
    }

    pub fn set_selection(&mut self, selection: Selection) {
        self.unmark();
        self.set_ime_selection(selection);
    }

    pub fn set_ime_selection(&mut self, selection: Selection) {
        let selection = Selection {
            anchor: self.buffer.clip(selection.anchor),
            head: self.buffer.clip(selection.head),
        };
        if selection != self.selection {
            self.break_undo_group();
            self.selection = selection;
            if self.group == UndoGroup::Composition {
                self.undo.last_mut().unwrap().after = selection;
            }
        }
    }

    pub fn select_to(&mut self, offset: usize) {
        self.set_selection(Selection {
            anchor: self.selection.anchor,
            head: offset,
        });
    }

    pub fn select_all(&mut self) {
        self.select_range(0..self.buffer.len());
    }

    pub fn select_word_at(&mut self, offset: usize) {
        self.select_range(self.buffer.word_range_at(offset));
    }

    pub fn select_line_at(&mut self, offset: usize) {
        let line = self.buffer.offset_to_point(offset).line;
        self.select_range(self.buffer.line_range(line));
    }

    pub fn selected_text(&self) -> String {
        self.buffer.byte_slice(self.selection.range())
    }

    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        self.unmark();
        self.commit_text(range, text);
    }

    pub fn commit_text(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.replacement_range(range);
        let end = range.start + text.len();
        self.replace_text(range, text, end..end, false);
    }

    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected_within_new_text: Option<Range<usize>>,
    ) {
        let range = self.replacement_range(range);
        let relative = selected_within_new_text.unwrap_or(text.len()..text.len());
        let start = relative.start.min(text.len());
        let end = relative.end.clamp(start, text.len());
        let selection = range.start + start..range.start + end;
        self.replace_text(range, text, selection, true);
    }

    pub fn unmark(&mut self) {
        self.marked = None;
        if self.group == UndoGroup::Composition {
            self.close_group();
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.replace(None, text);
    }

    pub fn delete_backward(&mut self, granularity: Granularity) {
        self.delete(granularity, true);
    }

    pub fn delete_forward(&mut self, granularity: Granularity) {
        self.delete(granularity, false);
    }

    pub fn move_to(&mut self, movement: Movement, extend: bool) {
        let offset = match movement {
            Movement::Left if !extend && !self.selection.is_empty() => self.selection.range().start,
            Movement::Right if !extend && !self.selection.is_empty() => self.selection.range().end,
            _ => self.movement_target(movement),
        };
        if extend {
            self.select_to(offset);
        } else {
            self.set_selection(Selection::caret(offset));
        }
    }

    pub fn undo(&mut self) -> bool {
        if self.transaction.is_some() {
            return false;
        }
        self.unmark();
        self.close_group();
        let Some(step) = self.undo.pop() else {
            return false;
        };
        for edit in step.edits.iter().rev() {
            self.apply_edit(edit.start..edit.start + edit.inserted.len(), &edit.removed);
        }
        self.selection = step.before;
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.transaction.is_some() {
            return false;
        }
        self.unmark();
        self.close_group();
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for edit in &step.edits {
            self.apply_edit(edit.start..edit.start + edit.removed.len(), &edit.inserted);
        }
        self.selection = step.after;
        self.undo.push(step);
        true
    }

    pub fn break_undo_group(&mut self) {
        if self.group == UndoGroup::Typing {
            self.close_group();
        }
    }

    pub fn transact<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        if self.transaction.is_some() {
            return f(self);
        }
        self.break_undo_group();
        let step = if self.group == UndoGroup::Composition {
            self.undo.pop().unwrap()
        } else {
            UndoStep::new(self.selection)
        };
        self.group = UndoGroup::Closed;
        self.transaction = Some(step);
        let result = catch_unwind(AssertUnwindSafe(|| f(self)));
        let mut step = self.transaction.take().unwrap();
        if self.marked.is_some() {
            self.group = UndoGroup::Composition;
        } else if !step.edits.is_empty() {
            self.redo.clear();
        }
        if self.marked.is_some() || !step.edits.is_empty() {
            step.after = self.selection;
            self.undo.push(step);
        }
        match result {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn take_line_edits(&mut self) -> Vec<LineEdit> {
        std::mem::take(&mut self.line_edits)
    }

    fn select_range(&mut self, range: Range<usize>) {
        self.set_selection(Selection {
            anchor: range.start,
            head: range.end,
        });
    }

    fn movement_target(&self, movement: Movement) -> usize {
        let head = self.selection.head;
        match movement {
            Movement::Left => self.buffer.prev_grapheme_boundary(head),
            Movement::Right => self.buffer.next_grapheme_boundary(head),
            Movement::WordLeft => self.buffer.prev_word_boundary(head),
            Movement::WordRight => self.buffer.next_word_boundary(head),
            Movement::LineStart => self.buffer.line_range(self.buffer.line_at_byte(head)).start,
            Movement::LineEnd => self
                .buffer
                .clip(self.buffer.line_range(self.buffer.line_at_byte(head)).end),
            Movement::DocumentStart => 0,
            Movement::DocumentEnd => self.buffer.len(),
        }
    }

    fn delete(&mut self, granularity: Granularity, backward: bool) {
        self.break_undo_group();
        let range = if self.selection.is_empty() {
            let movement = match (granularity, backward) {
                (Granularity::Grapheme, true) => Movement::Left,
                (Granularity::Grapheme, false) => Movement::Right,
                (Granularity::Word, true) => Movement::WordLeft,
                (Granularity::Word, false) => Movement::WordRight,
                (Granularity::Line, true) => Movement::LineStart,
                (Granularity::Line, false) => Movement::LineEnd,
            };
            Selection {
                anchor: self.selection.head,
                head: self.movement_target(movement),
            }
            .range()
        } else {
            self.selection.range()
        };
        self.replace(Some(range), "");
    }

    fn replacement_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.buffer.clip_range(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.range())
    }

    fn replace_text(
        &mut self,
        range: Range<usize>,
        text: &str,
        selection: Range<usize>,
        mark: bool,
    ) {
        let before = self.selection;
        let inserted = range.start..range.start + text.len();
        let group = if mark || self.marked.is_some() {
            self.break_undo_group();
            UndoGroup::Composition
        } else if range == before.range()
            && !text.contains('\n')
            && (range.is_empty() || !text.is_empty())
        {
            UndoGroup::Typing
        } else {
            UndoGroup::Closed
        };
        let removed = self.buffer.byte_slice(range.clone());
        let edit = (removed != text).then(|| {
            self.apply_edit(range, text);
            Edit {
                start: inserted.start,
                removed,
                inserted: text.into(),
            }
        });
        self.selection = Selection {
            anchor: self.buffer.clip(selection.start),
            head: self.buffer.clip(selection.end),
        };
        let insertion_end = inserted.end;
        self.marked = (mark && !text.is_empty()).then_some(inserted);

        if let Some(step) = &mut self.transaction {
            if let Some(edit) = edit {
                step.push(edit);
            }
            return;
        }
        if edit.is_some() && group != UndoGroup::Composition {
            self.redo.clear();
        }
        let continuing = self.group == group
            && match group {
                UndoGroup::Composition => true,
                UndoGroup::Typing => before.is_empty(),
                UndoGroup::Closed => false,
            };
        if edit.is_some() || self.marked.is_some() || continuing && group == UndoGroup::Composition
        {
            if !continuing {
                self.close_group();
                self.undo.push(UndoStep::new(before));
            }
            let step = self.undo.last_mut().unwrap();
            if let Some(edit) = edit {
                step.push(edit);
            }
            step.after = self.selection;
            self.group = group;
        }
        let close = match group {
            UndoGroup::Composition => self.marked.is_none(),
            UndoGroup::Typing => self.selection.head != insertion_end,
            UndoGroup::Closed => true,
        };
        if close {
            self.close_group();
        }
    }

    fn close_group(&mut self) {
        if self.undo.last().is_some_and(|step| step.edits.is_empty()) {
            self.undo.pop();
        } else if self.group == UndoGroup::Composition {
            self.redo.clear();
        }
        self.group = UndoGroup::Closed;
    }

    fn apply_edit(&mut self, range: Range<usize>, text: &str) {
        let start = self.buffer.line_at_byte(range.start);
        let old_end = self.buffer.line_at_byte(range.end) + 1;
        let new_end_byte = range.start + text.len();
        self.buffer.replace_bytes(range, text);
        let new_end = self.buffer.line_at_byte(new_end_byte) + 1;
        self.version = self.version.wrapping_add(1);
        self.line_edits.push(LineEdit {
            old_lines: start..old_end,
            new_lines: start..new_end,
        });
    }
}
