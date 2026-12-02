use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

pub struct Buffer {
    rope: Rope,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.byte_slice(self.clip_range(range))
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn line_range(&self, line: usize) -> Range<usize> {
        let count = self.line_count();
        if line >= count {
            return self.len()..self.len();
        }
        let end = if line + 1 < count {
            self.rope.line_to_byte(line + 1) - 1
        } else {
            self.len()
        };
        self.rope.line_to_byte(line)..end
    }

    pub fn line_text(&self, line: usize) -> String {
        self.byte_slice(self.line_range(line))
    }

    pub fn offset_to_point(&self, offset: usize) -> Point {
        let offset = self.clip(offset);
        let line = self.line_at_byte(offset);
        Point {
            line,
            column: offset - self.rope.line_to_byte(line),
        }
    }

    pub fn point_to_offset(&self, point: Point) -> usize {
        let range = self.line_range(point.line);
        self.clip(range.start + point.column.min(range.len()))
    }

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.offset_to_utf16_at_char_boundary(self.clip(offset))
    }

    pub(crate) fn offset_to_utf16_at_char_boundary(&self, offset: usize) -> usize {
        self.rope.char_to_utf16_cu(self.rope.byte_to_char(offset))
    }

    pub fn utf16_to_offset(&self, offset: usize) -> usize {
        self.clip(self.utf16_to_char_boundary(offset))
    }

    pub fn utf16_to_char_boundary(&self, offset: usize) -> usize {
        let char_index = self.rope.utf16_cu_to_char(offset.min(self.len_utf16()));
        self.rope.char_to_byte(char_index)
    }

    pub fn len_utf16(&self) -> usize {
        self.rope.len_utf16_cu()
    }

    pub fn clip(&self, offset: usize) -> usize {
        let offset = offset.min(self.len());
        let (chunk, start, _, _) = self.rope.chunk_at_byte(offset);
        let offset = start + chunk.floor_char_boundary(offset - start);
        if self.grapheme_query(offset, GraphemeCursor::is_boundary) {
            offset
        } else {
            self.prev_boundary(offset)
        }
    }

    pub fn prev_grapheme_boundary(&self, offset: usize) -> usize {
        self.prev_boundary(self.clip(offset))
    }

    pub fn next_grapheme_boundary(&self, offset: usize) -> usize {
        self.grapheme_query(self.clip(offset), GraphemeCursor::next_boundary)
            .unwrap_or(self.len())
    }

    pub fn prev_word_boundary(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        for line in (0..=self.line_at_byte(offset)).rev() {
            let start = self.rope.line_to_byte(line);
            if let Some(boundary) = self
                .line_text(line)
                .unicode_word_indices()
                .rev()
                .find_map(|(index, _)| (start + index < offset).then_some(start + index))
            {
                return self.clip(boundary);
            }
        }
        0
    }

    pub fn next_word_boundary(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        for line in self.line_at_byte(offset)..self.line_count() {
            let start = self.rope.line_to_byte(line);
            if let Some(boundary) =
                self.line_text(line)
                    .unicode_word_indices()
                    .find_map(|(index, word)| {
                        let end = start + index + word.len();
                        let end = (end > offset).then(|| self.clip(end))?;
                        (end > offset).then_some(end)
                    })
            {
                return boundary;
            }
        }
        self.len()
    }

    pub(crate) fn word_range_at(&self, offset: usize) -> Range<usize> {
        let mut offset = self.clip(offset);
        let line = self.line_at_byte(offset);
        let start = self.rope.line_to_byte(line);
        if offset == self.len() && offset > start {
            offset = self.prev_boundary(offset);
        }
        for (index, word) in self.line_text(line).unicode_word_indices() {
            let end = start + index + word.len();
            if end <= offset {
                continue;
            }
            let word_start = self.clip(start + index);
            if word_start > offset {
                break;
            }
            let word_end = self.clip(end);
            if offset < word_end {
                return word_start..word_end;
            }
        }
        offset..self.next_grapheme_boundary(offset)
    }

    pub(crate) fn clip_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.clip(range.start);
        start..self.clip(range.end).max(start)
    }

    pub(crate) fn byte_slice(&self, range: Range<usize>) -> String {
        self.rope.byte_slice(range).to_string()
    }

    pub(crate) fn line_at_byte(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset)
    }

    pub(crate) fn replace_bytes(&mut self, range: Range<usize>, text: &str) {
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
    }

    fn prev_boundary(&self, offset: usize) -> usize {
        self.grapheme_query(offset, GraphemeCursor::prev_boundary)
            .unwrap_or(0)
    }

    fn grapheme_query<T>(
        &self,
        offset: usize,
        mut query: impl FnMut(&mut GraphemeCursor, &str, usize) -> Result<T, GraphemeIncomplete>,
    ) -> T {
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        let (mut chunk, mut start, _, _) = self.rope.chunk_at_byte(offset);
        loop {
            match query(&mut cursor, chunk, start) {
                Ok(result) => return result,
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let (context, context_start, _, _) = self.rope.chunk_at_byte(end - 1);
                    cursor.provide_context(&context[..end - context_start], context_start);
                }
                Err(GraphemeIncomplete::NextChunk) => {
                    (chunk, start, _, _) = self.rope.chunk_at_byte(start + chunk.len());
                }
                Err(GraphemeIncomplete::PrevChunk) => {
                    (chunk, start, _, _) = self.rope.chunk_at_byte(start - 1);
                }
                Err(GraphemeIncomplete::InvalidOffset) => unreachable!(),
            }
        }
    }
}
