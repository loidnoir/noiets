use std::ops::Range;

use noiets_history::Selection;
use pulldown_cmark::Alignment;
use unicode_width::UnicodeWidthStr;

use super::Table;

type Edits = Vec<(Range<usize>, String)>;

pub(crate) fn format(text: &str, table: &Table, selection: Selection) -> (Edits, Selection) {
    format_table(text, table, selection).unwrap_or((Vec::new(), selection))
}

fn format_table(text: &str, table: &Table, selection: Selection) -> Option<(Edits, Selection)> {
    let selected = [selection.anchor, selection.head];
    let mut widths = vec![3; table.alignments.len()];
    for (index, row) in table.rows.iter().enumerate() {
        if index == 1 {
            continue;
        }
        widths.resize(widths.len().max(row.cells.len()), 3);
        for ((cell, raw), width) in row
            .cells
            .iter()
            .zip(row.raw_cells(&row.edges(text)))
            .zip(&mut widths)
        {
            let reserved = selected
                .iter()
                .copied()
                .filter(|&pos| pos > cell.end && pos <= raw.end)
                .map(|pos| pos - cell.end)
                .max()
                .unwrap_or(0);
            *width = (*width).max(text[cell.clone()].width().saturating_add(reserved));
        }
    }

    let mut changes = Changes::new(text);
    let mut mapped = [None; 2];
    for (index, row) in table.rows.iter().enumerate() {
        let edges = row.edges(text);
        if !edges.leading {
            changes.replace(edges.start..edges.start, b' ', 0, true)?;
        }
        for (column, (cell, raw)) in row.cells.iter().zip(row.raw_cells(&edges)).enumerate() {
            let width = widths[column];
            let content_start = changes.position(raw.start) + 1;
            let content_len;
            let right_pad;
            let close = column + 1 == row.cells.len() && !edges.trailing;
            if cell.is_empty() {
                content_len = 0;
                right_pad = width + 1;
                changes.padding(raw.clone(), right_pad + 1, close, selected)?;
            } else {
                changes.replace(raw.start..cell.start, b' ', 1, false)?;
                if index == 1 {
                    let alignment = table.alignments[column];
                    let left =
                        usize::from(matches!(alignment, Alignment::Left | Alignment::Center));
                    let right =
                        usize::from(matches!(alignment, Alignment::Right | Alignment::Center));
                    changes.replace(
                        cell.start + left..cell.end - right,
                        b'-',
                        width - left - right,
                        false,
                    )?;
                    content_len = width;
                    right_pad = 1;
                } else {
                    content_len = cell.len();
                    right_pad = width - text[cell.clone()].width() + 1;
                }
                changes.padding(cell.end..raw.end, right_pad, close, selected)?;
            }
            for (pos, mapped) in selected.into_iter().zip(&mut mapped) {
                if raw.start <= pos && pos <= raw.end {
                    *mapped = Some(if pos < cell.start {
                        content_start - 1
                    } else if pos <= cell.end {
                        content_start + (pos - cell.start).min(content_len)
                    } else {
                        content_start + content_len + (pos - cell.end).min(right_pad)
                    });
                }
            }
        }
        if edges.trailing {
            changes.replace(edges.end..row.range.end, b' ', 0, false)?;
        }
    }
    changes.edits.reverse();
    let [anchor, head] = std::array::from_fn(|index| {
        mapped[index].unwrap_or_else(|| map_offset(selected[index], &changes.edits))
    });
    Some((changes.edits, Selection { anchor, head }))
}

fn map_offset(mut pos: usize, edits: &Edits) -> usize {
    for (range, replacement) in edits {
        if pos > range.start {
            pos = range.start + replacement.len() + pos.saturating_sub(range.end);
        }
    }
    pos
}

struct Changes<'a> {
    text: &'a str,
    edits: Edits,
    inserted: usize,
    removed: usize,
    budget: usize,
}

impl<'a> Changes<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            edits: Vec::new(),
            inserted: 0,
            removed: 0,
            budget: 256 * 1024,
        }
    }

    fn position(&self, old: usize) -> usize {
        old + self.inserted - self.removed
    }

    fn padding(
        &mut self,
        range: Range<usize>,
        mut count: usize,
        pipe: bool,
        mut selected: [usize; 2],
    ) -> Option<()> {
        selected.sort_unstable();
        let mut start = range.start;
        for pos in selected {
            if start < pos && pos < range.end {
                let before = (pos - start).min(count);
                self.replace(start..pos, b' ', before, false)?;
                start = pos;
                count -= before;
            }
        }
        self.replace(start..range.end, b' ', count, pipe)
    }

    fn replace(&mut self, range: Range<usize>, fill: u8, count: usize, pipe: bool) -> Option<()> {
        let old = self.text[range.clone()].as_bytes();
        let len = count + usize::from(pipe);
        let new_byte = |index| if index < count { fill } else { b'|' };
        let shared = old.len().min(len);
        let start = (0..shared)
            .find(|&i| old[i] != new_byte(i))
            .unwrap_or(shared);
        if start == old.len() && start == len {
            return Some(());
        }
        let tail = (0..shared - start)
            .find(|&i| old[old.len() - 1 - i] != new_byte(len - 1 - i))
            .unwrap_or(shared - start);
        let added = len - start - tail;
        self.budget = self.budget.checked_sub(added)?;
        let mut replacement = String::with_capacity(added);
        replacement.extend((start..len - tail).map(|i| char::from(new_byte(i))));
        self.inserted += added;
        self.removed += old.len() - start - tail;
        let range = range.start + start..range.end - tail;
        if let Some((previous, content)) = self.edits.last_mut()
            && previous.start == range.start
            && previous.end == range.start
        {
            previous.end = range.end;
            content.push_str(&replacement);
        } else {
            self.edits.push((range, replacement));
        }
        Some(())
    }
}
