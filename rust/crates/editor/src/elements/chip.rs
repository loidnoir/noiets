use gpui::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};

use std::ops::Range;

use super::{inline_code, tag};
use crate::{EditorPalette, EditorTheme, TagColourProvider};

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

pub(crate) struct Chip {
    pub range: Range<usize>,
    pub kind: ChipKind,
}

pub(crate) enum ChipKind {
    Tag(String),
    InlineCode,
}

impl ChipKind {
    pub(crate) fn style_text(
        &self,
        runs: &mut crate::presentation::Runs,
        range: &Range<usize>,
        theme: Option<&EditorTheme>,
    ) {
        match self {
            Self::Tag(_) => tag::badge_style(
                runs,
                range.clone(),
                theme.map_or_else(Default::default, |theme| theme.tag_chip),
            ),
            Self::InlineCode => {}
        }
    }

    pub(crate) fn appearance(
        &self,
        theme: &EditorTheme,
        palette: EditorPalette,
        provider: Option<&TagColourProvider>,
    ) -> (ChipAppearance, Hsla) {
        match self {
            Self::Tag(key) => (
                tag::chip_appearance(theme),
                tag::chip_colour(key, palette, theme.tag_chip, provider),
            ),
            Self::InlineCode => (
                inline_code::chip_appearance(theme),
                inline_code::chip_colour(palette),
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn tag(&self) -> Option<&str> {
        match self {
            Self::Tag(key) => Some(key),
            Self::InlineCode => None,
        }
    }
}

pub(crate) fn viewport(
    viewport: Bounds<Pixels>,
    bounds: Bounds<Pixels>,
    theme: &EditorTheme,
) -> Bounds<Pixels> {
    let padding = tag::chip_appearance(theme)
        .horizontal_padding
        .max(inline_code::chip_appearance(theme).horizontal_padding)
        .max(px(0.));
    Bounds::new(
        viewport.origin - point(padding, px(0.)),
        size(viewport.size.width + padding * 2., viewport.size.height),
    )
    .intersect(&bounds)
}

pub(crate) fn prose_bounds(
    rect: Bounds<Pixels>,
    line_spacing: Pixels,
    appearance: ChipAppearance,
) -> Bounds<Pixels> {
    let height =
        (rect.size.height - line_spacing - appearance.height_inset).clamp(px(1.), rect.size.height);
    bounds(
        rect.origin,
        px(0.),
        rect.size.width,
        rect.size.height,
        height,
        appearance,
    )
}

pub(super) fn table_bounds(
    origin: Point<Pixels>,
    left: Pixels,
    width: Pixels,
    row_height: Pixels,
    appearance: ChipAppearance,
) -> Bounds<Pixels> {
    let height = (row_height + appearance.height_inset).max(px(1.));
    bounds(origin, left, width, row_height, height, appearance)
}

fn bounds(
    origin: Point<Pixels>,
    left: Pixels,
    width: Pixels,
    row_height: Pixels,
    height: Pixels,
    appearance: ChipAppearance,
) -> Bounds<Pixels> {
    let padding = appearance.horizontal_padding.max(px(0.));
    Bounds::new(
        origin + point(left - padding, (row_height - height) / 2.),
        size(width.max(px(1.)) + padding * 2., height),
    )
}

pub(crate) fn paint(
    mut bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    color: Hsla,
    radius: Pixels,
    window: &mut Window,
) {
    bounds.origin += origin;
    let mut quad = fill(bounds, color);
    quad.corner_radii = radius.into();
    window.paint_quad(quad);
}
