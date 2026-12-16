use std::{borrow::Cow, cell::OnceCell, iter::Peekable, ops::Range};

use pulldown_cmark::{Alignment, Event, OffsetIter, Options, Parser, Tag};

use crate::source::{Block, SourceLine, header_range};

mod format;
pub(crate) use format::format;

#[derive(Debug)]
pub(crate) struct Table {
    pub rows: Vec<Row>,
    pub alignments: Vec<Alignment>,
}

#[derive(Debug)]
pub(crate) struct Row {
    pub range: Range<usize>,
    pub pipes: Vec<usize>,
    pub cells: Vec<Range<usize>>,
}

const SPACE: [char; 2] = [' ', '\t'];

pub(crate) fn tables(text: &str, lines: &[SourceLine]) -> Vec<Table> {
    let mut tables = Vec::new();
    let markdown = OnceCell::new();
    let mut context = None;
    let mut index = 0;
    while let [line, next, ..] = &lines[index..] {
        index += 1;
        let Some((divider, alignments)) = delimiter(text, next) else {
            continue;
        };
        let Some(row) = content_row(text, line) else {
            continue;
        };
        let edges = row.edges(text);
        let nested_indent = (line.prefix != 0).then_some(edges.start - line.range.start);
        if row.cells.len() != alignments.len()
            || nested_indent
                .is_some_and(|indent| !edges.explicit() || !explicit_at(text, &divider, indent))
        {
            continue;
        }
        let context = context.get_or_insert_with(|| {
            let body = header_range(text).map_or(0, |range| range.end);
            MarkdownContext::new(
                markdown.get_or_init(|| markdown_source(&text[body..])),
                body,
            )
        });
        let Some(start) = context.header_start(&row, &edges, true) else {
            continue;
        };
        let mut rows = vec![row, divider];
        index += 1;
        while let Some(row) = lines.get(index).and_then(|line| content_row(text, line)) {
            if nested_indent.is_some_and(|indent| !explicit_at(text, &row, indent))
                || !context.allows_row(&row, start)
            {
                break;
            }
            rows.push(row);
            index += 1;
        }
        tables.push(Table { rows, alignments });
    }
    tables
}

pub(crate) fn header(text: &str, line: &SourceLine) -> Option<Row> {
    let row = content_row(text, line)?;
    let edges = row.edges(text);
    if !edges.explicit() {
        return None;
    }
    let body = header_range(text).map_or(0, |range| range.end);
    MarkdownContext::new(&markdown_source(&text[body..]), body)
        .header_start(&row, &edges, false)
        .map(|_| row)
}

#[derive(Clone, Copy)]
enum HeaderStart {
    Block,
    Continuation,
}

struct MarkdownContext<'a> {
    markdown: &'a str,
    body: usize,
    events: Peekable<OffsetIter<'a>>,
    opening: Option<(Tag<'a>, Range<usize>)>,
    html_end: usize,
    multiline_inline_end: usize,
    item_end: usize,
}

impl<'a> MarkdownContext<'a> {
    fn new(markdown: &'a str, body: usize) -> Self {
        let options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
        Self {
            markdown,
            body,
            events: Parser::new_ext(markdown, options)
                .into_offset_iter()
                .peekable(),
            opening: None,
            html_end: 0,
            multiline_inline_end: 0,
            item_end: 0,
        }
    }

    fn header_start(&mut self, row: &Row, edges: &Edges, completed: bool) -> Option<HeaderStart> {
        self.advance(row);
        if row.range.start < self.html_end
            || !completed && row.range.start < self.multiline_inline_end
        {
            return None;
        }
        let (tag, range) = self.opening.as_ref()?;
        let paragraph = matches!(tag, Tag::Paragraph);
        if range.start == edges.start {
            return (completed || paragraph).then_some(HeaderStart::Block);
        }
        (edges.leading
            && range.contains(&edges.start)
            && edges.start >= self.item_end
            && row.range.start >= self.multiline_inline_end
            && (paragraph || completed && self.has_thematic_underline(range)))
        .then_some(HeaderStart::Continuation)
    }

