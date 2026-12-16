use std::{borrow::Cow, collections::HashSet, io, ops::Range, path::PathBuf, time::Instant};

use gpui::{
    Action, App, ClipboardItem, Context, Div, FocusHandle, Focusable, InteractiveElement,
    KeyBinding, Pixels, ScrollHandle, Window, actions,
};
use noiets_core::Vault;
use noiets_history::{Change, EditKind, Selection};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::{
    input::{Composition, splits_crlf},
    source::{header_range, return_edit},
    surface::{Drag, Geometry, TaskPress},
};

mod creation;
mod switching;
mod tables;
mod tag_completion;
mod tag_menu;
mod vim;

actions!(
    noiets_editor,
    [
        Backspace,
        Delete,
        Enter,
        InsertTableColumn,
        ExitTable,
        Tab,
        Outdent,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        Save,
        CancelComposition,
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Action)]
#[action(namespace = noiets_editor, no_json)]
struct Navigate {
    target: NavigationTarget,
    backwards: bool,
    extend: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum NavigationTarget {
    Line,
    Document,
    Word,
}

#[derive(Clone, Copy, Debug, PartialEq, Action)]
#[action(namespace = noiets_editor, no_json)]
struct DeleteTo {
    target: DeleteTarget,
    backwards: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DeleteTarget {
    Line,
    Word,
}

const KEY_CONTEXT: &str = "NoietsEditor";

impl Editor {
    pub fn bind_keys(cx: &mut App) {
        use NavigationTarget::{Document, Line, Word};

        let context = Some("NoietsEditor && !VimModal");
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, context),
            KeyBinding::new("delete", Delete, context),
            KeyBinding::new("enter", Enter, context),
            KeyBinding::new("shift-enter", InsertTableColumn, context),
            KeyBinding::new("cmd-enter", ExitTable, context),
            KeyBinding::new("tab", Tab, context),
            KeyBinding::new("shift-tab", Outdent, context),
            KeyBinding::new("left", Left, context),
            KeyBinding::new("right", Right, context),
            KeyBinding::new("up", Up, context),
            KeyBinding::new("down", Down, context),
            KeyBinding::new("shift-left", SelectLeft, context),
            KeyBinding::new("shift-right", SelectRight, context),
            KeyBinding::new("shift-up", SelectUp, context),
            KeyBinding::new("shift-down", SelectDown, context),
            KeyBinding::new("escape", CancelComposition, context),
        ]);
        let context = Some(KEY_CONTEXT);
        cx.bind_keys([
            KeyBinding::new("cmd-a", SelectAll, context),
            KeyBinding::new("cmd-c", Copy, context),
            KeyBinding::new("cmd-x", Cut, context),
            KeyBinding::new("cmd-v", Paste, context),
            KeyBinding::new("cmd-z", Undo, context),
            KeyBinding::new("cmd-shift-z", Redo, context),
            KeyBinding::new("cmd-s", Save, context),
        ]);
        cx.bind_keys(
            [
                ("cmd-left", "cmd-shift-left", Line, true),
                ("cmd-right", "cmd-shift-right", Line, false),
                ("cmd-up", "cmd-shift-up", Document, true),
                ("cmd-down", "cmd-shift-down", Document, false),
                ("alt-left", "alt-shift-left", Word, true),
                ("alt-right", "alt-shift-right", Word, false),
            ]
            .into_iter()
            .flat_map(|(plain, shifted, target, backwards)| {
                [(plain, false), (shifted, true)].map(|(key, extend)| {
                    KeyBinding::new(
                        key,
                        Navigate {
                            target,
                            backwards,
                            extend,
                        },
                        context,
                    )
                })
            }),
        );
        cx.bind_keys(
            [
                ("cmd-backspace", DeleteTarget::Line, true),
                ("cmd-delete", DeleteTarget::Line, false),
                ("alt-backspace", DeleteTarget::Word, true),
                ("alt-delete", DeleteTarget::Word, false),
            ]
            .map(|(key, target, backwards)| {
                KeyBinding::new(key, DeleteTo { target, backwards }, context)
            }),
        );
    }
}

pub struct Editor {
    vim: vim::Vim,
    vault: Vault,
    opened_notes: HashSet<PathBuf>,
    revision: u64,
    selection: Selection,
    outdent_end_inclusive: bool,
    pub(super) composition: Option<Composition>,
    pub(crate) tag_menu: Option<tag_menu::Menu>,
    started: Instant,
    vertical_x: Option<Pixels>,
    pub(super) wrap_end: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) blurred_backdrop: bool,
    pub(crate) geometry: Geometry,
    pub(crate) images: crate::surface::images::Cache,
    pub(crate) scroll: ScrollHandle,
    pub(crate) status: Option<String>,
    pub(crate) drag: Option<Drag>,
    pub(super) task_press: Option<TaskPress>,
}

impl Editor {
    pub fn new(mut vault: Vault, cx: &mut Context<Self>) -> Self {
        let opened_notes = vault
            .current_path()
            .map(PathBuf::from)
            .into_iter()
            .collect();
        let (selection, status) = match Self::initial_selection(&mut vault) {
            Ok(selection) => (selection, None),
            Err(err) => (Selection::default(), Some(err.to_string())),
        };
        Self {
            vim: vim::Vim::default(),
            vault,
            opened_notes,
            revision: 0,
            selection,
            outdent_end_inclusive: false,
            composition: None,
            tag_menu: None,
            started: Instant::now(),
            vertical_x: None,
            wrap_end: false,
            focus: cx.focus_handle(),
            blurred_backdrop: false,
            geometry: Geometry::default(),
            images: Default::default(),
            scroll: ScrollHandle::new(),
            status,
            drag: None,
            task_press: None,
        }
    }

