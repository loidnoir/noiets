use std::sync::Arc;

use gpui::{Bounds, ImageId, Pixels, Point, RenderImage, Size, Window, point, px, size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageAppearance {
    pub max_width: Pixels,
    pub max_height: Pixels,
    pub vertical_margin: Pixels,
}

impl Default for ImageAppearance {
    fn default() -> Self {
        Self {
            max_width: px(560.),
            max_height: px(420.),
            vertical_margin: px(8.),
        }
    }
}

pub(crate) struct ImageRow {
    pub bounds: Bounds<Pixels>,
    image: Arc<RenderImage>,
}

impl ImageRow {
    pub fn new(image: Arc<RenderImage>, appearance: ImageAppearance) -> Self {
        let natural = image.size(0);
        let (width, height) = (natural.width.0 as f32, natural.height.0 as f32);
        let scale = 1_f32
            .min(appearance.max_width.as_f32() / width)
            .min(appearance.max_height.as_f32() / height);
        Self::at(
            image,
            point(px(0.), appearance.vertical_margin),
            size(px(width * scale), px(height * scale)),
        )
    }

    pub fn at(image: Arc<RenderImage>, origin: Point<Pixels>, size: Size<Pixels>) -> Self {
        Self {
            bounds: Bounds::new(origin, size),
            image,
        }
    }

    pub fn height(&self) -> Pixels {
        self.bounds.size.height + self.bounds.origin.y * 2.
    }

    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window) -> Option<ImageId> {
        let mut bounds = self.bounds;
        bounds.origin += origin;
        window
            .paint_image(
                bounds,
                bounds,
                Default::default(),
                self.image.clone(),
                0,
                false,
            )
            .err()
            .map(|_| self.image.id)
    }
}
