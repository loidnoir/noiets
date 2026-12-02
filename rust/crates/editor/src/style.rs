use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    rc::Rc,
};

use editor_core::LineEdit;
use markdown::{BlockScan, LineKind, StructureId, TokenKind, changed_line_span, line_tokens};

use crate::{
    code::{self, CodeKind},
    images::image_reference,
    preview::{Preview, PreviewOptions},
    table::Table,
};

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;

pub(crate) struct Document {
    text: String,
    scan: BlockScan,
    signature: Vec<StructureId>,
    block_runs: Vec<Range<usize>>,
    preview_lines: Vec<usize>,
    tables: BTreeMap<usize, Rc<Table>>,
    images: BTreeMap<String, Vec<usize>>,
    image_lines: BTreeMap<usize, String>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl Document {
    pub fn new(text: String) -> Self {
        Self::scan(text, None)
    }

    fn scan(text: String, previous: Option<&Self>) -> Self {
        let scan = BlockScan::scan(&text);
        let signature = scan.structure_signature();
        let mut block_runs = Vec::with_capacity(scan.lines.len());
        let mut first = 0;
        let mut tables = BTreeMap::new();
        let old_tables: HashMap<_, _> = previous
            .into_iter()
            .flat_map(|doc| doc.tables.values())
            .map(|table| (&table.rows, table))
            .collect();
        let mut images = BTreeMap::<String, Vec<usize>>::new();
        let mut image_lines = BTreeMap::new();
        while first < scan.lines.len() {
            let mut end = first + 1;
            use LineKind::{
                Code, FenceDelimiter, MathBlockContent, MathDelimiter, TableDelimiterRow, TableRow,
            };
            let opening = &scan.lines[first].kind;
            while let Some(line) = scan.lines.get(end) {
                match (opening, &line.kind) {
                    (FenceDelimiter { .. }, Code { .. })
                    | (MathDelimiter, MathBlockContent)
                    | (TableRow | TableDelimiterRow, TableRow | TableDelimiterRow) => end += 1,
                    (FenceDelimiter { .. }, FenceDelimiter { .. })
                    | (MathDelimiter, MathDelimiter) => {
                        end += 1;
                        break;
                    }
                    _ => break,
                }
            }
            if matches!(opening, TableRow | TableDelimiterRow) {
                let rows = scan.lines[first..end]
                    .iter()
                    .map(|line| {
                        if line.kind == TableDelimiterRow {
                            crate::table::TableRow::Delimiter
                        } else {
                            crate::table::TableRow::cells(&text[line.content_range.clone()])
                        }
                    })
                    .collect();
                let table = if let Some(table) = old_tables.get(&rows) {
                    Rc::clone(table)
                } else {
                    Rc::new(Table::new(rows))
                };
                tables.insert(first, table);
            }
            if matches!(opening, LineKind::Paragraph)
                && let Some(reference) =
                    image_reference(&text[scan.lines[first].content_range.clone()])
            {
                images.entry(reference.to_owned()).or_default().push(first);
                image_lines.insert(first, reference.to_owned());
            }
            block_runs.extend(std::iter::repeat_n(first..end, end - first));
            first = end;
        }
        let preview_lines = scan
            .lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| {
                (!matches!(line.kind, LineKind::Code { .. })).then_some(index)
            })
            .collect();
        Self {
            text,
            scan,
            signature,
            block_runs,
            preview_lines,
            tables,
            images,
            image_lines,
        }
    }

    pub fn update(&mut self, text: String, edits: &[LineEdit]) -> (Range<usize>, Vec<usize>) {
        let next = Self::scan(text, Some(self));
        let changed = if edits
            .iter()
            .any(|edit| edit.old_lines.len() != edit.new_lines.len())
        {
            let mut aligned: Vec<_> = self.signature.iter().map(Some).collect();
            for edit in edits {
                if edit.old_lines.len() != edit.new_lines.len() {
                    aligned.splice(
                        edit.old_lines.clone(),
                        std::iter::repeat_n(None, edit.new_lines.len()),
                    );
                }
            }
            let aligned: Vec<_> = aligned
                .into_iter()
                .zip(&next.signature)
                .map(|(old, new)| old.unwrap_or(new).clone())
                .collect();
            changed_line_span(&aligned, &next.signature)
        } else {
            changed_line_span(&self.signature, &next.signature)
        };
        let mut table_lines = Vec::new();
        if !next.tables.is_empty() {
            let mut aligned = vec![None; self.line_count()];
            for (&start, table) in &self.tables {
                aligned[start..start + table.rows.len()].fill(Some(Rc::as_ptr(table)));
            }
            for edit in edits {
                if edit.old_lines.len() != edit.new_lines.len() {
                    aligned.splice(
                        edit.old_lines.clone(),
                        std::iter::repeat_n(None, edit.new_lines.len()),
                    );
                }
            }
            for (&start, table) in &next.tables {
                let range = start..start + table.rows.len();
                if aligned[range.clone()]
                    .iter()
                    .any(|old| *old != Some(Rc::as_ptr(table)))
                {
                    table_lines.extend(range);
                }
            }
        }
        *self = next;
        (changed, table_lines)
    }

