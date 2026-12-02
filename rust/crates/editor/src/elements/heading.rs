use crate::{EditorTheme, FontRole, HeadingRole};
use gpui::Pixels;

use crate::presentation::{Face, Ink, Style};

pub(super) fn line_style(level: usize) -> Style {
    Style::with_face(Face::Heading(level))
}

pub(super) fn marker_style(style: &mut Style) {
    style.ink = Ink::Muted;
}

pub(super) fn spacing(theme: &EditorTheme, level: usize) -> (Pixels, Pixels) {
    let heading = role(theme, level);
    (heading.spacing_before, heading.spacing_after)
}

pub(crate) fn font(theme: &EditorTheme, level: usize) -> &FontRole {
    &role(theme, level).font
}

fn role(theme: &EditorTheme, level: usize) -> &HeadingRole {
    &theme.fonts.headings[level - 1]
}
