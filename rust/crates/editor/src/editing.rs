use std::{fmt::Write, ops::Range};

use editor_core::{EditorCore, Selection};
use markdown::{BlockScan, Line, LineKind};

use crate::layout::LayoutCache;

const MAX_ORDERED_LIST_NUMBER: u32 = 999_999_999;

struct ReturnEdit {
    range: Range<usize>,
    text: String,
}

fn terminator(source: &str, line: &Line) -> &'static str {
    match &source[line.content_range.end..line.range.end] {
        "\r\n" => "\r\n",
        "\n" => "\n",
        _ => {
            let crlf = source.match_indices("\r\n").count();
            let lf = source.bytes().filter(|&b| b == b'\n').count() - crlf;
            if crlf > lf { "\r\n" } else { "\n" }
        }
    }
}

fn return_edit(source: &str, row: &Line, caret: usize) -> ReturnEdit {
    let line_start = row.content_range.start;
    let line = &source[row.content_range.clone()];
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut text = String::from(terminator(source, row));
    if let LineKind::ListItem {
        marker_range,
        ordered,
        task,
        content_start,
    } = &row.kind
        && caret >= *content_start
    {
        let content = content_start - line_start;
        if line[content..].trim_matches([' ', '\t']).is_empty() {
            return ReturnEdit {
                range: line_start..row.content_range.end,
                text: String::new(),
            };
        }
        let start = marker_range.start - line_start;
        let end = marker_range.end - line_start;
        text.push_str(&line[..start]);
        let marker = &line[start..end];
        if *ordered {
            let suffix = marker.trim_start_matches(|ch: char| ch.is_ascii_digit());
            let number = marker[..marker.len() - suffix.len()]
                .parse::<u32>()
                .unwrap();
            write!(
                text,
                "{}{suffix}",
                (number + 1).min(MAX_ORDERED_LIST_NUMBER)
            )
            .unwrap();
        } else {
            text.push_str(marker);
        }
        if let Some(task) = task {
            text.push_str(&line[end..task.range.start - line_start]);
            text.push_str("[ ]");
            text.push_str(&line[task.range.end - line_start..content]);
        } else {
            text.push_str(&line[end..content]);
        }
    } else {
        text.push_str(&line[..indent.min(caret - line_start)]);
    }
    ReturnEdit {
        range: caret..caret,
        text,
    }
}

pub(crate) fn newline(core: &mut EditorCore, layout: &LayoutCache) {
    if let Some(marked) = core.marked_range() {
        let selection = core.selection().range();
        let buffer = core.buffer();
        let start = buffer.clip(marked.start);
        let end = if buffer.clip(marked.end) == marked.end {
            marked.end
        } else {
            buffer.next_grapheme_boundary(marked.end)
        };
        if !selection.is_empty() && start <= selection.start && selection.end <= end {
            core.set_ime_selection(Selection {
                anchor: end,
                head: end,
            });
        }
        core.unmark();
        return;
    }
    core.transact(|core| {
        let selection = core.selection().range();
        let caret = selection.start;
        let edit = if selection.is_empty()
            && let Some((text, line)) = layout.scanned_line_at(core.version(), caret)
        {
            return_edit(text, line, caret)
        } else {
            let mut text = core.buffer().text();
            text.replace_range(selection.clone(), "");
            let scan = BlockScan::scan(&text);
            let line = &scan.lines[scan.line_index_containing(caret)];
            let mut edit = return_edit(&text, line, caret);
            if edit.range.end < caret {
                edit.text.push_str(&text[edit.range.end..caret]);
                edit.range.end = caret;
            }
            edit
        };
        core.replace(
            Some(edit.range.start..edit.range.end + selection.len()),
            &edit.text,
        );
    });
}

#[cfg(test)]
mod tests;
