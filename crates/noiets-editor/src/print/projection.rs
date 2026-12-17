use std::{borrow::Cow, collections::HashSet, ops::Range};

use crate::{source, table};

pub(super) struct Projection<'a> {
    pub markdown: Cow<'a, str>,
    pub equations: Vec<Equation<'a>>,
}

pub(super) struct Equation<'a> {
    pub marker: Range<usize>,
    pub literal: &'a str,
    pub tex: &'a str,
    pub display: bool,
}

enum Edit<'a> {
    Insert(Cow<'static, str>),
    Math(&'a source::Math),
}

pub(super) fn project(text: &str) -> Projection<'_> {
    let body = source::header_range(text).map_or(0, |header| header.end);
    let mut equations = Vec::new();
    let mut markdown = Cow::Borrowed(&text[body..]);
    if !markdown.contains(['|', '$']) {
        return Projection {
            markdown,
            equations,
        };
    }
    let lines = source::lines(text);
    let mut math = lines.iter().flat_map(|line| &line.math);
    let mut edits = if markdown.contains('|') {
        table_edits(text, body, &lines)
    } else {
        Vec::new()
    };
    edits.extend(
        math.clone()
            .map(|span| (span.range.start, Edit::Math(span))),
    );
    if edits.is_empty() {
        return Projection {
            markdown,
            equations,
        };
    }
    edits.sort_by_key(|(pos, _)| *pos);
    let fence = math.next().map(|_| math_fence(&markdown));
    let mut output = String::with_capacity(markdown.len());
    let mut cursor = body;
    for (pos, edit) in edits {
        if pos < cursor {
            continue;
        }
        output.push_str(&text[cursor..pos]);
        cursor = pos;
        match edit {
            Edit::Insert(insertion) => output.push_str(&insertion),
            Edit::Math(span) => {
                let fence = fence.as_deref().unwrap();
                if output.ends_with('`') {
                    output.push(' ');
                }
                let start = output.len();
                output.push_str(fence);
                output.push('x');
                output.push_str(fence);
                equations.push(Equation {
                    marker: start..output.len(),
                    literal: &text[span.range.clone()],
                    tex: text[span.content.clone()].trim(),
                    display: span.display,
                });
                cursor = span.range.end;
                if text[cursor..].starts_with('`') {
                    output.push(' ');
                }
            }
        }
    }
    output.push_str(&text[cursor..]);
    markdown = Cow::Owned(output);
    Projection {
        markdown,
        equations,
    }
}

fn math_fence(markdown: &str) -> String {
    let used: HashSet<_> = markdown
        .as_bytes()
        .chunk_by(|a, b| (*a == b'`') == (*b == b'`'))
        .filter(|run| run[0] == b'`')
        .flat_map(|run| [run.len(), run.len() - 1])
        .collect();
    "`".repeat((1..).find(|len| !used.contains(len)).unwrap())
}

fn table_edits<'a>(
    text: &str,
    body: usize,
    lines: &[source::SourceLine],
) -> Vec<(usize, Edit<'a>)> {
    let mut edits = Vec::new();
    let mut last_boundary = None;
    for table in table::tables(text, lines) {
        let start = table.rows[0].range.start;
        if start > body
            && last_boundary != Some(start)
            && text[..start]
                .lines()
                .next_back()
                .is_some_and(|line| !line.trim().is_empty())
        {
            edits.push((start, Edit::Insert(Cow::Borrowed("\n"))));
        }
        let width = table.rows.iter().map(|row| row.cells.len()).max().unwrap();
        let extra = width - table.alignments.len();
        for (index, row) in table.rows.iter().enumerate() {
            let mut escaped = false;
            for (offset, byte) in text.as_bytes()[row.range.clone()]
                .iter()
                .copied()
                .enumerate()
            {
                let pos = row.range.start + offset;
                if byte == b'|' && !escaped && row.pipes.binary_search(&pos).is_err() {
                    edits.push((pos, Edit::Insert(Cow::Borrowed("\\"))));
                }
                escaped = byte == b'\\' && !escaped;
            }
            if index < 2 && extra > 0 {
                let end = row.range.start + text[row.range.clone()].trim_ascii_end().len();
                let mut extension = if row.pipes.last() == Some(&(end - 1)) {
                    String::new()
                } else {
                    " |".to_owned()
                };
                extension.push_str(&if index == 0 { "   |" } else { " --- |" }.repeat(extra));
                edits.push((end, Edit::Insert(Cow::Owned(extension))));
            }
        }
        let end = table.rows.last().unwrap().range.end;
        if let Some((_, following)) = text[end..].split_once('\n')
            && following
                .lines()
                .next()
                .is_some_and(|line| !line.trim().is_empty())
        {
            let pos = text.len() - following.len();
            edits.push((pos, Edit::Insert(Cow::Borrowed("\n"))));
            last_boundary = Some(pos);
        }
    }
    edits
}
