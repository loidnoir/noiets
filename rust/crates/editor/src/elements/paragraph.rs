use gpui::{Pixels, px};

use crate::{
    EditorTheme,
    presentation::{Face, Style},
};

pub(super) fn line_style() -> Style {
    Style::with_face(Face::Body)
}

pub(super) fn spacing(theme: &EditorTheme) -> (Pixels, Pixels) {
    (px(0.), theme.paragraph_spacing)
}
