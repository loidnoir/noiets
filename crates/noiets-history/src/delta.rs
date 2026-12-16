use crate::Change;
use std::io;

pub(crate) struct Delta<T> {
    pub(crate) start: usize,
    pub(crate) removed: String,
    pub(crate) inserted: T,
}

impl<'a> Delta<&'a str> {
    pub(crate) fn apply(text: &mut String, change: &Change<'a>) -> io::Result<Option<Self>> {
        let removed = text.get(change.range.clone()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid UTF-8 change range")
        })?;
        if removed == change.text {
            return Ok(None);
        }
        let delta = Self {
            start: change.range.start,
            removed: removed.to_owned(),
            inserted: change.text,
        };
        text.replace_range(change.range.clone(), change.text);
        Ok(Some(delta))
    }

    pub(crate) fn take_owned(&mut self) -> Delta<String> {
        Delta {
            start: self.start,
            removed: std::mem::take(&mut self.removed),
            inserted: self.inserted.to_owned(),
        }
    }
}

impl<T: AsRef<str>> Delta<T> {
    pub(crate) fn undo(&self, text: &mut String) {
        text.replace_range(
            self.start..self.start + self.inserted.as_ref().len(),
            &self.removed,
        );
    }
}

impl Delta<String> {
    pub(crate) fn redo(&self, text: &mut String) {
        text.replace_range(self.start..self.start + self.removed.len(), &self.inserted);
    }

    pub(crate) fn append(&mut self, next: &Delta<&str>) -> bool {
        if !self.removed.is_empty()
            || !next.removed.is_empty()
            || self.start + self.inserted.len() != next.start
        {
            return false;
        }
        self.inserted.push_str(next.inserted);
        true
    }
}

pub(crate) fn leaves_text_unchanged(text: &str, before_len: usize, deltas: &[Delta<&str>]) -> bool {
    if deltas.len() < 2 || text.len() != before_len {
        return false;
    }
    let mut len = text.len();
    let mut prefix = len;
    let mut suffix = len;
    for delta in deltas.iter().rev() {
        prefix = prefix.min(delta.start);
        suffix = suffix.min(len - delta.start - delta.inserted.len());
        len = len - delta.inserted.len() + delta.removed.len();
    }
    let changed = &text[prefix..text.len() - suffix];
    let mut original = changed.to_owned();
    for delta in deltas.iter().rev() {
        let at = delta.start - prefix;
        original.replace_range(at..at + delta.inserted.len(), &delta.removed);
    }
    original == changed
}
