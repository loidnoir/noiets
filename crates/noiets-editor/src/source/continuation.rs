use super::{
    Block, ContainerPrefix, SPACE, SourceLine, advance_column, columns, line_index, lines,
};
use std::{borrow::Cow, ops::Range};

type Edit = (Range<usize>, String);

pub(crate) fn return_edit(text: &str, range: Range<usize>, separator: &str) -> (Vec<Edit>, usize) {
    let source = lines(text);
    let index = line_index(&source, range.start);
    let line = &source[index];
    let left = &text[line.range.start..range.start];
    let mut edits = Vec::new();
    let mut inserted = String::from(separator);
    let crlf = text[line.range.end..].starts_with("\r\n")
        || line.range.end == text.len() && text[..line.range.start].ends_with("\r\n")
        || left.ends_with('\r');
    inserted.push_str(if crlf { "\r\n" } else { "\n" });
    if let Some(prefix) = list_continuation(text, &source, index, &range, &mut edits) {
        inserted.push_str(&prefix);
    } else {
        inserted.push_str(leading_space(left));
    }
    let caret = range.start + inserted.len();
    edits.sort_unstable_by_key(|edit| std::cmp::Reverse(edit.0.start));
    edits.push((range, inserted));
    (edits, caret)
}

fn list_continuation(
    text: &str,
    source: &[SourceLine],
    index: usize,
    selection: &Range<usize>,
    edits: &mut Vec<Edit>,
) -> Option<String> {
    let line = &source[index];
    if matches!(line.kind, Block::Code | Block::Metadata) || selection.end > line.range.end {
        return None;
    }
    let (opening, marker_start) = line.item_body?;
    if opening != index {
        return None;
    }
    let mut items = line.items_on_line();
    let item = items.find(|item| item.marker.start == marker_start)?;
    let visible = &text[line.range.clone()];
    let marker = &visible[item.marker.clone()];
    let task = line
        .task
        .as_ref()
        .and_then(|task| task.marker.as_ref())
        .filter(|task| task.start == marker_start);
    let marker_end = task.map_or(item.marker.end, |task| task.end);
    let padding = leading_space(&visible[marker_end..]);
    let empty_opening = marker_end + padding.len() == visible.len();
    let body = if empty_opening {
        marker_end
    } else {
        marker_end + padding.len()
    };
    if selection.start - line.range.start < body {
        return None;
    }

    let ordered = ordered_marker(marker)
        .and_then(|(number, delimiter)| increment(number).map(|next| (number, next, delimiter)));
    let mut prefix = visible[..item.marker.start].to_owned();
    for enclosing in items {
        prefix.replace_range(
            enclosing.marker.clone(),
            &" ".repeat(enclosing.marker.len()),
        );
    }
    if let Some((_, next, delimiter)) = ordered {
        prefix.push_str(&next_number(next, marker.len() - 1));
        prefix.push(delimiter);
    } else {
        prefix.push_str(marker);
    }
    let tail = &text[selection.end..line.range.end];
    let empty = tail.trim_matches(SPACE).is_empty();
    let old_column = columns(0, &visible[..item.marker.end]);
    let new_column = columns(0, &prefix);
    if let Some(task) = task {
        let gap = &visible[item.marker.end..task.end - 3];
        prefix.push_str(&rollover_padding(gap, old_column, new_column));
        prefix.push_str("[ ]");
    }
    let padding = if empty_opening {
        &padding[..(selection.start - line.range.start - marker_end).min(padding.len())]
    } else {
        padding
    };
    let padding = if padding.is_empty() && !(empty && tail.starts_with(SPACE)) {
        " "
    } else {
        padding
    };
    if task.is_none() && !empty {
        prefix.push_str(&rollover_padding(padding, old_column, new_column));
    } else {
        prefix.push_str(padding);
    }

    if index + 1 < item.end_line {
        let moved = format!("{prefix}{tail}");
        shift_continuations(
            text,
            source,
            (index, marker_start),
            index + 1..item.end_line,
            &moved,
            empty,
            edits,
        );
    }
    if let Some((number, _, delimiter)) = ordered {
        let mut expected = number + 1;
        for (sibling_index, line) in source.iter().enumerate().skip(item.end_line) {
            if line.range.start >= item.list_range.end {
                break;
            }
            let Some(sibling) = line
                .items_on_line()
                .find(|sibling| sibling.list_range == item.list_range)
            else {
                continue;
            };
            let visible = &text[line.range.clone()];
            let marker = &visible[sibling.marker.clone()];
            if ordered_marker(marker) != Some((expected, delimiter)) {
                break;
            }
            let Some(next) = increment(expected) else {
                break;
            };
            let mut replaced = sibling.marker.start..sibling.marker.end - 1;
            let mut replacement = next_number(next, replaced.len());
            if replacement.len() != replaced.len() {
                let rest = &visible[sibling.marker.end..];
                let padding = leading_space(rest);
                if rest.len() > padding.len() {
                    let old_column = columns(0, &visible[..sibling.marker.end]);
                    let new_column = old_column + replacement.len() - replaced.len();
                    if let Cow::Owned(normalized) =
                        rollover_padding(padding, old_column, new_column)
                    {
                        replaced.end = sibling.marker.end + padding.len();
                        replacement.push(delimiter);
                        replacement.push_str(&normalized);
                    }
                }
                let mut updated = visible.to_owned();
                updated.replace_range(replaced.clone(), &replacement);
                shift_continuations(
                    text,
                    source,
                    (sibling_index, sibling.marker.start),
                    sibling_index + 1..sibling.end_line,
                    &updated,
                    false,
                    edits,
                );
            }
            edits.push((
                line.range.start + replaced.start..line.range.start + replaced.end,
                replacement,
            ));
            expected = next;
        }
    }
    Some(prefix)
}

