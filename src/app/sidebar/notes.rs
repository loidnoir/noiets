use super::*;
use crate::app::vim::ShellKey;
use std::ops::Range;

#[derive(Default)]
pub(super) struct NoteKeys {
    pub(super) anchor: Option<usize>,
    delete: Option<usize>,
    count: usize,
}

impl NoteKeys {
    pub(super) fn selection(&self, cursor: usize) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        Some(anchor.min(cursor)..anchor.max(cursor) + 1)
    }

    fn take_count(&mut self) -> Option<usize> {
        let before = self.delete.take().unwrap_or(0);
        let after = std::mem::take(&mut self.count);
        (before != 0 || after != 0).then(|| before.max(1) * after.max(1))
    }
}

impl Sidebar {
    pub(in crate::app) fn list_status(&self, window: &Window) -> Option<String> {
        if !self.visible || !self.list_focus.is_focused(window) {
            return None;
        }
        let keys = &self.note_keys;
        let mut label = match self.focused_note().and_then(|row| keys.selection(row)) {
            Some(range) => format!("VISUAL · {}", range.len()),
            None => "LIST · NORMAL".to_owned(),
        };
        if keys.delete.is_some() || keys.count != 0 {
            label.push(' ');
            if let Some(before) = keys.delete {
                if before != 0 {
                    label.push_str(&before.to_string());
                }
                label.push('d');
            }
            if keys.count != 0 {
                label.push_str(&keys.count.to_string());
            }
        }
        Some(label)
    }
}

impl WritingWindow {
    pub(super) fn note_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        if !bar.list_focus.is_focused(window) || self.prompting || bar.location == Location::Trash {
            return;
        }
        let Some(row) = bar.focused_note() else {
            return;
        };
        let key = &event.keystroke;
        let keys = &mut bar.note_keys;
        if key.modifiers.platform || key.modifiers.alt || key.modifiers.control {
            *keys = NoteKeys::default();
            cx.notify();
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let name = key.key.as_str();
        if event.is_held && matches!(name, "v" | "d" | "delete" | "backspace" | "x") {
            return;
        }
        match name {
            "v" => {
                let start = keys.anchor.is_none() && keys.delete.is_none();
                *keys = NoteKeys {
                    anchor: start.then_some(row),
                    ..Default::default()
                };
            }
            "d" if !key.modifiers.shift && keys.anchor.is_none() && keys.delete.is_none() => {
                keys.delete = Some(std::mem::take(&mut keys.count));
            }
            "d" | "delete" | "backspace" | "x" if !key.modifiers.shift => {
                let count = keys.take_count().unwrap_or(1);
                let range = keys
                    .selection(row)
                    .unwrap_or(row..(row + count).min(bar.results.len()));
                self.trash_note_range(range, window, cx);
                return;
            }
            _ if !key.modifiers.shift && name.len() == 1 && name.as_bytes()[0].is_ascii_digit() => {
                let digit = usize::from(name.as_bytes()[0] - b'0');
                keys.count = (keys.count * 10 + digit).min(9999);
            }
            _ => *keys = NoteKeys::default(),
        }
        cx.notify();
    }

    pub(super) fn move_note_cursor(
        &mut self,
        key: ShellKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        let Some(row) = bar.focused_note() else {
            return;
        };
        let deleting = bar.note_keys.delete.is_some();
        let count = bar.note_keys.take_count();
        let last = bar.results.len() - 1;
        let to = match key {
            ShellKey::Down => (row + count.unwrap_or(1)).min(last),
            ShellKey::Up => row.saturating_sub(count.unwrap_or(1)),
            ShellKey::First => count.map_or(0, |n| (n - 1).min(last)),
            ShellKey::Last => count.map_or(last, |n| (n - 1).min(last)),
            _ => return,
        };
        if deleting {
            if to != row || matches!(key, ShellKey::First | ShellKey::Last) {
                self.trash_note_range(row.min(to)..row.max(to) + 1, window, cx);
            }
        } else {
            bar.note_cursor = Some(to);
            bar.notes.scroll_to_item(to, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn trash_note_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        bar.note_keys = NoteKeys::default();
        cx.notify();
        let editor = self.editor.read(cx);
        if self.prompting
            || bar.location == Location::Trash
            || bar.revision != editor.revision()
            || !bar.list_focus.is_focused(window)
        {
            return;
        }
        let Some(indices) = bar.results.get(range) else {
            return;
        };
        let notes = editor.vault().summaries();
        let paths = indices
            .iter()
            .map(|&index| notes[index].note.path.clone())
            .collect();
        self.request_trash_notes(paths, window, cx);
    }
}
