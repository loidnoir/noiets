use gpui::{Hsla, Pixels, UnderlineStyle, px};

use crate::presentation::Style;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnderlineAppearance {
    pub thickness: Pixels,
}

impl Default for UnderlineAppearance {
    fn default() -> Self {
        Self { thickness: px(1.) }
    }
}

pub(super) fn token_style(style: &mut Style, italic: bool) {
    style.underline = true;
    style.italic |= italic;
}

pub(crate) fn text_style(
    enabled: bool,
    appearance: UnderlineAppearance,
    color: Hsla,
) -> Option<UnderlineStyle> {
    enabled.then_some(UnderlineStyle {
        color: Some(color),
        thickness: appearance.thickness.max(px(0.)),
        wavy: false,
    })
}