    fn has_thematic_underline(&self, range: &Range<usize>) -> bool {
        self.markdown[range.start - self.body..range.end - self.body]
            .lines()
            .next_back()
            .is_some_and(|line| {
                let underline = line.trim_matches(SPACE);
                underline.len() >= 3 && underline.bytes().all(|byte| byte == b'-')
            })
    }

    fn allows_row(&mut self, row: &Row, start: HeaderStart) -> bool {
        self.advance(row);
        row.range.start >= self.html_end
            && (matches!(start, HeaderStart::Block) || row.range.start >= self.multiline_inline_end)
    }

    fn advance(&mut self, row: &Row) {
        while let Some((event, range)) = self
            .events
            .next_if(|(_, range)| self.body + range.start < row.range.end)
        {
            let end = self.body + range.end;
            match event {
                Event::Start(tag @ (Tag::Paragraph | Tag::Heading { .. })) => {
                    self.opening = Some((tag, self.body + range.start..end));
                }
                Event::Start(Tag::Item) => self.item_end = self.item_end.max(end),
                Event::Start(Tag::HtmlBlock) => self.html_end = self.html_end.max(end),
                Event::Code(_)
                | Event::InlineHtml(_)
                | Event::Start(Tag::Link { .. } | Tag::Image { .. })
                    if self.markdown[range.clone()].contains('\n') =>
                {
                    self.multiline_inline_end = self.multiline_inline_end.max(end);
                }
                _ => {}
            }
        }
    }
}

fn markdown_source(text: &str) -> Cow<'_, str> {
    let mut lone_returns = text.match_indices('\r').filter_map(|(offset, _)| {
        (text.as_bytes().get(offset + 1) != Some(&b'\n')).then_some(offset)
    });
    let Some(first) = lone_returns.next() else {
        return Cow::Borrowed(text);
    };
    let mut markdown = text.to_owned();
    for offset in std::iter::once(first).chain(lone_returns) {
        markdown.replace_range(offset..offset + 1, "\x7f");
    }
    Cow::Owned(markdown)
}

fn explicit_at(text: &str, row: &Row, indent: usize) -> bool {
    let edges = row.edges(text);
    edges.explicit() && edges.start - row.range.start == indent
}

fn indent(text: &str) -> Option<usize> {
    let start = text.len() - text.trim_start_matches(SPACE).len();
    (start <= 3 && text.as_bytes()[..start].iter().all(|&b| b == b' ')).then_some(start)
}

fn content_row(text: &str, line: &SourceLine) -> Option<Row> {
    let visible = &text[line.range.clone()];
    let body = line.kind == Block::Body
        || matches!(line.kind, Block::Heading(_))
            && !visible.trim_start_matches(SPACE).starts_with('#');
    if !body
        || line.list_item.is_some()
        || line.quote.is_some()
        || line.rule.is_some()
        || line.in_display_math
        || !visible.contains('|')
    {
        return None;
    }
    let indent = indent(visible)?;
    if line.prefix > indent || starts_ordered_item(&visible[indent..]) {
        return None;
    }
    split_row(text, line, pipes(visible, line.range.start))
}

fn starts_ordered_item(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = bytes
        .iter()
        .take(10)
        .take_while(|b| b.is_ascii_digit())
        .count();
    (1..=9).contains(&digits) && matches!(&bytes[digits..], [b'.' | b')', b' ' | b'\t', ..])
}

fn delimiter(text: &str, line: &SourceLine) -> Option<(Row, Vec<Alignment>)> {
    if matches!(line.kind, Block::Code | Block::Metadata | Block::Quote) {
        return None;
    }
    let visible = &text[line.range.clone()];
    indent(visible)?;
    if !visible.contains('|')
        || !visible
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'|' | b':' | b'-'))
    {
        return None;
    }
    let row = split_row(text, line, pipes(visible, line.range.start))?;
    let alignments = row
        .cells
        .iter()
        .map(|cell| {
            let value = &text[cell.clone()];
            let left = value.starts_with(':');
            let right = value.ends_with(':');
            let core =
                value.get(usize::from(left)..value.len().saturating_sub(usize::from(right)))?;
            (!core.is_empty() && core.bytes().all(|b| b == b'-')).then_some(match (left, right) {
                (false, false) => Alignment::None,
                (true, false) => Alignment::Left,
                (false, true) => Alignment::Right,
                (true, true) => Alignment::Center,
            })
        })
        .collect::<Option<_>>()?;
    Some((row, alignments))
}