fn ordered_marker(marker: &str) -> Option<(u32, char)> {
    let delimiter = match marker.as_bytes().last()? {
        b'.' => '.',
        b')' => ')',
        _ => return None,
    };
    Some((marker[..marker.len() - 1].parse().ok()?, delimiter))
}

fn increment(number: u32) -> Option<u32> {
    (number < 999_999_999).then_some(number + 1)
}

fn next_number(number: u32, width: usize) -> String {
    format!("{number:0width$}")
}

fn leading_space(text: &str) -> &str {
    &text[..text.len() - text.trim_start_matches(SPACE).len()]
}

fn rollover_padding(padding: &str, old_column: usize, new_column: usize) -> Cow<'_, str> {
    if old_column == new_column || !padding.contains('\t') {
        return Cow::Borrowed(padding);
    }
    let old_end = columns(old_column, padding);
    let old_width = old_end - old_column;
    let target = if old_width > 4 {
        new_column + old_width
    } else {
        old_end.max(new_column + 1)
    };
    let Some((kept, spaces)) = padding_suffix(padding, new_column, target) else {
        return Cow::Borrowed(padding);
    };
    Cow::Owned(format!("{}{spaces}", &padding[..kept]))
}

fn shift_continuations(
    text: &str,
    source: &[SourceLine],
    owner: (usize, usize),
    moved: Range<usize>,
    updated: &str,
    empty: bool,
    edits: &mut Vec<Edit>,
) {
    if moved.is_empty() {
        return;
    }
    let (opening, marker) = owner;
    let head = &source[opening];
    let old = &text[head.range.clone()];
    let marker_column = columns(0, &old[..marker]);
    let width = |line: &str| {
        ContainerPrefix {
            byte: marker,
            column: marker_column,
            physical_column: marker_column,
        }
        .open_item(line)
        .1
    };
    let before = width(old);
    let after = width(updated);
    if before == after && !empty {
        return;
    }
    let quotes = head.quote.as_ref().map_or(0, |quote| {
        quote.markers.partition_point(|quote| quote.start < marker)
    });
    let opening_base = quote_base(head, quotes).unwrap();
    let minimum = marker_column + before - indent_column(old, opening_base);
    for line in &source[moved] {
        let Some(base) = quote_base(line, quotes) else {
            continue;
        };
        let visible = &text[line.range.clone()];
        let space = leading_space(&visible[base..]);
        if base + space.len() == visible.len() {
            continue;
        }
        let column = columns(0, &visible[..base]);
        let end = columns(column, space);
        let indent = indent_column(visible, base);
        let target = if end - indent >= minimum {
            end + after - before
        } else if empty && line.item_body == Some(owner) {
            indent + minimum + after - before + usize::from(base > 0 && space.is_empty())
        } else {
            continue;
        };
        if target == end {
            continue;
        }
        resize_indent(edits, line.range.start + base, space, column, target);
        let inner_quotes = line
            .quote
            .iter()
            .flat_map(|quote| quote.markers.iter().skip(quotes));
        for offset in inner_quotes
            .map(|marker| marker.end)
            .chain(line.items_on_line().map(|item| item.marker.end))
        {
            let padding = leading_space(&visible[offset..]);
            if padding.contains('\t') {
                let column = columns(0, &visible[..offset]);
                resize_indent(
                    edits,
                    line.range.start + offset,
                    padding,
                    column + target - end,
                    columns(column, padding) + target - end,
                );
            }
        }
    }
}

fn resize_indent(edits: &mut Vec<Edit>, start: usize, space: &str, column: usize, target: usize) {
    if let Some((kept, spaces)) = padding_suffix(space, column, target) {
        edits.push((start + kept..start + space.len(), spaces));
    }
}

fn padding_suffix(space: &str, mut column: usize, target: usize) -> Option<(usize, String)> {
    if columns(column, space) == target {
        return None;
    }
    let mut kept = 0;
    for byte in space.bytes() {
        let next = advance_column(column, byte);
        if next > target {
            break;
        }
        column = next;
        kept += 1;
    }
    Some((kept, " ".repeat(target - column)))
}

fn indent_column(line: &str, base: usize) -> usize {
    columns(0, &line[..base]) + usize::from(base > 0 && line[base..].starts_with(SPACE))
}

fn quote_base(line: &SourceLine, count: usize) -> Option<usize> {
    if count == 0 {
        return Some(0);
    }
    Some(line.quote.as_ref()?.markers.get(count - 1)?.end)
}

#[cfg(test)]
mod tests {
    use super::return_edit;

    #[test]
    fn return_on_unmarked_physical_lines_inserts_only_newline_and_indent() {
        for (text, prose, expected) in [
            (
                "- [ ] Pack\n  - [ ] Wind cover\nasdasd asdasd\n",
                "asdasd asdasd",
                "\n",
            ),
            (
                "1. first\r\n   still prose\r\n2. second",
                "still prose",
                "\r\n   ",
            ),
        ] {
            let offset = text.find(prose).unwrap() + prose.len();
            assert_eq!(
                return_edit(text, offset..offset, ""),
                (
                    vec![(offset..offset, expected.into())],
                    offset + expected.len()
                ),
            );
        }
    }
}
