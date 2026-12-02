use std::{collections::BTreeMap, ops::Range, rc::Rc};

use editor_core::LineEdit;
use markdown::{BlockScan, LineKind, StructureId, TokenKind, changed_line_span, line_tokens};

use crate::{
    code::{self, CodeKind},
    images::{image_open_reference, image_reference},
    preview::{Preview, PreviewOptions},
    table::{Table, TableRow},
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
    image_lines: BTreeMap<usize, ImageLine>,
    #[cfg(test)]
    replacement_parses: (usize, usize),
}

struct ImageLine {
    render: Option<String>,
    open: Option<String>,
}

impl ImageLine {
    fn references(&self) -> impl Iterator<Item = &str> {
        self.render
            .iter()
            .chain(
                self.open
                    .iter()
                    .filter(|open| Some(*open) != self.render.as_ref()),
            )
            .map(String::as_str)
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl Document {
    pub fn new(text: String) -> Self {
        let mut doc = Self::scan(text);
        doc.replacements(None, &[]);
        doc
    }

    fn scan(text: String) -> Self {
        let scan = BlockScan::scan(&text);
        let signature = scan.structure_signature();
        let mut block_runs = Vec::with_capacity(scan.lines.len());
        let mut first = 0;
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
            tables: BTreeMap::new(),
            images: BTreeMap::new(),
            image_lines: BTreeMap::new(),
            #[cfg(test)]
            replacement_parses: (0, 0),
        }
    }

    pub fn update(&mut self, text: String, edits: &[LineEdit]) -> (Range<usize>, Vec<usize>) {
        let mut next = Self::scan(text);
        next.images = std::mem::take(&mut self.images);
        next.image_lines = std::mem::take(&mut self.image_lines);
        let mut old_lines: Vec<_> = (0..self.line_count()).map(Some).collect();
        for edit in edits {
            old_lines.splice(
                edit.old_lines.clone(),
                std::iter::repeat_n(None, edit.new_lines.len()),
            );
            let end = if edit.old_lines.len() == edit.new_lines.len() {
                edit.old_lines.end
            } else {
                usize::MAX
            };
            let affected: Vec<_> = next
                .image_lines
                .range(edit.old_lines.start..end)
                .map(|(&index, _)| index)
                .collect();
            let mut shifted = Vec::new();
            for index in affected {
                let image = next.image_lines.remove(&index).unwrap();
                for reference in image.references() {
                    next.remove_image_line(reference, index);
                }
                if index >= edit.old_lines.end {
                    shifted.push((index - edit.old_lines.end + edit.new_lines.end, image));
                }
            }
            for (index, image) in shifted {
                next.insert_image_line(index, image);
            }
        }
        let table_lines = next.replacements(Some(self), &old_lines);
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
        *self = next;
        (changed, table_lines)
    }

    fn replacements(&mut self, previous: Option<&Self>, aligned: &[Option<usize>]) -> Vec<usize> {
        let mut changed = Vec::new();
        let mut first = 0;
        while first < self.line_count() {
            let end = self.block_runs[first].end;
            let old = aligned.get(first).copied().flatten();
            if matches!(
                self.scan.lines[first].kind,
                LineKind::TableRow | LineKind::TableDelimiterRow
            ) {
                let cached = old.and_then(|old| {
                    let table = previous?.tables.get(&old)?;
                    (table.rows.len() == end - first
                        && aligned[first..end]
                            .iter()
                            .copied()
                            .eq((old..old + table.rows.len()).map(Some)))
                    .then_some(table)
                });
                let table = if let Some(table) = cached {
                    table.clone()
                } else {
                    let rows = self.scan.lines[first..end]
                        .iter()
                        .map(|line| {
                            if line.kind == LineKind::TableDelimiterRow {
                                TableRow::Delimiter
                            } else {
                                #[cfg(test)]
                                {
                                    self.replacement_parses.0 += 1;
                                }
                                TableRow::cells(&self.text[line.content_range.clone()])
                            }
                        })
                        .collect();
                    changed.extend(first..end);
                    Rc::new(Table::new(rows))
                };
                self.tables.insert(first, table);
            }
            for index in first..end {
                let line = &self.scan.lines[index];
                let paragraph = line.kind == LineKind::Paragraph;
                let content = line.content_range.clone();
                if let Some(old) = aligned.get(index).copied().flatten()
                    && (previous.unwrap().scan.lines[old].kind == LineKind::Paragraph) == paragraph
                {
                    continue;
                }
                if let Some(image) = self.image_lines.remove(&index) {
                    for reference in image.references() {
                        self.remove_image_line(reference, index);
                    }
                }
                let source = &self.text[content];
                #[cfg(test)]
                if paragraph {
                    self.replacement_parses.1 += 1;
                }
                let image = ImageLine {
                    render: paragraph
                        .then(|| image_reference(source))
                        .flatten()
                        .map(str::to_owned),
                    open: image_open_reference(source).map(str::to_owned),
                };
                if image.render.is_some() || image.open.is_some() {
                    self.insert_image_line(index, image);
                }
            }
            first = end;
        }
        changed
    }

    fn remove_image_line(&mut self, reference: &str, index: usize) {
        let lines = self.images.get_mut(reference).unwrap();
        lines.remove(lines.binary_search(&index).unwrap());
        if lines.is_empty() {
            self.images.remove(reference);
        }
    }

    fn insert_image_line(&mut self, index: usize, image: ImageLine) {
        for reference in image.references() {
            let lines = self.images.entry(reference.to_owned()).or_default();
            lines.insert(lines.binary_search(&index).unwrap_err(), index);
        }
        self.image_lines.insert(index, image);
    }

    pub fn table(&self, index: usize) -> Option<&Rc<Table>> {
        self.tables.get(&self.block_runs[index].start)
    }

    pub fn table_row(&self, index: usize) -> Option<(&Table, usize)> {
        self.table(index)
            .map(|table| (table.as_ref(), index - self.block_runs[index].start))
    }

    pub fn image(&self, index: usize) -> Option<&str> {
        self.image_lines.get(&index)?.render.as_deref()
    }

    pub fn open_image(&self, index: usize) -> Option<&str> {
        self.image_lines.get(&index)?.open.as_deref()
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
