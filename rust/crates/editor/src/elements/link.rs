use crate::preview::{LinkKind, PreviewParts, TokenCx};
use markdown::TokenKind;

use crate::presentation::{Ink, Style};

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Accent;
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn text_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    let closer = cx.tokens[cx.index + 1..].iter().position(|bracket| {
        bracket.kind == TokenKind::LinkBracket
            && bracket.range.start == cx.token().range.end
            && cx.value(bracket) == "]("
    });
    if let Some(url) = closer
        .and_then(|i| cx.tokens.get(cx.index + i + 2))
        .filter(|token| token.kind == TokenKind::LinkUrl)
    {
        parts.link(cx.range(), LinkKind::Url, cx.value(url));
    }
}

pub(super) fn url_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    let token = cx.token();
    if cx.prev().is_some_and(|bracket| {
        bracket.kind == TokenKind::LinkBracket
            && bracket.range.end == token.range.start
            && cx.value(bracket) == "]("
    }) {
        parts.hidden.push(cx.range());
    } else {
        parts.link(cx.range(), LinkKind::Url, cx.value(token));
    }
}

pub(super) fn marker_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.range());
}
