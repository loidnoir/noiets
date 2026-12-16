use crate::{
    cadence::Cadence,
    delta::{Delta, leaves_text_unchanged},
};
use std::{io, ops::Range, time::Duration};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    fn validate(self, text: &str) -> io::Result<()> {
        if text.is_char_boundary(self.anchor) && text.is_char_boundary(self.head) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid UTF-8 selection",
            ))
        }
    }
}

pub struct Change<'a> {
    pub range: Range<usize>,
    pub text: &'a str,
}

pub enum EditKind {
    Typing(Duration),
    Command,
}

pub struct History {
    text: String,
    selection: Selection,
    undo: Vec<Step>,
    redo: Vec<Step>,
    cadence: Cadence,
}

struct Step {
    deltas: Vec<Delta<String>>,
    before: Selection,
    after: Selection,
}

impl History {
    pub fn new(text: String) -> Self {
        Self {
            text,
            selection: Selection::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            cadence: Cadence::default(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn set_selection(&mut self, selection: Selection) -> io::Result<()> {
        selection.validate(&self.text)?;
        if self.selection != selection {
            self.break_group();
            self.selection = selection;
        }
        Ok(())
    }

    pub fn break_group(&mut self) {
        self.cadence.break_group();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.break_group();
        let Some(step) = self.undo.pop() else {
            return false;
        };
        revert(&mut self.text, &step.deltas);
        self.selection = step.before;
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.break_group();
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for delta in &step.deltas {
            delta.redo(&mut self.text);
        }
        self.selection = step.after;
        self.undo.push(step);
        true
    }

    pub fn apply(
        &mut self,
        kind: EditKind,
        changes: &[Change<'_>],
        after: Selection,
    ) -> io::Result<()> {
        let before_len = self.text.len();
        if let [change] = changes {
            let mut delta = Delta::apply(&mut self.text, change)?;
            return self.finish_apply(kind, delta.as_mut_slice(), before_len, after);
        }
        let mut deltas = Vec::new();
        for change in changes {
            match Delta::apply(&mut self.text, change) {
                Ok(Some(delta)) => deltas.push(delta),
                Ok(None) => (),
                Err(error) => {
                    revert(&mut self.text, &deltas);
                    return Err(error);
                }
            }
        }
        self.finish_apply(kind, &mut deltas, before_len, after)
    }

    fn finish_apply(
        &mut self,
        kind: EditKind,
        deltas: &mut [Delta<&str>],
        before_len: usize,
        after: Selection,
    ) -> io::Result<()> {
        if let Err(error) = after.validate(&self.text) {
            revert(&mut self.text, deltas);
            return Err(error);
        }
        let before = self.selection;
        self.selection = after;
        if deltas.is_empty() || leaves_text_unchanged(&self.text, before_len, deltas) {
            if before != after || matches!(kind, EditKind::Command) {
                self.break_group();
            }
            return Ok(());
        }
        let merge = match kind {
            EditKind::Typing(elapsed) if adjacent_typing(deltas, before, after) => {
                if before.anchor != before.head {
                    self.break_group();
                }
                self.cadence.advance(elapsed)
            }
            _ => {
                self.break_group();
                false
            }
        };
        self.redo.clear();
        if merge && let Some(step) = self.undo.last_mut() {
            step.after = after;
            if let [delta] = deltas
                && let Some(last) = step.deltas.last_mut()
                && last.append(delta)
            {
                return Ok(());
            }
            step.deltas.extend(deltas.iter_mut().map(Delta::take_owned));
        } else {
            self.undo.push(Step {
                deltas: deltas.iter_mut().map(Delta::take_owned).collect(),
                before,
                after,
            });
        }
        Ok(())
    }
}

fn revert(text: &mut String, deltas: &[Delta<impl AsRef<str>>]) {
    for delta in deltas.iter().rev() {
        delta.undo(text);
    }
}

fn adjacent_typing(deltas: &[Delta<&str>], before: Selection, after: Selection) -> bool {
    let Some((first, automatic)) = deltas.split_first() else {
        return false;
    };
    if first.inserted.is_empty()
        || first.start != before.anchor.min(before.head)
        || first.start + first.removed.len() != before.anchor.max(before.head)
    {
        return false;
    }
    let mut caret = first.start + first.inserted.len();
    for delta in automatic {
        if caret > delta.start {
            let end = delta.start + delta.removed.len();
            if caret < end {
                return false;
            }
            caret = delta.start + delta.inserted.len() + (caret - end);
        }
    }
    after == Selection::caret(caret)
}
