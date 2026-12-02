use gpui::{Pixels, px};

use crate::preview::{Chip, PreviewParts, TokenCx};

use crate::presentation::{Face, Ink, Style};

pub(super) fn token_style(style: &mut Style) {
    style.set_face(Face::Code);
    style.ink = Ink::Muted;
}

pub(super) fn token_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.chips.push(Chip {
        range: cx.range(),
        tag: None,
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipAppearance {
    pub corner_radius: Pixels,
    pub horizontal_padding: Pixels,
    pub height_inset: Pixels,
}

impl Default for ChipAppearance {
    fn default() -> Self {
        Self {
            corner_radius: px(2.),
            horizontal_padding: px(1.),
            height_inset: px(3.),
        }
    }
}
