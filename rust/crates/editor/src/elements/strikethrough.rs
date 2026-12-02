use gpui::{Pixels, StrikethroughStyle, px};

use crate::presentation::{Ink, Style};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrikethroughAppearance {
    pub thickness: Pixels,
}

impl Default for StrikethroughAppearance {
    fn default() -> Self {
        Self { thickness: px(1.) }
    }
}

pub(crate) fn text_style(
    enabled: bool,
    appearance: StrikethroughAppearance,
) -> Option<StrikethroughStyle> {
    enabled.then_some(StrikethroughStyle {
        color: None,
        thickness: appearance.thickness,
    })
}

pub(super) fn token_style(style: &mut Style) {
    style.strike = true;
    style.ink = Ink::Muted;
}
