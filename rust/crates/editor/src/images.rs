use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    App, Asset, Bounds, Context, ImageAssetLoader, Pixels, Point, RenderImage, Resource, Window,
    point, px, size,
};
use markdown::{TokenKind, inline_tokens};

use crate::{Editor, table::whitespace};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageSource {
    Local(PathBuf),
    Remote(String),
}

pub type ImageResolver = Arc<dyn Fn(&str) -> Option<ImageSource> + Send + Sync>;

pub(crate) fn image_reference(line: &str) -> Option<&str> {
    let content = line.trim_matches(whitespace);
    if let Some(reference) = content
        .strip_prefix("![[")
        .and_then(|s| s.strip_suffix("]]"))
    {
        let reference = reference.trim_matches(whitespace);
        let ext = Path::new(reference)
            .extension()?
            .to_str()?
            .to_ascii_lowercase();
        return matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "heic" | "webp" | "tiff" | "bmp"
        )
        .then_some(reference);
    }
    if !content.starts_with("![") || !content.ends_with(')') {
        return None;
    }
    let tokens = inline_tokens(content, 0..content.len());
    let mut tokens = tokens
        .iter()
        .filter(|token| token.kind != TokenKind::LinkText);
    let first = tokens.next()?;
    if first.kind != TokenKind::LinkBracket || !content[first.range.clone()].starts_with('!') {
        return None;
    }
    let rest = tokens.collect::<Vec<_>>();
    if rest.len() != 3 {
        return None;
    }
    rest.iter()
        .find(|token| token.kind == TokenKind::LinkUrl)
        .map(|token| &content[token.range.clone()])
}

#[derive(Default)]
pub(crate) struct Images {
    resolver: Option<ImageResolver>,
    generation: usize,
    entries: HashMap<String, ImageLoad>,
}

struct ImageLoad {
    source: Option<ImageSource>,
    image: Option<Arc<RenderImage>>,
}

impl Images {
    pub fn ready(&self, reference: &str) -> Option<&Arc<RenderImage>> {
        self.entries.get(reference)?.image.as_ref()
    }

    pub fn source(&self, reference: &str) -> Option<&ImageSource> {
        self.entries.get(reference)?.source.as_ref()
    }
}

pub(crate) struct ImageRow {
    pub bounds: Bounds<Pixels>,
    image: Arc<RenderImage>,
}

impl ImageRow {
    pub fn new(image: Arc<RenderImage>) -> Self {
        let natural = image.size(0);
        let (width, height) = (natural.width.0 as f32, natural.height.0 as f32);
        let scale = 1_f32.min(560. / width).min(420. / height);
        let bounds = Bounds::new(
            point(px(0.), px(8.)),
            size(px(width * scale), px(height * scale)),
        );
        Self { bounds, image }
    }

    pub fn height(&self) -> Pixels {
        self.bounds.size.height + px(16.)
    }

    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        let mut bounds = self.bounds;
        bounds.origin += origin;
        let _ = window.paint_image(
            bounds,
            bounds,
            Default::default(),
            self.image.clone(),
            0,
            false,
        );
    }
}

impl Editor {
    pub fn set_image_resolver(&mut self, resolver: Option<ImageResolver>, cx: &mut Context<Self>) {
        self.images.resolver = resolver;
        self.images.generation = self.images.generation.wrapping_add(1);
        self.images.entries.clear();
        self.image_scan = None;
        self.pending_images.clear();
        self.layout.invalidate_images();
        cx.notify();
    }

    pub(crate) fn load_images(&mut self, cx: &mut Context<Self>) {
        let Some(resolver) = self.images.resolver.as_ref() else {
            return;
        };
        let version = self.core.version();
        if self.image_scan.replace(version) == Some(version) {
            return;
        }
        let generation = self.images.generation;
        for reference in self.layout.image_references() {
            if self.images.entries.contains_key(reference) {
                continue;
            }
            self.images.entries.insert(
                reference.to_owned(),
                ImageLoad {
                    source: None,
                    image: None,
                },
            );
            let (reference, resolver) = (reference.to_owned(), resolver.clone());
            cx.spawn(async move |editor, cx| {
                let background = cx.background_executor().clone();
                let lookup = reference.clone();
                let source = background.spawn(async move { resolver(&lookup) }).await;
                let image = if let Some(ImageSource::Local(path)) = &source {
                    let load = cx.update(|cx: &mut App| {
                        background.spawn(ImageAssetLoader::load(
                            Resource::Path(Arc::from(path.as_path())),
                            cx,
                        ))
                    });
                    load.await.ok().filter(|image| {
                        let dimensions = image.size(0);
                        dimensions.width.0 > 0 && dimensions.height.0 > 0
                    })
                } else {
                    None
                };
                let _ = editor.update(cx, |editor, cx| {
                    if generation != editor.images.generation {
                        return;
                    }
                    let loaded = image.is_some();
                    editor
                        .images
                        .entries
                        .insert(reference.clone(), ImageLoad { source, image });
                    if loaded {
                        editor.pending_images.push(reference);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}
