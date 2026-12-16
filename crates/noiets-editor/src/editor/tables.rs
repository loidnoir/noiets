use std::ops::Range;

use noiets_history::{Change, Selection};

use crate::{
    source::lines,
    table::{self, Row, Table},
};

#[cfg(test)]
mod tests;

pub(super) type Edit = (Range<usize>, String);

pub(super) fn formatting(
    text: &str,
    changes: &[Change<'_>],
    selection: Selection,
) -> Option<(Vec<Edit>, Selection)> {
    if changes
        .windows(2)
        .all(|pair| pair[1].range.end <= pair[0].range.start)
        && !changes.iter().any(|change| may_touch_table(text, change))
    {
        return None;
    }

    let mut edited = text.to_owned();
    let mut affected: Vec<(Range<usize>, bool)> = Vec::new();
    for change in changes {
        let removed = edited.get(change.range.clone())?;
        if removed == change.text {
            continue;
        }
        let start = change.range.start;
        let end = start + change.text.len();
        let whole_lines = removed.ends_with('\n') && is_line_start(&edited, start);
        let mut surviving = Vec::new();
        if removed.contains('|') && (whole_lines || !change.text.contains('|')) {
            for table in table::tables(&edited, &lines(&edited)) {
                let range = table_range(&table);
                if range.start < change.range.end && start < range.end {
                    let range = updated_range(range, change);
                    if !range.is_empty() {
                        surviving.push((range, false));
                    }
                }
            }
        }
        for (range, _) in &mut affected {
            *range = updated_range(range.clone(), change);
        }
        affected.extend(surviving);
        affected.push((start..end, whole_lines && change.text.is_empty()));
        edited.replace_range(change.range.clone(), change.text);
    }
    if affected.is_empty()
        || !edited.is_char_boundary(selection.anchor)
        || !edited.is_char_boundary(selection.head)
    {
        return None;
    }

    let mut deltas = Vec::new();
    let mut after = selection;
    for table in table::tables(&edited, &lines(&edited)).iter().rev() {
        let range = table_range(table);
        let touched = affected.iter().any(|(edit, between_rows)| {
            if edit.is_empty() {
                (range.start < edit.start || !between_rows && range.start == edit.start)
                    && edit.start <= range.end
            } else {
                edit.start < range.end && range.start < edit.end
            }
        });
        if touched {
            let (edits, mapped) = table::format(&edited, table, after);
            for (range, replacement) in &edits {
                edited.replace_range(range.clone(), replacement);
            }
            deltas.extend(edits);
            after = mapped;
        }
    }
    (!deltas.is_empty() || after != selection).then_some((deltas, after))
}

fn may_touch_table(text: &str, change: &Change<'_>) -> bool {
    let Some(removed) = text.get(change.range.clone()) else {
        return false;
    };
    removed != change.text
        && (change.text.contains('|')
            || removed.contains('|')
            || text[..change.range.start]
                .rsplit('\n')
                .next()
                .is_some_and(|line| line.contains('|'))
            || text[change.range.end..]
                .split('\n')
                .next()
                .is_some_and(|line| line.contains('|')))
}

fn is_line_start(text: &str, offset: usize) -> bool {
    offset == 0 || text.as_bytes()[offset - 1] == b'\n'
}

pub(super) fn mapped_offset(offset: usize, edits: &[Edit]) -> usize {
    edits.iter().fold(offset, |offset, (range, text)| {
        updated_offset(offset, range, text.len())
    })
}

fn updated_range(range: Range<usize>, change: &Change<'_>) -> Range<usize> {
    updated_offset(range.start, &change.range, change.text.len())
        ..updated_offset(range.end, &change.range, change.text.len())
}

fn updated_offset(offset: usize, range: &Range<usize>, inserted: usize) -> usize {
    if offset <= range.start {
        offset
    } else {
        range.start + inserted + offset.saturating_sub(range.end)
    }
}

fn table_range(table: &Table) -> Range<usize> {
    table.rows[0].range.start..table.rows.last().unwrap().range.end
}

#[derive(Clone, Copy)]
pub(super) enum Key {
    Tab { backwards: bool },
    Enter,
    InsertColumn,
    Exit,
    Vim(char),
}

pub(super) enum Command {
    Move(usize),
    Edit {
        range: Range<usize>,
        text: String,
        caret: usize,
    },
}

pub(super) fn vim_command(text: &str, selection: Selection, direction: char) -> Option<Command> {
    match direction {
        'h' | 'j' | 'k' | 'l' => command(text, selection, Key::Vim(direction)),
        _ => None,
    }
}

pub(super) fn command(text: &str, selection: Selection, key: Key) -> Option<Command> {
    let head = selection.head;
    if matches!(key, Key::Enter) && selection.anchor != head {
        return None;
    }
    let left = text.get(..head)?.rsplit('\n').next()?;
    let right = text.get(head..)?.split('\n').next()?;
    if !left.contains('|') && !right.contains('|') {
        return None;
    }

    let source = lines(text);
    let tables = table::tables(text, &source);
    if let Some((table, index)) = tables.iter().find_map(|table| {
        let index = table
            .rows
            .iter()
            .position(|row| row.range.contains(&head) || row.range.end == head)?;
        let row = &table.rows[index];
        (matches!(key, Key::Exit | Key::Vim(_))
            || (row.range.start..=row.range.end).contains(&selection.anchor))
        .then_some((table, index))
    }) {
        return Some(in_table(text, table, index, head, key));
    }

    if !matches!(key, Key::Enter | Key::Vim('j')) {
        return None;
    }
    let line = source.iter().find(|line| {
        line.range.end == head || matches!(key, Key::Vim('j')) && line.range.contains(&head)
    })?;
    let header = table::header(text, line)?;
    let column = if matches!(key, Key::Vim('j')) {
        column_at(text, &header, head)
    } else {
        0
    };
    let indent = indentation(text, &header);
    let newline = line_break(text, &header);
    let mut added = format!("{newline}{indent}|{}", " --- |".repeat(header.cells.len()));
    let at = header.range.end;
    let caret = at + added.len() + newline.len() + indent.len() + 2 + column * 3;
    added.push_str(newline);
    added.push_str(indent);
    added.push('|');
    added.push_str(&"  |".repeat(header.cells.len()));
    Some(Command::Edit {
        range: at..at,
        text: added,
        caret,
    })
}

fn column_at(text: &str, row: &Row, head: usize) -> usize {
    let leading = row.pipes[0] == row.range.start + indentation(text, row).len();
    row.pipes
        .partition_point(|&pipe| pipe < head)
        .saturating_sub(usize::from(leading))
        .min(row.cells.len() - 1)
}

fn in_table(text: &str, table: &Table, index: usize, head: usize, key: Key) -> Command {
    let last = table.rows.last().unwrap();
    if matches!(key, Key::Exit) {
        return exit(text, last);
    }

    let row = &table.rows[index];
    let column = column_at(text, row, head);
    let editable_row = if index == 1 { 0 } else { index };
    let next_row = if index == 0 { 2 } else { index + 1 };
    let previous_row = if index <= 2 { 0 } else { index - 1 };
    let (row_index, column) = match key {
        Key::Tab { backwards: true } if index == 1 => (previous_row, column),
        Key::Tab { backwards: true } if column > 0 => (index, column - 1),
        Key::Tab { backwards: true } if index == 0 => return Command::Move(head),
        Key::Tab { backwards: true } => (previous_row, table.rows[previous_row].cells.len() - 1),
        Key::Tab { backwards: false } if index == 1 => (next_row, column),
        Key::Tab { backwards: false } if column + 1 < row.cells.len() => (index, column + 1),
        Key::Tab { backwards: false } => (next_row, 0),
        Key::Enter | Key::Vim('j') => (next_row, column),
        Key::Vim('k') if index == 0 => return prepend_row(text, table, column),
        Key::Vim('k') => (previous_row, column),
        Key::Vim('h') if column > 0 => (editable_row, column - 1),
        Key::Vim('h') => return insert_column(text, table, editable_row, ColumnInsert::First),
        Key::Vim('l') if column + 1 < row.cells.len() => (editable_row, column + 1),
        Key::Vim('l') => {
            return insert_column(text, table, editable_row, ColumnInsert::ExtendAfter(column));
        }
        Key::InsertColumn => {
            return insert_column(text, table, editable_row, ColumnInsert::After(column));
        }
        Key::Vim(_) => return Command::Move(head),
        Key::Exit => unreachable!(),
    };
    if let Some(row) = table.rows.get(row_index) {
        let cell = &row.cells[column.min(row.cells.len() - 1)];
        return Command::Move(cell.start);
    }

    let base = if table.rows.len() == 2 {
        &table.rows[0]
    } else {
        last
    };
    let indent = indentation(text, base);
    let newline = line_break(text, last);
    let at = last.range.end;
    let caret = at + newline.len() + indent.len() + 2 + column * 3;
    let cells = table.alignments.len().max(column + 1);
    Command::Edit {
        range: at..at,
        text: format!("{newline}{indent}|{}", "  |".repeat(cells)),
        caret,
    }
}

fn prepend_row(text: &str, table: &Table, column: usize) -> Command {
    let header = &table.rows[0];
    let delimiter = &table.rows[1];
    let range = header.range.start..delimiter.range.end;
    let indent = indentation(text, header);
    let empty = "  |".repeat(header.cells.len());
    let divider = &text[header.range.end..range.end];
    let newline = line_break(text, delimiter);
    let old_header = &text[header.range.clone()];
    Command::Edit {
        caret: range.start + indent.len() + 2 + column * 3,
        range,
        text: format!("{indent}|{empty}{divider}{newline}{old_header}"),
    }
}

enum ColumnInsert {
    First,
    After(usize),
    ExtendAfter(usize),
}

fn insert_column(text: &str, table: &Table, target: usize, insert: ColumnInsert) -> Command {
    let row_only = matches!(insert, ColumnInsert::ExtendAfter(column)
        if table.rows.iter().any(|row| row.cells.len() > column + 1));
    let (range, rows) = if row_only {
        (table.rows[target].range.clone(), target..target + 1)
    } else {
        (table_range(table), 0..table.rows.len())
    };
    let mut updated = String::with_capacity(range.len());
    let mut from = range.start;
    let mut caret = range.start;
    for i in rows {
        let row = &table.rows[i];
        let start = row.range.start + indentation(text, row).len();
        let leading = row.pipes[0] == start;
        let (at, missing_pipe, padding) = match insert {
            ColumnInsert::First => (start, !leading, 0),
            ColumnInsert::ExtendAfter(column) if i > 1 && row.cells.len() <= column => continue,
            ColumnInsert::After(column) | ColumnInsert::ExtendAfter(column) => {
                let border = column.min(row.cells.len() - 1) + usize::from(leading);
                let pipe = row.pipes.get(border);
                (
                    pipe.copied().unwrap_or(row.range.end),
                    pipe.is_none(),
                    (column + 1).saturating_sub(row.cells.len()),
                )
            }
        };
        updated.push_str(&text[from..at]);
        if missing_pipe && !matches!(insert, ColumnInsert::First) {
            updated.push(' ');
        }
        let cell = if i == 1 { "| --- " } else { "|  " };
        for _ in 0..padding {
            updated.push_str(cell);
        }
        if i == target {
            caret = range.start + updated.len() + 2;
        }
        updated.push_str(cell);
        if missing_pipe {
            updated.push('|');
        }
        from = at;
    }
    updated.push_str(&text[from..range.end]);
    Command::Edit {
        range,
        text: updated,
        caret,
    }
}

fn exit(text: &str, last: &Row) -> Command {
    let newline = line_break(text, last);
    let end = last.range.end;
    if end == text.len() {
        return Command::Edit {
            range: end..end,
            text: newline.repeat(2),
            caret: end + 2 * newline.len(),
        };
    }

    let next = end + newline.len();
    let tail = &text[next..];
    let at = if let Some((line, _)) = tail.split_once('\n') {
        if line
            .strip_suffix('\r')
            .unwrap_or(line)
            .trim_matches([' ', '\t'])
            .is_empty()
        {
            return Command::Move(next + line.len() + 1);
        }
        next
    } else if tail.trim_matches([' ', '\t']).is_empty() {
        text.len()
    } else {
        next
    };
    Command::Edit {
        range: at..at,
        text: newline.into(),
        caret: at + newline.len(),
    }
}

fn indentation<'a>(text: &'a str, row: &Row) -> &'a str {
    let line = &text[row.range.clone()];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn line_break(text: &str, row: &Row) -> &'static str {
    if text[row.range.end..].starts_with("\r\n")
        || row.range.end == text.len() && text[..row.range.start].ends_with("\r\n")
    {
        "\r\n"
    } else {
        "\n"
    }
}
