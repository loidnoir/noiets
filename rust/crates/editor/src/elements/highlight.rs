use gpui::Hsla;

use crate::{EditorPalette, presentation::Style};

pub(super) fn token_style(style: &mut Style) {
    style.highlight = true;
}

pub(crate) fn background(enabled: bool, palette: &EditorPalette) -> Option<Hsla> {
    enabled.then_some(palette.highlight_background)
}