    pub fn set_blurred_backdrop(&mut self, blurred: bool) {
        self.blurred_backdrop = blurred;
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn advance_revision(&mut self) {
        self.tag_menu = None;
        self.revision = self.revision.saturating_add(1);
    }

    pub fn is_dirty(&self) -> bool {
        self.vault.is_dirty()
            || self
                .composition
                .as_ref()
                .is_some_and(|overlay| self.text()[overlay.source_range.clone()] != overlay.text)
    }

    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        self.advance_revision();
        let result = self
            .commit_composition()
            .and_then(|()| self.vault.save_changes());
        let persisted = self.vault.current_path().is_some() && !self.is_dirty();
        self.status = result.err().map(|err| {
            if persisted {
                err.to_string()
            } else {
                format!("Save failed: {err}")
            }
        });
        cx.notify();
        persisted
    }

    pub(crate) fn display_text(&self) -> Cow<'_, str> {
        let source = self.text();
        match &self.composition {
            Some(overlay) => Cow::Owned(overlay.display_text(source)),
            None => Cow::Borrowed(source),
        }
    }

    pub(crate) fn display_selection(&self) -> Selection {
        self.composition
            .as_ref()
            .map_or(self.selection, |overlay| overlay.selection)
    }

    pub(crate) fn marked_range(&self) -> Option<Range<usize>> {
        self.composition
            .as_ref()
            .map(|overlay| overlay.marked.clone())
    }

    pub(crate) fn move_caret(
        &mut self,
        offset: usize,
        extend: bool,
        raw_end: bool,
        cx: &mut Context<Self>,
    ) {
        self.vim.cancel_pending();
        let result = self.commit_preedit(false).and_then(|padding| {
            self.move_to(tables::mapped_offset(offset, &padding), extend)?;
            self.wrap_end = raw_end;
            Ok(())
        });
        self.vertical_x = None;
        self.report(result, cx);
    }

    pub(super) fn toggle_task(
        &mut self,
        byte: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.composition.is_some() {
            return false;
        }
        let replacement = match self
            .text()
            .as_bytes()
            .get(byte.saturating_sub(1)..byte.saturating_add(2))
        {
            Some(b"[ ]" | b"[\t]") => "x",
            Some(b"[x]" | b"[X]") => " ",
            _ => return false,
        };
        let (wrap_end, vertical_x) = (self.wrap_end, self.vertical_x);
        let result = self.apply(
            EditKind::Command,
            &[Change {
                range: byte..byte + 1,
                text: replacement,
            }],
            self.selection,
        );
        (self.wrap_end, self.vertical_x) = (wrap_end, vertical_x);
        let changed = result.is_ok();
        self.text_changed(window);
        self.report(result, cx);
        changed
    }

    fn text(&self) -> &str {
        self.vault.text().unwrap_or_default()
    }

    pub(super) fn edit_start(&self, text: &str) -> usize {
        let Some(header) = header_range(self.text()) else {
            return 0;
        };
        if self.wrap_end
            && self.selection.head == header.end
            && self.unterminated_header_end(header.end)
        {
            return 0;
        }
        if let Some(overlay) = &self.composition {
            let end = header_range(text).map_or(header.end, |range| range.end);
            if overlay.source_range.start < header.end
                || selection_range(overlay.selection).start < end
            {
                0
            } else {
                end
            }
        } else if selection_range(self.selection).start < header.end {
            0
        } else {
            header.end
        }
    }

    pub(super) fn unterminated_header_end(&self, offset: usize) -> bool {
        let text = self.text();
        offset == text.len()
            && !text.ends_with('\n')
            && header_range(text).is_some_and(|range| range.end == offset)
    }

    pub(super) fn header_anchor(&self, end: usize) -> Option<usize> {
        let selection = self.display_selection();
        if self.wrap_end
            && self.composition.is_none()
            && selection.head == end
            && self.unterminated_header_end(end)
        {
            return Some(end);
        }
        [
            Some(selection.head),
            Some(selection.anchor),
            self.marked_range().map(|range| range.start),
        ]
        .into_iter()
        .flatten()
        .find(|&offset| offset < end)
    }

    pub(super) fn has_note(&self) -> bool {
        self.vault.current_path().is_some()
    }

    fn selection_on_boundaries(&self, selection: Selection) -> Selection {
        let text = self.text();
        let clamp = |offset| {
            let offset = text.floor_char_boundary(offset);
            offset - usize::from(splits_crlf(text, offset))
        };
        Selection {
            anchor: clamp(selection.anchor),
            head: clamp(selection.head),
        }
    }

    pub(super) fn set_selection(&mut self, selection: Selection) -> io::Result<()> {
        let selection = self.selection_on_boundaries(selection);
        self.vault.history()?.set_selection(selection)?;
        self.tag_menu = None;
        self.vim.cancel_pending();
        self.selection = selection;
        self.outdent_end_inclusive = false;
        self.wrap_end = false;
        Ok(())
    }

    pub(super) fn body_separator(&self, range: &Range<usize>, replacement: &str) -> &'static str {
        let source = self.text();
        if replacement.is_empty()
            || range.start != source.len()
            || range.start == 0
            || range.start != self.edit_start(source)
            || source.ends_with('\n')
        {
            ""
        } else if !source.ends_with('\r')
            && source
                .rsplit_once('\n')
                .is_some_and(|(prefix, _)| prefix.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        }
    }

    pub(super) fn replace(
        &mut self,
        range: Range<usize>,
        replacement: &str,
        kind: EditKind,
    ) -> io::Result<()> {
        let separator = self.body_separator(&range, replacement);
        let text = if separator.is_empty() {
            Cow::Borrowed(replacement)
        } else {
            Cow::Owned(format!("{separator}{replacement}"))
        };
        let after = Selection::caret(range.start + text.len());
        self.apply(kind, &[Change { range, text: &text }], after)
    }

    fn apply(
        &mut self,
        kind: EditKind,
        changes: &[Change<'_>],
        selection: Selection,
    ) -> io::Result<()> {
        self.apply_with_caret(kind, changes, selection, None)
            .map(drop)
    }

    fn apply_with_caret(
        &mut self,
        kind: EditKind,
        changes: &[Change<'_>],
        selection: Selection,
        caret: Option<usize>,
    ) -> io::Result<Vec<tables::Edit>> {
        let edited = changes
            .iter()
            .any(|change| self.text().get(change.range.clone()) != Some(change.text));
        let at_raw_end = self.wrap_end && self.unterminated_header_end(self.selection.head);
        let table_selection = caret.map_or(selection, Selection::caret);
        let formatting = tables::formatting(self.text(), changes, table_selection);
        let before = (formatting
            .as_ref()
            .is_some_and(|(padding, _)| !padding.is_empty())
            || !changes
                .windows(2)
                .all(|pair| pair[1].range.end <= pair[0].range.start))
        .then(|| self.text().to_owned());
        let history = self.vault.history()?;
        if let Some((padding, selection)) = &formatting {
            let changes: Vec<_> = changes
                .iter()
                .map(|change| Change {
                    range: change.range.clone(),
                    text: change.text,
                })
                .chain(padding.iter().map(|(range, text)| Change {
                    range: range.clone(),
                    text,
                }))
                .collect();
            history.apply(kind, &changes, *selection)?;
        } else {
            history.apply(kind, changes, selection)?;
        }
        self.selection = history.selection();
        self.vim.cancel_pending();
        self.vim.record_insert(changes, self.selection.head);
        if before
            .as_deref()
            .map_or(edited, |before| before != history.text())
        {
            self.advance_revision();
        }
        self.outdent_end_inclusive = false;
        self.wrap_end = false;
        let normalized = self.selection_on_boundaries(self.selection);
        if normalized != self.selection {
            self.set_selection(normalized)?;
        }
        self.wrap_end = (edited || at_raw_end) && self.unterminated_header_end(self.selection.head);
        self.vertical_x = None;
        if let Some(caret) = caret.filter(|_| formatting.is_none()) {
            self.set_selection(Selection::caret(caret))?;
        }
        Ok(formatting.map_or_else(Vec::new, |(padding, _)| padding))
    }

    pub(super) fn typing(&self) -> EditKind {
        EditKind::Typing(self.started.elapsed())
    }

    pub(super) fn commit_composition(&mut self) -> io::Result<()> {
        self.commit_preedit(false).map(drop)
    }

    fn commit_preedit(&mut self, at_end: bool) -> io::Result<Vec<tables::Edit>> {
        let Some(overlay) = self.composition.take() else {
            return Ok(Vec::new());
        };
        if overlay.is_only_body_separator() {
            return Ok(Vec::new());
        }
        let result = self.apply_with_caret(
            EditKind::Command,
            &[Change {
                range: overlay.source_range.clone(),
                text: &overlay.text,
            }],
            overlay.selection,
            at_end.then_some(overlay.marked.end),
        );
        if result.is_err() {
            self.composition = Some(overlay);
        }
        result
    }

    pub(super) fn report(&mut self, result: io::Result<()>, cx: &mut Context<Self>) {
        if let Err(err) = result {
            self.status = Some(err.to_string());
        }
        cx.notify();
    }

    pub(super) fn text_changed(&self, window: &Window) {
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
    }

    fn move_to(&mut self, offset: usize, extend: bool) -> io::Result<()> {
        let anchor = if extend {
            self.selection.anchor
        } else {
            offset
        };
        self.set_selection(Selection {
            anchor,
            head: offset,
        })
    }

    fn horizontal(
        &mut self,
        backwards: bool,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.commit_composition().and_then(|()| {
            let range = selection_range(self.selection);
            let collapse = !extend && !range.is_empty();
            let body_to_raw_end = !collapse
                && backwards
                && !self.wrap_end
                && self.unterminated_header_end(self.selection.head);
            let offset = if body_to_raw_end {
                self.selection.head
            } else if !collapse {
                grapheme_step(self.text(), self.selection.head, backwards)
            } else if backwards {
                range.start
            } else {
                range.end
            };
            let wrap_end = if self.unterminated_header_end(offset) && !collapse {
                body_to_raw_end || offset != self.selection.head
            } else {
                collapse && offset == self.selection.head && self.wrap_end
            };
            self.move_to(offset, extend)?;
            self.wrap_end = wrap_end;
            Ok(())
        });
        self.vertical_x = None;
        self.text_changed(window);
        self.report(result, cx);
    }

    fn navigate(&mut self, action: &Navigate, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.commit_composition().and_then(|()| {
            let text = self.text();
            let start = self.edit_start(text);
            let head = self.selection.head;
            let offset = match action.target {
                NavigationTarget::Line => {
                    self.geometry
                        .line_target(text, head, self.wrap_end, action.backwards, window)
                }
                NavigationTarget::Document => {
                    Some(if action.backwards { start } else { text.len() })
                }
                NavigationTarget::Word => {
                    Some(start + word_step(&text[start..], head - start, action.backwards))
                }
            };
            if let Some(offset) = offset {
                self.move_to(offset, action.extend)?;
                self.wrap_end = !action.backwards
                    && action.target != NavigationTarget::Document
                    && (start == 0 || !self.unterminated_header_end(offset));
            }
            Ok(())
        });
        self.vertical_x = None;
        self.text_changed(window);
        self.report(result, cx);
    }

    fn vertical(&mut self, backwards: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let result = self.commit_composition().and_then(|()| {
            let row_delta = if backwards { -1 } else { 1 };
            if self.geometry.matches_text(self.text())
                && let Some((offset, x, wrap_end)) = self.geometry.vertical_target_with_affinity(
                    self.selection.head,
                    self.wrap_end,
                    row_delta,
                    self.vertical_x,
                )
            {
                self.move_to(offset, extend)?;
                self.wrap_end = wrap_end;
                self.vertical_x = Some(x);
            }
            Ok(())
        });
        self.text_changed(window);
        self.report(result, cx);
    }

    fn select_all(&mut self, window: &Window, cx: &mut Context<Self>) {
        let result = self.commit_composition().and_then(|()| {
            self.set_selection(Selection {
                anchor: self.edit_start(self.text()),
                head: self.text().len(),
            })
        });
        self.vertical_x = None;
        self.text_changed(window);
        self.report(result, cx);
    }

    fn delete(&mut self, backwards: bool, window: &Window, cx: &mut Context<Self>) {
        let result = self.commit_composition().and_then(|()| {
            let range = selection_range(self.selection);
            let range = if range.is_empty() {
                deletion_range(
                    self.text(),
                    range.start,
                    backwards,
                    self.edit_start(self.text()),
                )
            } else {
                range
            };
            self.replace(range, "", EditKind::Command)
        });
        if result.is_ok() {
            self.suggest_tags();
        }
        self.text_changed(window);
        self.report(result, cx);
    }

    fn delete_to(&mut self, action: &DeleteTo, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.commit_composition().and_then(|()| {
            let text = self.text();
            let start = self.edit_start(text);
            let mut range = selection_range(self.selection);
            if range.is_empty() {
                let head = range.start;
                let target = match action.target {
                    DeleteTarget::Line => {
                        let Some(target) = self.geometry.line_target(
                            text,
                            head,
                            self.wrap_end,
                            action.backwards,
                            window,
                        ) else {
                            return Ok(());
                        };
                        if !action.backwards && target == head {
                            head + match text.as_bytes()[head..] {
                                [b'\r', b'\n', ..] => 2,
                                [b'\n', ..] => 1,
                                _ => 0,
                            }
                        } else {
                            target.max(start)
                        }
                    }
                    DeleteTarget::Word => {
                        start + word_step(&text[start..], head - start, action.backwards)
                    }
                };
                range = head.min(target)..head.max(target);
                if range.is_empty() {
                    return Ok(());
                }
            }
            let snap = |offset, backwards| {
                if GraphemeCursor::new(offset, text.len(), true)
                    .is_boundary(text, 0)
                    .unwrap_or(true)
                {
                    offset
                } else {
                    grapheme_step(text, offset, backwards)
                }
            };
            let range = snap(range.start, true).max(start)..snap(range.end, false);
            self.replace(range, "", EditKind::Command)
        });
        self.text_changed(window);
        self.report(result, cx);
    }

    fn indent(&mut self, outdent: bool, window: &Window, cx: &mut Context<Self>) {
        let result = self.commit_composition().and_then(|()| {
            if self.table_command(tables::Key::Tab { backwards: outdent })? {
                return Ok(());
            }
            let selection = self.selection;
            if !outdent && selection.anchor == selection.head {
                let head = selection.head;
                return self.replace(head..head, "\t", EditKind::Command);
            }
            let text = self.text();
            let (changes, after, end_inclusive) = line_indent(
                text,
                self.edit_start(text),
                selection,
                outdent,
                outdent && self.outdent_end_inclusive,
            );
            if changes.is_empty() {
                self.vault.history()?.break_group();
                return Ok(());
            }
            self.apply(EditKind::Command, &changes, after)?;
            self.outdent_end_inclusive = end_inclusive;
            Ok(())
        });
        self.text_changed(window);
        self.report(result, cx);
    }

    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let range = selection_range(self.display_selection());
        if range.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            self.display_text()[range].to_owned(),
        ));
        true
    }

    fn table_command(&mut self, key: tables::Key) -> io::Result<bool> {
        if self.vim_enabled() {
            return Ok(false);
        }
        self.apply_table_command(tables::command(self.text(), self.selection, key))
    }

    fn apply_table_command(&mut self, command: Option<tables::Command>) -> io::Result<bool> {
        match command {
            Some(tables::Command::Move(caret)) => {
                self.move_to(caret, false)?;
                self.vault.history()?.break_group();
                self.vertical_x = None;
            }
            Some(tables::Command::Edit { range, text, caret }) => {
                self.apply(
                    EditKind::Command,
                    &[Change { range, text: &text }],
                    Selection::caret(caret),
                )?;
            }
            None => return Ok(false),
        }
        Ok(true)
    }

    fn table_shortcut(&mut self, key: tables::Key, window: &Window, cx: &mut Context<Self>) {
        if self.vim_enabled() {
            cx.propagate();
            return;
        }
        let composing = self.composition.is_some();
        if composing
            && tables::command(&self.display_text(), self.display_selection(), key).is_none()
        {
            cx.propagate();
            return;
        }
        let result = self
            .commit_composition()
            .and_then(|()| self.table_command(key));
        if composing && matches!(result, Ok(false)) {
            self.text_changed(window);
            cx.notify();
        }
        if matches!(result, Ok(false)) {
            cx.propagate();
        } else {
            self.text_changed(window);
            self.report(result.map(|_| ()), cx);
        }
    }

    fn enter(&mut self, window: &Window, cx: &mut Context<Self>) {
        let result = self.commit_preedit(true).and_then(|_| {
            if self.table_command(tables::Key::Enter)? {
                return Ok(());
            }
            let range = selection_range(self.selection);
            let separator = self.body_separator(&range, "\n");
            let (edits, caret) = return_edit(self.text(), range, separator);
            let changes: Vec<_> = edits
                .iter()
                .map(|(range, text)| Change {
                    range: range.clone(),
                    text,
                })
                .collect();
            self.apply(EditKind::Command, &changes, Selection::caret(caret))
        });
        self.text_changed(window);
        self.report(result, cx);
    }

    pub(super) fn insert_command(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        let result = self
            .commit_composition()
            .and_then(|()| self.replace(selection_range(self.selection), text, EditKind::Command));
        self.text_changed(window);
        self.report(result, cx);
    }

    fn undo_or_redo(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) {
        if redo && self.composition.is_some() {
            return;
        }
        let result = (|| {
            let history = self.vault.history()?;
            if self.composition.take().is_some() {
                history.break_group();
                return Ok(());
            }
            let edited = if redo { history.redo() } else { history.undo() };
            let selection = history.selection();
            if edited {
                self.advance_revision();
            }
            self.set_selection(selection)
        })();
        self.vertical_x = None;
        self.text_changed(window);
        self.report(result, cx);
    }

    pub(crate) fn render_input_actions(&self, div: Div, cx: &mut Context<Self>) -> Div {
        div.key_context(if self.vim_modal() {
            "NoietsEditor VimModal"
        } else {
            KEY_CONTEXT
        })
        .on_key_down(cx.listener(Self::vim_key_down))
        .on_action(cx.listener(|this, _: &Backspace, window, cx| this.delete(true, window, cx)))
        .on_action(cx.listener(|this, _: &Delete, window, cx| this.delete(false, window, cx)))
        .on_action(cx.listener(Self::delete_to))
        .on_action(cx.listener(|this, _: &Enter, window, cx| {
            if !this.accept_tag(window, cx) {
                this.enter(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &InsertTableColumn, window, cx| {
            this.table_shortcut(tables::Key::InsertColumn, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ExitTable, window, cx| {
            this.table_shortcut(tables::Key::Exit, window, cx)
        }))
        .on_action(cx.listener(|this, _: &Tab, window, cx| {
            if !this.accept_tag(window, cx) {
                this.indent(false, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Outdent, window, cx| this.indent(true, window, cx)))
        .on_action(
            cx.listener(|this, _: &Left, window, cx| this.horizontal(true, false, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &Right, window, cx| this.horizontal(false, false, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &SelectLeft, window, cx| this.horizontal(true, true, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &SelectRight, window, cx| {
                this.horizontal(false, true, window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &Up, window, cx| {
            if !this.step_tag(true, cx) {
                this.vertical(true, false, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Down, window, cx| {
            if !this.step_tag(false, cx) {
                this.vertical(false, false, window, cx);
            }
        }))
        .on_action(
            cx.listener(|this, _: &SelectUp, window, cx| this.vertical(true, true, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &SelectDown, window, cx| this.vertical(false, true, window, cx)),
        )
        .on_action(cx.listener(Self::navigate))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| this.select_all(window, cx)))
        .on_action(cx.listener(|this, _: &Copy, _, cx| {
            this.copy(cx);
        }))
        .on_action(cx.listener(|this, _: &Cut, window, cx| {
            let result = this.commit_composition().and_then(|()| {
                if this.copy(cx) {
                    this.replace(selection_range(this.selection), "", EditKind::Command)?;
                }
                Ok(())
            });
            this.text_changed(window);
            this.report(result, cx);
        }))
        .on_action(cx.listener(|this, _: &Paste, window, cx| {
            if let Some(item) = cx.read_from_clipboard() {
                this.paste_command(item, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo_or_redo(false, window, cx)))
        .on_action(cx.listener(|this, _: &Redo, window, cx| this.undo_or_redo(true, window, cx)))
        .on_action(cx.listener(|this, _: &Save, window, cx| {
            this.save(cx);
            this.text_changed(window);
        }))
        .on_action(cx.listener(|this, _: &CancelComposition, window, cx| {
            if this.composition.take().is_some() {
                this.text_changed(window);
                cx.notify();
            } else if this.tag_menu.take().is_some() {
                cx.notify();
            } else if this.vim_enabled() {
                this.vim_escape(window, cx);
            } else {
                cx.propagate();
            }
        }))
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub(super) fn selection_range(selection: Selection) -> Range<usize> {
    selection.anchor.min(selection.head)..selection.anchor.max(selection.head)
}

fn grapheme_step(text: &str, offset: usize, backwards: bool) -> usize {
    let mut cursor = GraphemeCursor::new(offset, text.len(), true);
    if backwards {
        cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
    } else {
        cursor
            .next_boundary(text, 0)
            .ok()
            .flatten()
            .unwrap_or(text.len())
    }
}

fn word_step(text: &str, offset: usize, backwards: bool) -> usize {
    let target = if backwards {
        let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
        text[..end]
            .unicode_word_indices()
            .rev()
            .map(|(start, _)| start)
            .find(|&start| start < offset)
            .unwrap_or(0)
    } else {
        let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
        text[start..]
            .unicode_word_indices()
            .map(|(index, word)| start + index + word.len())
            .find(|&end| end > offset)
            .unwrap_or(text.len())
    };
    if GraphemeCursor::new(target, text.len(), true)
        .is_boundary(text, 0)
        .unwrap_or(false)
    {
        target
    } else {
        grapheme_step(text, target, target < offset)
    }
}

fn deletion_range(text: &str, offset: usize, backwards: bool, floor: usize) -> Range<usize> {
    let mut cursor = GraphemeCursor::new(offset, text.len(), true);
    let boundary = cursor.is_boundary(text, 0).unwrap_or(true);
    let start = if backwards || !boundary {
        grapheme_step(text, offset, true)
    } else {
        offset
    };
    let end = if !backwards || !boundary {
        grapheme_step(text, offset, false)
    } else {
        offset
    };
    start.max(floor)..end
}

fn line_indent(
    text: &str,
    floor: usize,
    mut selection: Selection,
    outdent: bool,
    end_inclusive: bool,
) -> (Vec<Change<'static>>, Selection, bool) {
    let range = selection_range(selection);
    let first = floor + text[floor..range.start].rfind('\n').map_or(0, |i| i + 1);
    let starts = text[first..range.end]
        .rmatch_indices('\n')
        .map(|(i, _)| first + i + 1)
        .filter(|&start| start < range.end || end_inclusive)
        .chain(std::iter::once(first));
    let mut changes = Vec::new();
    let mut clamped_end = end_inclusive;
    for start in starts {
        let (removed, replacement) = if outdent {
            let leading = &text.as_bytes()[start..];
            let removed = if leading.first() == Some(&b'\t') {
                1
            } else {
                leading
                    .iter()
                    .take(4)
                    .take_while(|&&byte| byte == b' ')
                    .count()
            };
            if removed == 0 {
                continue;
            }
            (removed, "")
        } else {
            (0, "\t")
        };
        let end = start + removed;
        clamped_end |= outdent && start > first && range.end <= end;
        changes.push(Change {
            range: start..end,
            text: replacement,
        });
        for offset in [&mut selection.anchor, &mut selection.head] {
            if *offset >= start {
                *offset = offset.saturating_sub(removed).max(start) + replacement.len();
            }
        }
    }
    (changes, selection, clamped_end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noiets_history::History;

    fn apply_return(history: &mut History) {
        let range = selection_range(history.selection());
        let (edits, caret) = return_edit(history.text(), range, "");
        let changes: Vec<_> = edits
            .iter()
            .map(|(range, text)| Change {
                range: range.clone(),
                text,
            })
            .collect();
        history
            .apply(EditKind::Command, &changes, Selection::caret(caret))
            .unwrap();
    }

    fn return_case(before: &str, after: &str) -> History {
        let start = before.find('|').unwrap();
        let original = before.replacen('|', "", 1);
        let caret = Selection::caret(start);
        let mut history = History::new(original.clone());
        history.set_selection(caret).unwrap();
        apply_return(&mut history);
        let expected = after.replacen('|', "", 1);
        let after_caret = Selection::caret(after.find('|').unwrap());
        assert_eq!(
            (history.text(), history.selection()),
            (expected.as_str(), after_caret)
        );
        assert!(history.undo());
        assert_eq!(
            (history.text(), history.selection()),
            (original.as_str(), caret)
        );
        assert!(!history.can_undo());
        assert!(history.redo());
        assert_eq!(
            (history.text(), history.selection()),
            (expected.as_str(), after_caret)
        );
        history
    }

    #[test]
    fn return_splits_utf8_and_restarts_quoted_tasks_with_local_crlf() {
        return_case(
            "plain\n> - outer\r\n>\t+  [X]\t作品|🙂 tail\r\nend",
            "plain\n> - outer\r\n>\t+  [X]\t作品\r\n>\t+  [ ]\t|🙂 tail\r\nend",
        );
        return_case("one\r\n* word|", "one\r\n* word\r\n* |");
        return_case("- > 1. fi|rst", "- > 1. fi\n  > 2. |rst");
    }

    #[test]
    fn return_preserves_only_current_line_indent_on_unmarked_list_prose() {
        return_case(
            "> - [x] first\n>   wrapped| tail",
            "> - [x] first\n>   wrapped\n| tail",
        );
        return_case(
            "- 1. child\n\n  outer| paragraph",
            "- 1. child\n\n  outer\n  | paragraph",
        );
    }

    #[test]
    fn return_keeps_continuing_empty_items() {
        let mut history = return_case("- outer\n\n\t+|", "- outer\n\n\t+\n\t+ |");
        apply_return(&mut history);
        assert_eq!(history.text(), "- outer\n\n\t+\n\t+ \n\t+ ");
        let mut history = return_case("1) [x] done|", "1) [x] done\n2) [ ] |");
        apply_return(&mut history);
        assert_eq!(history.text(), "1) [x] done\n2) [ ] \n3) [ ] ");
    }

    #[test]
    fn return_renumbers_only_consecutive_siblings_in_the_original_list() {
        return_case(
            "5. fi|rst\n6. second\n   1. child\n   2. child\n\n7. third\n9. gap\n10. unchanged\n\n> 8. different",
            "5. fi\n6. |rst\n7. second\n   1. child\n   2. child\n\n8. third\n9. gap\n10. unchanged\n\n> 8. different",
        );
        return_case(
            "> 1) alpha|\n> 2) beta\n\n2) unrelated\n\n3. different delimiter",
            "> 1) alpha\n> 2) |\n> 3) beta\n\n2) unrelated\n\n3. different delimiter",
        );
        return_case(
            "1. one|\n2. 1. nested\n   2. sibling of nested\n3. three",
            "1. one\n2. |\n3. 1. nested\n   2. sibling of nested\n4. three",
        );
    }

    #[test]
    fn return_preserves_child_nesting_at_an_ordered_marker_rollover() {
        return_case(
            "8. fi|rst\n9. second\n   1. child\n      - grandchild\n10. third\n    continuation",
            "8. fi\n9. |rst\n10. second\n    1. child\n       - grandchild\n11. third\n    continuation",
        );
        return_case(
            "> 9) fi|rst\n>    - child\n> 10) second",
            "> 9) fi\n> 10) |rst\n>     - child\n> 11) second",
        );
        return_case(
            "8. fi|rst\n9. second\n\t1. child\n\t   - grandchild\n10. third",
            "8. fi\n9. |rst\n10. second\n\t 1. child\n\t    - grandchild\n11. third",
        );
        return_case(
            "8. fi|rst\n9. second\n      >\t + child\n10. third",
            "8. fi\n9. |rst\n10. second\n       >  + child\n11. third",
        );
        return_case("999999999. last|", "999999999. last\n999999999. |");
    }

    #[test]
    fn return_preserves_opening_function_when_wider_digits_change_tab_padding() {
        let result = return_case(
            "8. first|\r\n9. \tword\r\n    - child\r\n10. \tunchanged",
            "8. first\r\n9. |\r\n10. word\r\n    - child\r\n11. \tunchanged",
        );
        let view = crate::source::lines(result.text());
        assert_eq!(view[2].kind, crate::source::Block::Body);
        assert_eq!(
            view[3].list_item.as_ref().unwrap().parent,
            Some(view[2].range.start)
        );

        let result = return_case(
            " 8. first|\n 9.\t [x] kept",
            " 8. first\n 9. |\n 10. [x] kept",
        );
        assert!(
            crate::source::lines(result.text())[2]
                .task
                .as_ref()
                .unwrap()
                .done
        );
        return_case("9. \tfi|rst", "9. \tfi\n10. |rst");
        return_case(
            "8. first|\n9.\tword\n\t- child",
            "8. first\n9. |\n10.\tword\n\t- child",
        );
    }

    #[test]
    fn return_keeps_lazy_quoted_text_in_the_new_item() {
        let result = return_case(
            "> 1. first|\r\n> lazy\r\n> 2. second",
            "> 1. first\r\n> 2. |\r\n>    lazy\r\n> 3. second",
        );
        assert!(crate::source::lines(result.text())[3].list_item.is_some());
    }

    #[test]
    fn return_adjusts_child_indent_after_splitting_a_bullet_at_its_end() {
        let result = return_case(
            "-    head|\n        - child",
            "-    head\n-    |\n     - child",
        );
        let view = crate::source::lines(result.text());
        assert_eq!(
            view[2].list_item.as_ref().unwrap().parent,
            Some(view[1].range.start)
        );
    }

    #[test]
    fn return_does_not_duplicate_whitespace_after_an_empty_marker() {
        let mut history = return_case("-|   ", "-\n-|   ");
        apply_return(&mut history);
        assert_eq!(history.text(), "-\n-\n-   ");
        return_case("-  |  ", "-  \n-  |  ");
    }

    #[test]
    fn return_preserves_indent_without_treating_code_metadata_or_pre_marker_as_lists() {
        for (before, after) in [
            ("  |+ text", "  \n  |+ text"),
            ("9|. text", "9\n|. text"),
            ("\tco|de", "\tco\n\t|de"),
            ("\t- co|de", "\t- co\n\t- |de"),
            ("```\n  * co|de\n```", "```\n  * co\n  |de\n```"),
            ("-     co|de", "-     co\n|de"),
            (
                "---\ntags:\n  - t|ag\n---\nbody",
                "---\ntags:\n  - t\n  |ag\n---\nbody",
            ),
            ("  pl|ain", "  pl\n  |ain"),
        ] {
            return_case(before, after);
        }
    }

    #[test]
    fn line_indent_preserves_directed_selection_and_excludes_the_next_line() {
        let text = "é🙂\r\n\r\nβ\r\nlast";
        let before = Selection {
            anchor: text.find("last").unwrap(),
            head: "é".len(),
        };
        let after = Selection {
            anchor: before.anchor + 3,
            head: before.head + 1,
        };
        let mut history = History::new(text.into());
        history.set_selection(before).unwrap();
        let (changes, selection, _) = line_indent(history.text(), 0, before, false, false);
        history
            .apply(EditKind::Command, &changes, selection)
            .unwrap();
        let indented = "\té🙂\r\n\t\r\n\tβ\r\nlast";
        assert_eq!(history.text(), indented);
        assert_eq!(history.selection(), after);
        assert!(history.undo());
        assert_eq!((history.text(), history.selection()), (text, before));
        assert!(!history.can_undo());
        assert!(history.redo());
        assert_eq!((history.text(), history.selection()), (indented, after));
    }

    #[test]
    fn line_outdent_clamps_offsets_and_keeps_the_folded_header() {
        let header = "---\r\n  name: Test\r\n---\r\n";
        let body = "     é\r\n\t\tβ\r\n  γ\r\nplain";
        let text = format!("{header}{body}");
        let floor = header_range(&text).unwrap().end;
        let before = Selection {
            anchor: floor + 2,
            head: text.find('γ').unwrap() - 1,
        };
        let mut history = History::new(text);
        history.set_selection(before).unwrap();
        let (changes, selection, _) = line_indent(history.text(), floor, before, true, false);
        history
            .apply(EditKind::Command, &changes, selection)
            .unwrap();
        assert_eq!(history.text(), format!("{header} é\r\n\tβ\r\nγ\r\nplain"));
        assert_eq!(
            history.selection(),
            Selection {
                anchor: floor,
                head: history.text().find('γ').unwrap(),
            },
        );
        let caret = Selection::caret(history.text().find('β').unwrap());
        history.set_selection(caret).unwrap();
        let (changes, selection, _) = line_indent(history.text(), floor, caret, true, false);
        history
            .apply(EditKind::Command, &changes, selection)
            .unwrap();
        assert_eq!(history.text(), format!("{header} é\r\nβ\r\nγ\r\nplain"));
        assert_eq!(history.selection(), Selection::caret(caret.head - 1));

        for text in ["plain", header, header.trim_end()] {
            let floor = header_range(text).map_or(0, |range| range.end);
            let caret = Selection::caret(text.len());
            let (changes, selection, _) = line_indent(text, floor, caret, true, false);
            assert!(changes.is_empty());
            assert_eq!(selection, caret);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn modified_delete_preserves_graphemes_and_undo_selection() -> gpui::Result<()> {
        use gpui::{AppContext, HeadlessAppContext, NoopTextSystem, px, size};
        use std::{fs, sync::Arc};
        use tempfile::tempdir;

        let root = tempdir()?;
        let cache = tempdir()?;
        let source = "cafe\u{301} 👩‍💻\r\nfin";
        fs::write(root.path().join("note.md"), source)?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("note.md")?;
        let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
        let handle = app.open_window(size(px(500.), px(300.)), |_, cx| {
            cx.new(|cx| Editor::new(vault, cx))
        })?;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        let accent = "cafe".len();
        let emoji = "cafe\u{301} 👩‍".len();
        for (target, backwards, before, after, caret) in [
            (
                DeleteTarget::Word,
                true,
                Selection::caret(accent),
                " 👩‍💻\r\nfin",
                0,
            ),
            (
                DeleteTarget::Word,
                false,
                Selection::caret(accent),
                "caf 👩‍💻\r\nfin",
                3,
            ),
            (
                DeleteTarget::Line,
                true,
                Selection::caret(emoji),
                "\r\nfin",
                0,
            ),
            (
                DeleteTarget::Line,
                false,
                Selection {
                    anchor: emoji,
                    head: accent,
                },
                "caf\r\nfin",
                3,
            ),
        ] {
            handle.update(&mut app, |editor, window, cx| {
                editor.set_selection(before).unwrap();
                editor.delete_to(&DeleteTo { target, backwards }, window, cx);
                assert_eq!(
                    (editor.text(), editor.selection),
                    (after, Selection::caret(caret))
                );
                editor.undo_or_redo(false, window, cx);
                assert_eq!((editor.text(), editor.selection), (source, before));
                assert!(!editor.vault.history().unwrap().can_undo());
            })?;
        }
        Ok(())
    }

    #[test]
    fn backspace_protects_folded_header_and_delete_removes_whole_graphemes() {
        let text = "---\ntitle: Test\n---\ne\u{301}👩‍💻!";
        let body = header_range(text).unwrap().end;
        let accent_end = body + "e\u{301}".len();
        let emoji_end = text.len() - 1;
        assert_eq!(deletion_range(text, body, true, body), body..body);
        assert_eq!(deletion_range(text, body, false, body), body..accent_end);
        assert_eq!(deletion_range(text, body + 1, true, body), body..accent_end);
        assert_eq!(
            deletion_range(text, emoji_end, true, body),
            accent_end..emoji_end
        );
        assert_eq!(grapheme_step(text, accent_end, false), emoji_end);
    }
}