    pub fn table(&self, index: usize) -> Option<&Rc<Table>> {
        self.tables.get(&self.block_runs[index].start)
    }

    pub fn table_row(&self, index: usize) -> Option<(&Table, usize)> {
        self.table(index)
            .map(|table| (table.as_ref(), index - self.block_runs[index].start))
    }

    pub fn image(&self, index: usize) -> Option<&str> {
        self.image_lines.get(&index).map(String::as_str)
    }

    pub fn image_references(&self) -> impl Iterator<Item = &str> {
        self.images.keys().map(String::as_str)
    }

    pub fn image_lines(&self, reference: &str) -> &[usize] {
        self.images.get(reference).map_or(&[], Vec::as_slice)
    }

    pub fn line_count(&self) -> usize {
        self.scan.lines.len()
    }

    pub fn code_band(&self, index: usize) -> Option<CodeBand> {
        let kind = &self.scan.lines.get(index)?.kind;
        if !matches!(
            kind,
            LineKind::Code { .. } | LineKind::FenceDelimiter { .. }
        ) {
            return None;
        }
        let run = &self.block_runs[index];
        Some(CodeBand {
            top: index == run.start,
            bottom: index + 1 == run.end,
            fence: matches!(kind, LineKind::FenceDelimiter { .. }),
            label: index == run.start
                && matches!(kind, LineKind::FenceDelimiter { language: Some(_) }),
        })
    }

    pub fn active_lines(&self, selection: Range<usize>, options: PreviewOptions) -> Range<usize> {
        if options.always_preview {
            return 0..0;
        }
        if !options.live_preview_enabled {
            return 0..self.line_count();
        }
        let touched = self.scan.line_indices_intersecting(selection);
        self.block_runs[*touched.start()].start..self.block_runs[*touched.end()].end
    }

    pub fn preview_lines(&self, range: Range<usize>) -> &[usize] {
        let start = self
            .preview_lines
            .partition_point(|&index| index < range.start);
        let end = self
            .preview_lines
            .partition_point(|&index| index < range.end);
        &self.preview_lines[start..end]
    }

