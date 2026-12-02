use crate::preview::{PreviewParts, TokenCx};

use crate::{EditorTheme, FontRole, HeadingRole};
use gpui::{FontWeight, Pixels, px};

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

pub(super) fn marker_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    parts.hidden.push(cx.range());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadingAppearance {
    pub size: Pixels,
    pub weight: FontWeight,
    pub spacing_before: Pixels,
    pub spacing_after: Pixels,
}

impl HeadingAppearance {
    pub const LEVEL_DEFAULTS: [Self; 6] = [
        Self::new(24., FontWeight::BOLD, 18.),
        Self::new(20., FontWeight::BOLD, 14.),
        Self::new(18., FontWeight::SEMIBOLD, 10.),
        Self::new(16., FontWeight::SEMIBOLD, 10.),
        Self::new(16., FontWeight::SEMIBOLD, 10.),
        Self::new(16., FontWeight::SEMIBOLD, 10.),
    ];

    const fn new(size: f32, weight: FontWeight, before: f32) -> Self {
        Self {
            size: px(size),
            weight,
            spacing_before: px(before),
            spacing_after: px(8.),
        }
    }
}