fn pipes(visible: &str, offset: usize) -> Vec<usize> {
    let markdown = visible.contains('`').then(|| markdown_source(visible));
    let mut inline_code = markdown.as_ref().map(|source| {
        Parser::new(source)
            .into_offset_iter()
            .filter_map(|(event, range)| matches!(event, Event::Code(_)).then_some(range))
            .peekable()
    });
    let mut separators = Vec::new();
    let mut escaped = false;
    for (index, byte) in visible.bytes().enumerate() {
        if byte == b'|' && !escaped {
            let hidden = inline_code.as_mut().is_some_and(|code| {
                while code.next_if(|span| span.end <= index).is_some() {}
                code.peek().is_some_and(|span| span.contains(&index))
            });
            if !hidden {
                separators.push(offset + index);
            }
        }
        escaped = byte == b'\\' && !escaped;
    }
    separators
}

fn split_row(text: &str, line: &SourceLine, pipes: Vec<usize>) -> Option<Row> {
    if pipes.is_empty() {
        return None;
    }
    let mut row = Row {
        range: line.range.clone(),
        pipes,
        cells: Vec::new(),
    };
    let edges = row.edges(text);
    if edges.leading && edges.trailing && row.pipes.len() == 1 {
        return None;
    }
    row.cells = row
        .raw_cells(&edges)
        .map(|raw| {
            let value = &text[raw.clone()];
            let trimmed = value.trim_matches(SPACE);
            let start = if trimmed.is_empty() {
                raw.start + usize::from(!raw.is_empty())
            } else {
                raw.start + value.len() - value.trim_start_matches(SPACE).len()
            };
            start..start + trimmed.len()
        })
        .collect();
    Some(row)
}

struct Edges {
    start: usize,
    end: usize,
    leading: bool,
    trailing: bool,
}

impl Edges {
    fn explicit(&self) -> bool {
        self.leading && self.trailing
    }
}

impl Row {
    fn edges(&self, text: &str) -> Edges {
        let visible = &text[self.range.clone()];
        let start = self.range.end - visible.trim_start_matches(SPACE).len();
        let end = self.range.start + visible.trim_end_matches(SPACE).len();
        Edges {
            start,
            end,
            leading: self.pipes.first() == Some(&start),
            trailing: self.pipes.last() == end.checked_sub(1).as_ref(),
        }
    }

