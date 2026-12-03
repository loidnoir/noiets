mod cache;
mod editor;
mod row;

use self::cache::DecodedCache;
use super::generated::{GeneratedImage, GeneratedKey};
use crate::elements::table::whitespace;
use gpui::{App, RenderImage, Resource, Task, Window};
use markdown::{TokenKind, inline_tokens};
pub use row::ImageAppearance;
pub(crate) use row::{CanvasRow, ImageRow};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageSource {
    Local(PathBuf),
    Remote(String),
}

pub type ImageResolver = Arc<dyn Fn(&str) -> Option<ImageSource> + Send + Sync>;

fn wiki_image(content: &str) -> Option<&str> {
    let target = content
        .strip_prefix("![[")?
        .strip_suffix("]]")?
        .trim_matches(whitespace);
    (!target.is_empty()).then_some(target)
}

pub(crate) fn image_open_reference(line: &str) -> Option<&str> {
    let content = line.trim_matches(whitespace);
    if let Some(target) = wiki_image(content) {
        return Some(target);
    }
    let (_, target) = content
        .strip_prefix("![")?
        .strip_suffix(')')?
        .split_once("](")?;
    let target = target.trim_matches(whitespace);
    (!target.is_empty()).then_some(target)
}

pub(crate) fn image_reference(line: &str) -> Option<&str> {
    let content = line.trim_matches(whitespace);
    if let Some(reference) = wiki_image(content) {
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
    if !content.starts_with('!') || !content.ends_with(')') {
        return None;
    }
    let tokens = inline_tokens(content, 0..content.len());
    let mut tokens = tokens
        .iter()
        .filter(|token| token.kind != TokenKind::LinkText);
    let first = tokens.next()?;
    let middle = tokens.next()?;
    let url = tokens.next()?;
    let last = tokens.next()?;
    (first.kind == TokenKind::LinkBracket
        && first.range.start == 0
        && middle.kind == TokenKind::LinkBracket
        && url.kind == TokenKind::LinkUrl
        && last.kind == TokenKind::LinkBracket
        && last.range.end == content.len()
        && tokens.next().is_none())
    .then(|| &content[url.range.clone()])
}

pub(crate) struct ImageLine {
    pub render: Option<String>,
    pub open: Option<String>,
}

impl ImageLine {
    pub fn references(&self) -> impl Iterator<Item = &str> {
        self.render
            .iter()
            .chain(
                self.open
                    .iter()
                    .filter(|open| Some(*open) != self.render.as_ref()),
            )
            .map(String::as_str)
    }
}

pub(crate) fn extract(source: &str, paragraph: bool) -> Option<ImageLine> {
    let line = ImageLine {
        render: paragraph
            .then(|| image_reference(source))
            .flatten()
            .map(str::to_owned),
        open: image_open_reference(source).map(str::to_owned),
    };
    (line.render.is_some() || line.open.is_some()).then_some(line)
}

#[derive(Default)]
pub(crate) struct Images {
    resolver: Option<ImageResolver>,
    references: HashMap<String, Reference>,
    cache: DecodedCache,
    open: Option<String>,
    jobs: HashMap<GeneratedKey, Task<()>>,
    completed: Vec<(GeneratedKey, Option<GeneratedImage>)>,
}

pub(super) enum Reference {
    Resolving {
        _task: Task<()>,
    },
    Missing,
    Resolved {
        source: ImageSource,
        resource: Option<Resource>,
    },
}

impl Reference {
    pub(super) fn resource(&self) -> Option<&Resource> {
        if let Self::Resolved { resource, .. } = self {
            resource.as_ref()
        } else {
            None
        }
    }
}

impl Images {
    pub fn ready(&self, reference: &str) -> Option<&Arc<RenderImage>> {
        self.cache
            .ready(self.references.get(reference)?.resource()?)
    }

    pub fn generated(&self, key: &GeneratedKey) -> Option<&GeneratedImage> {
        self.cache.generated(key)
    }

    pub fn source(&self, reference: &str) -> Option<&ImageSource> {
        match self.references.get(reference)? {
            Reference::Resolved { source, .. } => Some(source),
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        self.references.clear();
        self.open = None;
        self.cache.clear_files();
    }

    pub fn clear_all(&mut self) {
        self.clear();
        self.jobs.clear();
        self.cache.clear();
    }

    pub fn release(&mut self, window: Option<&mut Window>, cx: &mut App) {
        self.cache.release(window, cx);
    }
}

#[cfg(test)]
mod tests;
