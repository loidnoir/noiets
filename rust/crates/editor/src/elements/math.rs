use crate::preview::{PreviewParts, TokenCx};

use gpui::Hsla;

use crate::{
    EditorPalette,
    presentation::{Ink, Style},
};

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
