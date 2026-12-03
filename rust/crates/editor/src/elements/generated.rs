use std::{ops::Range, sync::Arc};

use gpui::{Hsla, Pixels, RenderImage, Rgba, Size};

use super::Generator;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GeneratedKey {
    pub source: Arc<str>,
    pub producer: Generator,
    pub font: u32,
    pub color: [u32; 4],
    pub scale: u32,
    pub fit: [u32; 2],
    pub family: Option<Arc<str>>,
    pub dark: bool,
}

impl GeneratedKey {
    pub fn new(
        source: Arc<str>,
        producer: Generator,
        font: Pixels,
        color: Hsla,
        scale: f32,
        fit: Size<Pixels>,
    ) -> Self {
        let Rgba { r, g, b, a } = color.into();
        Self {
            source,
            producer,
            font: font.as_f32().to_bits(),
            color: [r, g, b, a].map(f32::to_bits),
            scale: scale.to_bits(),
            fit: [fit.width.as_f32().to_bits(), fit.height.as_f32().to_bits()],
            family: None,
            dark: false,
        }
    }
}

#[derive(Clone)]
pub(crate) struct GeneratedImage {
    pub image: Arc<RenderImage>,
    pub size: Size<Pixels>,
    pub baseline: Pixels,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct GeneratedSource {
    pub source: Arc<str>,
    pub producer: Generator,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct InlineSource {
    pub span: Range<usize>,
    pub recipe: GeneratedSource,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum GeneratedLine {
    Inline(Vec<InlineSource>),
    Display {
        recipe: GeneratedSource,
        draws: bool,
    },
}

impl GeneratedLine {
    pub fn recipes(&self) -> impl Iterator<Item = &GeneratedSource> {
        let (inline, display) = match self {
            Self::Inline(spans) => (spans.as_slice(), None),
            Self::Display { recipe, .. } => (&[][..], Some(recipe)),
        };
        inline.iter().map(|span| &span.recipe).chain(display)
    }
}
