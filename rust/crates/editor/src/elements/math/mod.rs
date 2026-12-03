pub(super) mod render;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use gpui::{Hsla, Pixels, point, px, size};
use markdown::{Line, LineKind, Token, TokenKind, line_tokens};

use super::{
    Generator,
    generated::{GeneratedImage, GeneratedKey, GeneratedLine, GeneratedSource, InlineSource},
    image::ImageRow,
};
use crate::{
    EditorPalette, EditorTheme,
    presentation::{Ink, Style},
    preview::{PreviewParts, TokenCx},
    shaped::InlineBox,
};

const MAX_SOURCE_BYTES: usize = 3072;
const COLLAPSED_HEIGHT: Pixels = px(4.);
const INLINE_DOUBLE_SIZE_DELTA: Pixels = px(1.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathAppearance {
    pub inline_padding: Pixels,
    pub display_size_delta: Pixels,
    pub display_max_width: Pixels,
    pub display_max_height: Pixels,
    pub display_vertical_margin: Pixels,
}

impl Default for MathAppearance {
    fn default() -> Self {
        Self {
            inline_padding: px(3.),
            display_size_delta: px(3.),
            display_max_width: px(640.),
            display_max_height: px(200.),
            display_vertical_margin: px(8.),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MathStyle {
    Inline,
    InlineDouble,
    Display,
}

fn is_display_line(text: &str, line: &Line, tokens: &[Token]) -> bool {
    let [open, content, close] = tokens else {
        return false;
    };
    line.kind == LineKind::Paragraph
        && open.kind == TokenKind::MathMarker
        && content.kind == (TokenKind::MathContent { display: true })
        && close.kind == TokenKind::MathMarker
        && text[line.content_range.start..open.range.start]
            .trim()
            .is_empty()
        && text[close.range.end..line.content_range.end]
            .trim()
            .is_empty()
}

pub(super) fn inline_or_single(text: &str, line: &Line) -> Option<GeneratedLine> {
    let start = line.content_range.start;
    let source = &text[line.content_range.clone()];
    if !matches!(line.kind, LineKind::Paragraph | LineKind::ListItem { .. })
        || !source.contains('$')
    {
        return None;
    }
    let tokens = line_tokens(text, line);
    let mut spans = Vec::new();
    for items in tokens.windows(3) {
        let [open, content, close] = items else {
            continue;
        };
        let TokenKind::MathContent { display } = content.kind else {
            continue;
        };
        if open.kind != TokenKind::MathMarker || close.kind != TokenKind::MathMarker {
            continue;
        }
        let whole_line = display && is_display_line(text, line, &tokens);
        let style = if whole_line {
            MathStyle::Display
        } else if display {
            MathStyle::InlineDouble
        } else {
            MathStyle::Inline
        };
        let latex = &text[content.range.clone()];
        if latex.len() > MAX_SOURCE_BYTES || latex.trim().is_empty() {
            continue;
        }
        let recipe = formula(latex.trim(), style);
        if whole_line {
            return Some(GeneratedLine::Display {
                recipe,
                draws: true,
            });
        }
        spans.push(InlineSource {
            span: open.range.start - start..close.range.end - start,
            recipe,
        });
    }
    (!spans.is_empty()).then_some(GeneratedLine::Inline(spans))
}

pub(super) fn display_block(text: &str, lines: &[Line]) -> Option<GeneratedSource> {
    let [opening, content @ .., closing] = lines else {
        return None;
    };
    if opening.kind != LineKind::MathDelimiter
        || closing.kind != LineKind::MathDelimiter
        || content.is_empty()
    {
        return None;
    }
    let mut latex = String::new();
    for (index, line) in content.iter().enumerate() {
        if latex.len() + line.content_range.len() + usize::from(index > 0) > MAX_SOURCE_BYTES {
            return None;
        }
        if index > 0 {
            latex.push(' ');
        }
        latex.push_str(&text[line.content_range.clone()]);
    }
    let latex = latex.trim();
    (!latex.is_empty()).then(|| formula(latex, MathStyle::Display))
}

fn formula(source: &str, style: MathStyle) -> GeneratedSource {
    GeneratedSource {
        source: Arc::from(source),
        producer: Generator::Math(style),
    }
}

pub(super) fn key(
    source: &GeneratedSource,
    style: MathStyle,
    theme: &EditorTheme,
    palette: EditorPalette,
    scale: f32,
) -> GeneratedKey {
    let appearance = theme.math;
    let base = theme.fonts.body.size;
    let (font, fit) = match style {
        MathStyle::Inline => (base, size(px(0.), px(0.))),
        MathStyle::InlineDouble => (base + INLINE_DOUBLE_SIZE_DELTA, size(px(0.), px(0.))),
        MathStyle::Display => (
            base + appearance.display_size_delta,
            size(
                appearance.display_max_width.max(px(0.)),
                appearance.display_max_height.max(px(0.)),
            ),
        ),
    };
    GeneratedKey::new(
        source.source.clone(),
        source.producer,
        font,
        palette.editor_text,
        scale,
        fit,
    )
}

pub(super) fn inline(
    span: &InlineSource,
    ready: &GeneratedImage,
    appearance: MathAppearance,
) -> InlineBox {
    InlineBox {
        source: span.span.clone(),
        image: ready.image.clone(),
        size: ready.size,
        ascent: ready.baseline,
        padding: appearance.inline_padding.max(px(0.)),
    }
}

pub(super) fn display(
    draws: bool,
    ready: &GeneratedImage,
    appearance: MathAppearance,
) -> crate::layout::Replacement {
    use crate::layout::Replacement;
    if draws {
        Replacement::GeneratedImage(ImageRow::at(
            ready.image.clone(),
            point(px(0.), appearance.display_vertical_margin.max(px(0.))),
            ready.size,
        ))
    } else {
        Replacement::FencePadding {
            height: COLLAPSED_HEIGHT,
            indent: px(0.),
        }
    }
}

pub(super) fn raw_fallback(text: &str, line: &Line) -> bool {
    matches!(
        line.kind,
        LineKind::MathDelimiter | LineKind::MathBlockContent
    ) || (line.kind == LineKind::Paragraph
        && text[line.content_range.clone()]
            .trim_start()
            .starts_with("$$")
        && is_display_line(text, line, &line_tokens(text, line)))
}

pub(crate) fn colour(palette: &EditorPalette) -> Hsla {
    palette.math
}

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Math;
    style.italic = true;
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn marker_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.range());
}
