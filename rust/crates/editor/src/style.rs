use std::{collections::BTreeMap, ops::Range};

use editor_core::LineEdit;
use markdown::{BlockScan, LineKind, StructureId, TokenKind, changed_line_span, line_tokens};

use crate::{
    code::{self, CodeKind},
    preview::{Preview, PreviewOptions},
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
}

impl Default for Document {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl Document {
    pub fn new(text: String) -> Self {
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
                (!matches!(
                    line.kind,
                    LineKind::Code { .. } | LineKind::TableRow | LineKind::TableDelimiterRow
                ))
                .then_some(index)
            })
            .collect();
        Self {
            text,
            scan,
            signature,
            block_runs,
            preview_lines,
        }
    }

    pub fn update(&mut self, text: String, edits: &[LineEdit]) -> Range<usize> {
        let next = Self::new(text);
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
        changed
    }

    pub fn line_count(&self) -> usize {
        self.scan.lines.len()
    }

    pub fn is_code(&self, index: usize) -> bool {
        self.scan.lines.get(index).is_some_and(|line| {
            matches!(
                line.kind,
                LineKind::Code { .. } | LineKind::FenceDelimiter { .. }
            )
        })
    }

    pub fn opens_band(&self, index: usize) -> bool {
        self.is_code(index) && (index == 0 || !self.is_code(index - 1))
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
        let preview = if raw {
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
            code: self.is_code(index),
            opens_band: self.opens_band(index),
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
    pub code: bool,
    pub opens_band: bool,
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
