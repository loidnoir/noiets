use gpui::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};

use crate::ChipAppearance;

pub(crate) fn bounds(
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
