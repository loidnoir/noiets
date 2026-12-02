use crate::preview::{LinkKind, PreviewParts, TokenCx};
use markdown::TokenKind;

use crate::presentation::{Ink, Style};

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Accent;
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn token_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    let range = cx.range();
    let target = cx.value(cx.token());
    if cx
        .next()
        .is_some_and(|marker| marker.kind == TokenKind::WikiLinkMarker && cx.value(marker) == "|")
    {
        parts.hidden.push(range);
        if let Some(alias) = cx
            .tokens
            .get(cx.index + 2)
            .filter(|alias| alias.kind == TokenKind::WikiLinkAlias)
        {
            parts.link(cx.line.local(&alias.range), LinkKind::Wiki, target);
        }
    } else {
        parts.link(range, LinkKind::Wiki, target);
    }
}

pub(super) fn marker_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.range());
}
