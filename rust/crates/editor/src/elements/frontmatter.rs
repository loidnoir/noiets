use crate::presentation::{Face, Ink, Style};

pub(super) fn line_style() -> Style {
    Style::with_face(Face::Code)
}

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Muted;
}
