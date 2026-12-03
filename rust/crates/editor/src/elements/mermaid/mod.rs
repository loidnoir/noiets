pub(super) mod render;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use gpui::{Bounds, Pixels, Size, point, px, size};
use markdown::{Line, LineKind};

use crate::{EditorPalette, EditorTheme, layout::Replacement};

use super::{
    Generator,
    generated::{GeneratedImage, GeneratedKey, GeneratedSource},
    image::CanvasRow,
};

const MAX_SOURCE_BYTES: usize = 16 * 1024;
const FONT_SIZE: Pixels = px(15.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MermaidAppearance {
    pub min_height: Pixels,
    pub max_height: Pixels,
    pub vertical_margin: Pixels,
    pub corner_radius: Pixels,
    pub inner_margin: Pixels,
    pub border_opacity: f32,
}

impl Default for MermaidAppearance {
    fn default() -> Self {
        Self {
            min_height: px(220.),
            max_height: px(540.),
            vertical_margin: px(8.),
            corner_radius: px(6.),
            inner_margin: px(12.),
            border_opacity: 0.5,
        }
    }
}

struct CanvasLayout {
    height: Pixels,
    canvas: Bounds<Pixels>,
    image: Bounds<Pixels>,
}

impl MermaidAppearance {
    fn layout(self, width: Pixels, natural: Size<Pixels>) -> CanvasLayout {
        let min = self.min_height.max(px(0.));
        let max = self.max_height.max(min);
        let margin = self.vertical_margin.max(px(0.));
        let inset = self.inner_margin.max(px(0.));
        let height = (width * (natural.height / natural.width)).clamp(min, max);
        let canvas = Bounds::new(point(px(0.), margin), size(width, height));
        let fit = ((width - inset * 2.).max(px(0.)) / natural.width)
            .min((height - inset * 2.).max(px(0.)) / natural.height)
            .min(1.);
        let image_size = size(natural.width * fit, natural.height * fit);
        let image = Bounds::new(
            canvas.center() - point(image_size.width / 2., image_size.height / 2.),
            image_size,
        );
        CanvasLayout {
            height: height + margin * 2.,
            canvas,
            image,
        }
    }
}

pub(super) fn is_opening(kind: &LineKind) -> bool {
    matches!(kind, LineKind::FenceDelimiter { language: Some(language) } if language.eq_ignore_ascii_case("mermaid"))
}

pub(super) fn source(text: &str, lines: &[Line]) -> Option<GeneratedSource> {
    let [first, body @ ..] = lines else {
        return None;
    };
    if !is_opening(&first.kind) {
        return None;
    }
    let body = if let [body @ .., last] = body
        && matches!(last.kind, LineKind::FenceDelimiter { language: None })
    {
        body
    } else {
        body
    };
    let mut source = String::new();
    for (i, line) in body.iter().enumerate() {
        if source.len() + line.content_range.len() + usize::from(i != 0) > MAX_SOURCE_BYTES {
            return None;
        }
        if i != 0 {
            source.push('\n');
        }
        source.push_str(&text[line.content_range.clone()]);
    }
    (!source.trim().is_empty()).then(|| GeneratedSource {
        source: Arc::from(source),
        producer: Generator::Mermaid,
    })
}

pub(super) fn key(
    source: &GeneratedSource,
    theme: &EditorTheme,
    palette: EditorPalette,
    scale: f32,
) -> GeneratedKey {
    let mut key = GeneratedKey::new(
        source.source.clone(),
        source.producer,
        FONT_SIZE,
        Default::default(),
        scale,
        Default::default(),
    );
    key.family = Some(Arc::from(theme.fonts.body.font.family.as_ref()));
    key.dark = palette.editor_background.l < 0.5;
    key
}

pub(super) fn display(
    draws: bool,
    image: &GeneratedImage,
    width: Pixels,
    appearance: MermaidAppearance,
) -> Replacement {
    if !draws {
        return Replacement::FencePadding {
            height: px(0.),
            indent: px(0.),
        };
    }
    let layout = appearance.layout(width, image.size);
    Replacement::Canvas(CanvasRow::new(
        layout.canvas,
        layout.height,
        layout.image,
        image.image.clone(),
        appearance.corner_radius.max(px(0.)),
        appearance.border_opacity.clamp(0., 1.),
    ))
}
