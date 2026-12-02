use std::{fmt::Write, ops::Range};

use editor_core::EditorCore;
use markdown::{BlockScan, LineKind};

use crate::layout::LayoutCache;

struct ReturnEdit {
    range: Range<usize>,
    text: String,
}

fn return_edit(line: &str, line_start: usize, kind: &LineKind, caret: usize) -> ReturnEdit {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut text = String::from("\n");
    if let LineKind::ListItem {
        marker_range,
        ordered,
        task,
        content_start,
    } = kind
        && caret >= *content_start
    {
        let content = content_start - line_start;
        if content == line.len() {
            return ReturnEdit {
                range: line_start..*content_start,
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
            write!(text, "{}{suffix}", number + 1).unwrap();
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
    if core.marked_range().is_some() {
        core.unmark();
        return;
    }
    core.transact(|core| {
        if !core.selection().is_empty() {
            core.insert("");
        }
        let caret = core.selection().head;
        let edit = if let Some((text, line)) = layout.scanned_line_at(core.version(), caret) {
            return_edit(text, line.content_range.start, &line.kind, caret)
        } else {
            let text = core.buffer().text();
            let scan = BlockScan::scan(&text);
            let line = &scan.lines[scan.line_index_containing(caret)];
            return_edit(
                &text[line.content_range.clone()],
                line.content_range.start,
                &line.kind,
                caret,
            )
        };
        core.replace(Some(edit.range), &edit.text);
    });
}

#[cfg(test)]
mod tests;
