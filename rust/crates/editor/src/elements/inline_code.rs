use gpui::Hsla;

use super::chip::{Chip, ChipAppearance, ChipKind};
use crate::preview::{PreviewParts, TokenCx};
use crate::{EditorPalette, EditorTheme};

use crate::presentation::{Face, Ink, Style};

pub(super) fn token_style(style: &mut Style) {
    style.set_face(Face::Code);
    style.ink = Ink::Muted;
}

pub(super) fn token_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.chips.push(Chip {
        range: cx.range(),
        kind: ChipKind::InlineCode,
    });
}

pub(super) fn chip_appearance(theme: &EditorTheme) -> ChipAppearance {
    theme.inline_code_chip
}

pub(super) fn chip_colour(palette: EditorPalette) -> Hsla {
    palette.code_background
}

pub(super) fn marker_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.range());
}