    fn raw_cells<'a>(&'a self, edges: &Edges) -> impl Iterator<Item = Range<usize>> + 'a {
        let split =
            &self.pipes[usize::from(edges.leading)..self.pipes.len() - usize::from(edges.trailing)];
        let starts = std::iter::once(edges.start + usize::from(edges.leading))
            .chain(split.iter().map(|&pipe| pipe + 1));
        let ends = split
            .iter()
            .copied()
            .chain(std::iter::once(if edges.trailing {
                edges.end - 1
            } else {
                self.range.end
            }));
        starts.zip(ends).map(|(start, end)| start..end)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use noiets_history::{Change, EditKind, History, Selection};

    use super::*;
    use crate::source::lines;

    fn cells<'a>(text: &'a str, row: &Row) -> Vec<&'a str> {
        row.cells.iter().map(|cell| &text[cell.clone()]).collect()
    }

    fn formatted(text: &str, caret: usize) -> (String, Selection) {
        let parsed = tables(text, &lines(text));
        assert_eq!(parsed.len(), 1);
        let (edits, selection) = format(text, &parsed[0], Selection::caret(caret));
        let mut source = text.to_owned();
        let mut boundary = text.len();
        for (range, replacement) in edits {
            assert!(range.end <= boundary);
            boundary = range.start;
            source.replace_range(range, &replacement);
        }
        (source, selection)
    }

    #[test]
    fn parses_source_offsets_without_cutting_inline_code_or_escapes() {
        let text = "intro\r\n\r\n雪 \\| 冬 | `a|b` | Qty\r\n:- | -: | :-:\r\n|  | x | y | extra |\r\nordinary prose\r\n";
        let parsed = tables(text, &lines(text));
        assert_eq!(parsed.len(), 1);
        let table = &parsed[0];
        assert_eq!(
            table.alignments,
            [Alignment::Left, Alignment::Right, Alignment::Center]
        );
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.rows[0].range, 9..text.find("\r\n:-").unwrap());
        assert_eq!(cells(text, &table.rows[0]), ["雪 \\| 冬", "`a|b`", "Qty"]);
        assert_eq!(
            table.rows[0].pipes,
            [
                text.find(" | `").unwrap() + 1,
                text.find(" | Qty").unwrap() + 1
            ]
        );
        assert_eq!(cells(text, &table.rows[2]), ["", "x", "y", "extra"]);
        let empty = table.rows[2].pipes[0] + 2;
        assert_eq!(table.rows[2].cells[0], empty..empty);
    }

    #[test]
    fn recognizes_an_explicit_table_and_draft_header_directly_after_prose() {
        let text = concat!(
            "Résumé | [notes](notes.md)\r\n",
            "| row | `a|b` |\r\n",
            "|---:|---|\r\n",
            "| 0 | scene_006 |\r\n",
            "More samples:\r\n",
            "| Name | `Qty |",
        );
        let view = lines(text);
        let parsed = tables(text, &view);
        assert_eq!(parsed.len(), 1);
        let table = &parsed[0];
        assert_eq!(table.alignments, [Alignment::Right, Alignment::None]);
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.rows[0].range, view[1].range);
        assert_eq!(cells(text, &table.rows[0]), ["row", "`a|b`"]);
        assert_eq!(table.rows[2].range, view[3].range);
        assert_eq!(
            cells(text, &header(text, &view[5]).unwrap()),
            ["Name", "`Qty"]
        );
    }

    #[test]
    fn a_leading_pipe_after_prose_requires_a_matching_delimiter_without_a_trailing_pipe() {
        let text = "Intro\n| A | B\n|---|---|\n| x | y |";
        let view = lines(text);
        assert!(header(text, &view[1]).is_none());
        let parsed = tables(text, &view);
        assert_eq!(parsed.len(), 1);
        assert_eq!(cells(text, &parsed[0].rows[0]), ["A", "B"]);
        assert_eq!(parsed[0].rows.len(), 3);
        let mismatched = text.replacen("|---|---|", "|---|", 1);
        assert!(tables(&mismatched, &lines(&mismatched)).is_empty());
    }

    #[test]
    fn leaves_recognized_display_math_out_of_tables() {
        let text = "$$\n| x | y |\n|---|---|\n$$\n\n| A | B |\n|---|---|";
        let view = lines(text);
        assert!(view[0].math[0].display);
        let parsed = tables(text, &view);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].rows[0].range, view[5].range);
    }

    #[test]
    fn protects_blocks_and_requires_a_real_header() {
        let text = concat!(
            "---\n| m | n |\n|-|-|\n---\n\n",
            "```\n| a | b |\n|-|-|\n```\n\n",
            "    | a | b |\n    |-|-|\n\n",
            "- | a | b |\n  |-|-|\n\n",
            "> | a | b |\n> |-|-|\n\n",
            "a \\| b\n-|-\n\n",
            "| a | b |\n|-|-|-|\n\n",
            "just prose\nline | of prose\n|-|-|\n\n",
            "<div>\n| a | b |\n|-|-|\n</div>\n\n",
            "| Name | Qty |\n|-|-|\n",
        );
        let view = lines(text);
        let parsed = tables(text, &view);
        assert_eq!(parsed.len(), 1);
        assert_eq!(cells(text, &parsed[0].rows[0]), ["Name", "Qty"]);
        assert!(header(text, &view[1]).is_none());
        assert!(header(text, &view[6]).is_none());
        let text = "  | Name | `a|b` |  \r\nName | Qty\r\n| literal \\|\r\n";
        let view = lines(text);
        assert_eq!(
            cells(text, &header(text, &view[0]).unwrap()),
            ["Name", "`a|b`"]
        );
        assert!(header(text, &view[1]).is_none());
        assert!(header(text, &view[2]).is_none());
    }

    #[test]
    fn does_not_split_multiline_literals_or_lazy_quotes_into_tables() {
        for text in [
            "> Quote\n| a | b |\n|-|-|",
            "- List item\n| a | b |\n|-|-|\n\n  More list prose.",
            "Literal `code\n| a | b |\n|-|-|\nend`",
            "[Link label\n| a | b |\n|-|-|\nend](https://example.com)",
            "Intro\n| [label | b |\n|-|-|\nend](https://example.com)",
        ] {
            let view = lines(text);
            assert!(tables(text, &view).is_empty(), "{text:?}");
            assert!(header(text, &view[1]).is_none(), "{text:?}");
        }
    }

    #[test]
    fn stops_before_other_markdown_blocks() {
        for intro in ["", "Intro\n"] {
            for next in ["---", "<div>raw | html\nbody | text\n</div>\n"] {
                let text = format!("{intro}| a | b |\n|-|-|\n| c | d |\n{next}");
                let (out, _) = formatted(&text, intro.len() + 3);
                assert_eq!(
                    out,
                    format!("{intro}| a   | b   |\n| --- | --- |\n| c   | d   |\n{next}")
                );
            }
        }
    }

    #[test]
    fn a_table_after_prose_stops_before_multiline_inline_markup() {
        for next in ["| `a | b |\nend`\n", "| [label | b |\nend](notes.md)\n"] {
            let text = format!("Intro\n| a | b |\n|-|-|\n| c | d |\n{next}");
            let (out, _) = formatted(&text, 10);
            assert_eq!(
                out,
                format!("Intro\n| a   | b   |\n| --- | --- |\n| c   | d   |\n{next}")
            );
        }
    }

    #[test]
    fn stops_before_ordered_list_markers_that_cannot_interrupt_prose() {
        for next in [
            "2. keep | literal",
            "  42)\tkeep | literal",
            "000000002. keep | literal",
        ] {
            let text = format!("|ax|b|\n|---|---|\n{next}");
            assert!(
                Parser::new_ext(&text, Options::ENABLE_TABLES)
                    .any(|event| matches!(event, Event::Start(Tag::List(Some(_)))))
            );
            let (out, _) = formatted(&text, 3);
            assert_eq!(out, format!("| ax  | b   |\n| --- | --- |\n{next}"));
        }
        let text = "|a|b|\n|---|---|\n2.5 | decimal\n1234567890. | ten digits";
        assert_eq!(tables(text, &lines(text))[0].rows.len(), 4);
    }

    #[test]
    fn supplies_physical_cells_when_outer_pipes_are_missing() {
        let text = "| first | second\n- | -\nleft | right |\n| alone |\nno more cells\n";
        let parsed = tables(text, &lines(text));
        assert_eq!(parsed.len(), 1);
        let rows = &parsed[0].rows;
        assert_eq!(rows.len(), 4);
        assert_eq!(cells(text, &rows[0]), ["first", "second"]);
        assert_eq!(cells(text, &rows[2]), ["left", "right"]);
        assert_eq!(cells(text, &rows[3]), ["alone"]);
    }

    #[test]
    fn bounds_padding_growth_for_very_wide_columns() {
        let text = format!("{} | y\n-|-\n{}", "x".repeat(4096), "a|b\n".repeat(128));
        let parsed = tables(&text, &lines(&text));
        assert_eq!(parsed[0].rows.len(), 130);
        assert_eq!(
            format(&text, &parsed[0], Selection::caret(1)),
            (vec![], Selection::caret(1))
        );
    }

    #[test]
    fn aligns_the_indented_harbor_table_after_the_task_list() {
        let text = concat!(
            "- [ ] Come back in the morning and ask about the spoon.\n\n",
            "  | asdasd | asdads |\n",
            "  | :--- | :--- | \n",
            "  | asdads | asdasd |\n",
        );
        let start = text.find("  | asdasd | asdads |").unwrap();
        let (out, _) = formatted(text, start + 5);
        assert_eq!(&out[..start], &text[..start]);
        assert_eq!(
            &out[start..],
            "  | asdasd | asdads |\n  | :----- | :----- |\n  | asdads | asdasd |\n"
        );
    }

    #[test]
    fn formats_display_widths_without_rewriting_content_or_crlf() {
        let text = "名|Qty\r\n:-|-:\r\n👩‍💻 | 2 | bonus\r\n| x|\r\n\r\nplain";
        let caret = text.find("bonus").unwrap() + 2;
        let (out, selection) = formatted(text, caret);
        assert_eq!(
            out,
            "| 名  | Qty |\r\n| :-- | --: |\r\n| 👩‍💻  | 2   | bonus |\r\n| x   |\r\n\r\nplain"
        );
        assert_eq!(selection, Selection::caret(out.find("bonus").unwrap() + 2));
        let parsed = tables(&out, &lines(&out));
        assert_eq!(format(&out, &parsed[0], selection), (vec![], selection));
    }

    #[test]
    fn formats_an_escaped_final_pipe_as_cell_content() {
        let text = "| a | b |\n|-|-|\n| x | end \\|   \n";
        let caret = text.find("\\|").unwrap() + 2;
        let (out, selection) = formatted(text, caret);
        assert_eq!(
            out,
            "| a   | b      |\n| --- | ------ |\n| x   | end \\| |\n"
        );
        assert_eq!(selection, Selection::caret(out.find("\\|").unwrap() + 2));
        let parsed = tables(&out, &lines(&out));
        assert_eq!(cells(&out, &parsed[0].rows[2]), ["x", "end \\|"]);
    }

    #[test]
    fn keeps_bare_returns_inside_their_physical_cells() {
        let text = "| a\rb | `x\r|y` |\r\n|-|-|\r\n";
        let parsed = tables(text, &lines(text));
        assert_eq!(parsed.len(), 1);
        assert_eq!(cells(text, &parsed[0].rows[0]), ["a\rb", "`x\r|y`"]);
        let (out, _) = formatted(text, 3);
        assert!(out.contains("| a\rb "));
        assert!(out.contains("| `x\r|y` |\r\n"));
    }

    #[test]
    fn typing_across_tab_normalization_undoes_in_one_step() {
        let original = "|a\t\t|b|\n|---|---|";
        let mut history = History::new(original.into());
        let initial = Selection::caret(3);
        history.set_selection(initial).unwrap();
        for value in [" ", "x"] {
            let start = history.selection().head;
            let mut typed = history.text().to_owned();
            typed.insert_str(start, value);
            let parsed = tables(&typed, &lines(&typed));
            let (edits, selection) = format(&typed, &parsed[0], Selection::caret(start + 1));
            let mut changes = vec![Change {
                range: start..start,
                text: value,
            }];
            changes.extend(edits.iter().map(|(range, text)| Change {
                range: range.clone(),
                text,
            }));
            history
                .apply(
                    EditKind::Typing(Duration::from_millis(100)),
                    &changes,
                    selection,
                )
                .unwrap();
        }
        assert_eq!(history.text(), "| a  x | b   |\n| ---- | --- |");
        assert_eq!(history.selection(), Selection::caret(6));
        assert!(history.undo());
        assert_eq!(history.text(), original);
        assert_eq!(history.selection(), initial);
        assert!(!history.can_undo());
    }

    #[test]
    fn typing_a_space_only_widens_when_no_padding_would_follow_the_caret() {
        let original = "| ab  | Unit |\n| --- | ---- |";
        let end = original.find("b  |").unwrap() + 1;
        for (start, expected) in [
            (end, original),
            (end + 1, "| ab   | Unit |\n| ---- | ---- |"),
        ] {
            let mut typed = original.to_owned();
            typed.insert(start, ' ');
            let (out, selection) = formatted(&typed, start + 1);
            assert_eq!(out, expected);
            assert_eq!(selection, Selection::caret(start + 1));
            assert_eq!(formatted(&out, selection.head), (out, selection));
        }
    }

    #[test]
    fn typing_spaces_in_padding_keeps_them_available_between_words() {
        let text = "| Keys | Unit |\n| ---- | ---- |\n| a    | x    |";
        let space = text.rfind("a ").unwrap() + 2;
        let (out, selection) = formatted(text, space + 1);
        assert_eq!(out, text);
        assert_eq!(selection, Selection::caret(space + 1));
        let mut typed = out;
        typed.insert(selection.head, 'b');
        let (out, selection) = formatted(&typed, selection.head + 1);
        assert!(out.contains("| a  b |"));
        assert_eq!(selection, Selection::caret(out.find("a  b").unwrap() + 4));
    }
}
