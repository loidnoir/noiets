use crate::preview::{PreviewParts, TokenCx};

use crate::presentation::{Ink, Style};

pub(super) fn token_style(style: &mut Style, bold: bool, italic: bool) {
    if bold {
        style.bold = true;
    }
    if italic {
        style.italic = true;
    }
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn marker_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.range());
}
