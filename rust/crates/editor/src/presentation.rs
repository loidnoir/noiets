use std::{collections::BTreeMap, ops::Range};

use gpui::{Pixels, px};
use markdown::{Line, line_tokens};

use crate::{
    EditorTheme,
    elements::{
        self,
        code_block::CodeBand,
        syntax::{self, CodeKind},
    },
    preview::Preview,
    shaped::InlineBox,
};

pub(crate) fn build(
    text: &str,
    line: &Line,
    raw: bool,
    code_band: Option<CodeBand>,
    boxes: Vec<InlineBox>,
    theme: Option<&EditorTheme>,
) -> Presentation {
    let start = line.content_range.start;
    let len = line.content_range.len();
    let base = elements::line_style(&line.kind);
    let source = &text[line.content_range.clone()];
    let tokens = line_tokens(text, line);
    let mut preview = if raw {
        Preview::default()
    } else {
        Preview::new(source, start, &line.kind, &tokens)
    };
    if !boxes.is_empty() {
        preview
            .map
            .replacing(boxes.iter().map(|item| item.source.clone()));
    }
    let mut runs = Runs(BTreeMap::from([(0, base)]));
    for token in tokens {
        let range = token.range.start - start..token.range.end - start;
        runs.apply(range, |style| elements::token_style(&token.kind, style));
        syntax::apply_spans(text, token, start, &mut runs);
    }
    elements::line_overrides(&line.kind, start, len, &mut runs);
    for chip in &preview.chips {
        chip.kind.style_text(&mut runs, &chip.range, theme);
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
        code_band,
        column_stop: None,
        boxes,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RunPlacement {
    #[default]
    Baseline,
    CapCentered {
        size_delta: Pixels,
    },
}

impl RunPlacement {
    pub fn size(self, base: Pixels) -> Pixels {
        match self {
            Self::Baseline => base,
            Self::CapCentered { size_delta } => (base + size_delta).clamp(px(1.), base),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub face: Face,
    pub ink: Ink,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub highlight: bool,
    pub placement: RunPlacement,
}

impl Style {
    pub fn with_face(face: Face) -> Self {
        Self {
            face,
            ink: Ink::Text,
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            highlight: false,
            placement: RunPlacement::Baseline,
        }
    }

    pub fn set_face(&mut self, face: Face) {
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
    pub column_stop: Option<ColumnStop>,
    pub boxes: Vec<InlineBox>,
}

#[derive(Clone, Copy)]
pub(crate) struct ColumnStop {
    pub column: usize,
    pub minimum_width: Pixels,
    pub trailing_pad: Pixels,
}

pub(crate) struct Runs(BTreeMap<usize, Style>);

impl Runs {
    fn split(&mut self, at: usize) {
        let style = *self.0.range(..=at).next_back().unwrap().1;
        self.0.entry(at).or_insert(style);
    }

    pub fn apply(&mut self, range: Range<usize>, mut update: impl FnMut(&mut Style)) {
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

#[cfg(test)]
mod tests;