    pub fn presentation(&self, index: usize, raw: bool) -> Presentation {
        let line = &self.scan.lines[index];
        let start = line.content_range.start;
        let len = line.content_range.len();
        let base = match line.kind {
            LineKind::Heading { level, .. } => Style::with_face(Face::Heading(level)),
            LineKind::Blockquote { .. } => Style {
                ink: Ink::Muted,
                ..Style::with_face(Face::Quote)
            },
            LineKind::Code { .. }
            | LineKind::FenceDelimiter { .. }
            | LineKind::TableRow
            | LineKind::TableDelimiterRow
            | LineKind::FrontmatterContent
            | LineKind::FrontmatterDelimiter => Style::with_face(Face::Code),
            _ => Style::with_face(Face::Body),
        };
        let source = &self.text[line.content_range.clone()];
        let tokens = line_tokens(&self.text, line);
        let preview = if raw || self.image(index).is_some() {
            Preview::default()
        } else {
            Preview::new(source, start, &line.kind, &tokens)
        };
        let mut runs = Runs(BTreeMap::from([(0, base)]));
        for token in tokens {
            let range = token.range.start - start..token.range.end - start;
            runs.apply(range.clone(), |style| match token.kind {
                TokenKind::Bold => style.bold = true,
                TokenKind::Italic => style.italic = true,
                TokenKind::BoldItalic => {
                    style.bold = true;
                    style.italic = true;
                }
                TokenKind::Strikethrough => {
                    style.strike = true;
                    style.ink = Ink::Muted;
                }
                TokenKind::Highlight => style.highlight = true,
                TokenKind::InlineCode | TokenKind::InlineCodeMarker => {
                    style.set_face(Face::Code);
                    style.ink = Ink::Muted;
                }
                TokenKind::LinkText
                | TokenKind::LinkUrl
                | TokenKind::WikiLinkTarget
                | TokenKind::WikiLinkAlias => style.ink = Ink::Accent,
                TokenKind::TagMarker | TokenKind::TagName | TokenKind::CodeContent { .. } => {
                    style.ink = Ink::Text
                }
                TokenKind::MathContent { .. } => {
                    style.ink = Ink::Math;
                    style.italic = true;
                }
                TokenKind::ListMarker { ordered } => {
                    style.set_face(if ordered {
                        Face::Ordered
                    } else {
                        Face::Unordered
                    });
                    style.ink = Ink::Accent;
                }
                TokenKind::TaskMarker { checked } => {
                    style.set_face(Face::Code);
                    style.ink = if checked { Ink::Muted } else { Ink::Accent };
                }
                TokenKind::HeadingText { .. } => {}
                TokenKind::HeadingMarker { .. }
                | TokenKind::EmphasisMarker
                | TokenKind::LinkBracket
                | TokenKind::WikiLinkMarker
                | TokenKind::MathMarker
                | TokenKind::BlockquoteMarker
                | TokenKind::CodeFenceDelimiter
                | TokenKind::FrontmatterDelimiter
                | TokenKind::FrontmatterContent
                | TokenKind::HorizontalRule
                | TokenKind::TablePipe
                | TokenKind::TableDelimiterRow => style.ink = Ink::Muted,
            });
            if let TokenKind::CodeContent {
                language: Some(language),
            } = token.kind
            {
                for span in code::spans(&self.text[token.range], &language) {
                    runs.apply(
                        range.start + span.range.start..range.start + span.range.end,
                        |style| style.ink = Ink::Syntax(span.kind),
                    );
                }
            }
        }
        if let LineKind::ListItem {
            task: Some(task),
            content_start,
            ..
        } = &line.kind
            && task.checked
        {
            runs.apply(content_start - start..len, |style| {
                style.strike = true;
                style.ink = Ink::Muted;
            });
        }
        let mut end = 0;
        let runs = runs
            .finish(len)
            .into_iter()
            .filter_map(|mut run| {
                run.end = preview.map.to_display(run.end);
                let visible = run.end > end;
                end = run.end;
                visible.then_some(run)
            })
            .collect();
        Presentation {
            base: base.face,
            runs,
            text: preview.map.visible_text(source),
            preview,
            code_band: self.code_band(index),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    Body,
    Heading(usize),
    Quote,
    Code,
    Ordered,
    Unordered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    Text,
    Muted,
    Accent,
    Math,
    Syntax(CodeKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub face: Face,
    pub ink: Ink,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub highlight: bool,
}

impl Style {
    fn with_face(face: Face) -> Self {
        Self {
            face,
            ink: Ink::Text,
            bold: false,
            italic: false,
            strike: false,
            highlight: false,
        }
    }

    fn set_face(&mut self, face: Face) {
        self.face = face;
        self.bold = false;
        self.italic = false;
    }
}

pub(crate) struct StyledRun {
    pub end: usize,
    pub style: Style,
}

pub(crate) struct Presentation {
    pub base: Face,
    pub runs: Vec<StyledRun>,
    pub text: String,
    pub preview: Preview,
    pub code_band: Option<CodeBand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CodeBand {
    pub top: bool,
    pub bottom: bool,
    pub fence: bool,
    pub label: bool,
}

struct Runs(BTreeMap<usize, Style>);

impl Runs {
    fn split(&mut self, at: usize) {
        let style = *self.0.range(..=at).next_back().unwrap().1;
        self.0.entry(at).or_insert(style);
    }

    fn apply(&mut self, range: Range<usize>, mut update: impl FnMut(&mut Style)) {
        if !range.is_empty() {
            self.split(range.start);
            self.split(range.end);
            for (_, style) in self.0.range_mut(range) {
                update(style);
            }
        }
    }

    fn finish(self, len: usize) -> Vec<StyledRun> {
        let mut runs = Vec::<StyledRun>::new();
        let mut boundaries = self.0.into_iter().peekable();
        while let Some((start, style)) = boundaries.next() {
            if start >= len {
                break;
            }
            let end = boundaries.peek().map_or(len, |(at, _)| *at);
            if let Some(last) = runs.last_mut()
                && last.style == style
            {
                last.end = end;
            } else {
                runs.push(StyledRun { end, style });
            }
        }
        runs
    }
}
