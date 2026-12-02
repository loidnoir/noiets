use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    App, Bounds, Context, ImageCacheItem, ImageId, Pixels, Point, RenderImage, Resource, Task,
    Window, point, px, size,
};
use markdown::{TokenKind, inline_tokens};

use crate::{Editor, EditorEvent, table::whitespace};

const LOAD_LIMIT: usize = 2;
const DECODED_BUDGET: usize = 64 * 1024 * 1024;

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

#[derive(Default)]
pub(crate) struct Images {
    resolver: Option<ImageResolver>,
    references: HashMap<String, Reference>,
    decoded: HashMap<Resource, Decode>,
    open: Option<String>,
    retired: Vec<Arc<RenderImage>>,
    clock: u64,
    #[cfg(test)]
    byte_budget: Option<usize>,
}

enum Reference {
    Resolving {
        _task: Task<()>,
    },
    Missing,
    Resolved {
        source: ImageSource,
        resource: Option<Resource>,
    },
}

enum Decode {
    Loading(ImageCacheItem),
    Failed {
        visible: bool,
    },
    Ready {
        image: Arc<RenderImage>,
        bytes: usize,
        used: u64,
    },
}

impl Reference {
    fn resource(&self) -> Option<&Resource> {
        if let Self::Resolved { resource, .. } = self {
            resource.as_ref()
        } else {
            None
        }
    }
}

impl Images {
    pub fn ready(&self, reference: &str) -> Option<&Arc<RenderImage>> {
        match self
            .decoded
            .get(self.references.get(reference)?.resource()?)?
        {
            Decode::Ready { image, .. } => Some(image),
            _ => None,
        }
    }

    pub fn source(&self, reference: &str) -> Option<&ImageSource> {
        match self.references.get(reference)? {
            Reference::Resolved { source, .. } => Some(source),
            _ => None,
        }
    }

    fn retire(&mut self, resource: &Resource) {
        if let Some(Decode::Ready { image, .. }) = self.decoded.remove(resource) {
            self.retired.push(image);
        }
    }

    pub fn clear(&mut self) {
        self.references.clear();
        self.open = None;
        self.retired
            .extend(self.decoded.drain().filter_map(|(_, entry)| match entry {
                Decode::Ready { image, .. } => Some(image),
                _ => None,
            }));
    }

    pub fn release(&mut self, window: Option<&mut Window>, cx: &mut App) {
        let mut window = window;
        for image in self.retired.drain(..) {
            cx.drop_image(image, window.as_deref_mut());
        }
    }

    fn admit(
        &mut self,
        resource: Resource,
        image: Arc<RenderImage>,
        visible: bool,
        wanted: &HashMap<Resource, bool>,
        changes: &mut HashSet<Resource>,
    ) {
        let bytes: usize = (0..image.frame_count())
            .filter_map(|index| image.as_bytes(index).map(<[u8]>::len))
            .sum();
        let dimensions = image.size(0);
        let budget = DECODED_BUDGET;
        #[cfg(test)]
        let budget = self.byte_budget.unwrap_or(budget);
        let valid = dimensions.width.0 > 0 && dimensions.height.0 > 0 && bytes <= budget;
        if valid {
            let mut retained = 0;
            let mut evictable = Vec::new();
            for (path, entry) in &self.decoded {
                if let Decode::Ready { bytes, used, .. } = entry {
                    retained += bytes;
                    if wanted.get(path) != Some(&true) {
                        evictable.push((*used, path.clone(), *bytes));
                    }
                }
            }
            evictable.sort_unstable_by_key(|&(used, _, _)| used);
            for (_, path, size) in evictable {
                if retained + bytes <= budget {
                    break;
                }
                self.retire(&path);
                if let Some(&visible) = wanted.get(&path) {
                    self.decoded
                        .insert(path.clone(), Decode::Failed { visible });
                }
                changes.insert(path);
                retained -= size;
            }
            if retained + bytes <= budget {
                self.decoded.insert(
                    resource.clone(),
                    Decode::Ready {
                        image,
                        bytes,
                        used: self.clock,
                    },
                );
                changes.insert(resource);
                return;
            }
        }
        self.decoded.insert(resource, Decode::Failed { visible });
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

impl Editor {
    pub fn set_image_resolver(&mut self, resolver: Option<ImageResolver>, cx: &mut Context<Self>) {
        self.images.clear();
        self.images.resolver = resolver;
        self.pending_images.clear();
        self.layout.invalidate_images();
        cx.notify();
    }

    pub(crate) fn open_image(&mut self, reference: String, cx: &mut Context<Self>) -> bool {
        if let Some(source) = self.images.source(&reference) {
            cx.emit(EditorEvent::OpenImage {
                reference,
                source: source.clone(),
            });
            true
        } else if self.images.resolver.is_some() {
            if matches!(
                self.images.references.get(&reference),
                Some(Reference::Missing)
            ) {
                self.images.references.remove(&reference);
            }
            self.images.open = Some(reference);
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn load_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images.release(Some(window), cx);
        if self.dragging {
            return;
        }
        let (Some(viewport), Some(resolver)) = (self.viewport(), self.images.resolver.clone())
        else {
            return;
        };
        let visible = self.scroll..self.scroll + viewport.size.height;
        let margin = viewport.size.height * 2.;
        let near = visible.start - margin..visible.end + margin;
        let refs = |y: Range<Pixels>| {
            self.layout
                .intersecting_blocks(y)
                .filter_map(|index| self.layout.image_reference(index))
        };
        let onscreen: HashSet<_> = refs(visible.clone()).collect();
        let mut unique = HashSet::new();
        let nearby: Vec<_> = refs(visible)
            .chain(refs(near))
            .filter(|reference| unique.insert(*reference))
            .collect();
        let visible_open = self
            .layout
            .intersecting_blocks(self.scroll..self.scroll + viewport.size.height)
            .filter_map(|index| self.layout.image_open_reference(index));
        let layout = &self.layout;
        let images = &mut self.images;
        images.clock = images.clock.wrapping_add(1);
        let open_nearby: HashSet<_> = visible_open.collect();
        let exists = |reference: &str| layout.has_image_reference(reference);
        images.open = images.open.take().filter(|reference| exists(reference));
        images.references.retain(|reference, state| {
            if !exists(reference) {
                return false;
            }
            unique.contains(reference.as_str())
                || open_nearby.contains(reference.as_str())
                || images.open.as_ref() == Some(reference)
                || !matches!(state, Reference::Missing)
                    && !state.resource().is_some_and(|key| {
                        matches!(images.decoded.get(key), Some(Decode::Failed { .. }))
                    })
        });
        let referenced: HashSet<_> = images
            .references
            .values()
            .filter_map(Reference::resource)
            .cloned()
            .collect();
        let mut wanted = HashMap::new();
        let mut order = Vec::new();
        for &reference in &nearby {
            if let Some(key) = images
                .references
                .get(reference)
                .and_then(Reference::resource)
            {
                let visible = onscreen.contains(reference);
                wanted
                    .entry(key.clone())
                    .and_modify(|was| *was |= visible)
                    .or_insert_with(|| {
                        order.push(key.clone());
                        visible
                    });
            }
        }
        let mut changes = HashSet::new();
        let stale: Vec<_> = images
            .decoded
            .iter()
            .filter_map(|(key, value)| {
                let reset = match value {
                    Decode::Failed { visible } => {
                        !wanted.contains_key(key) || !*visible && wanted.get(key) == Some(&true)
                    }
                    _ => false,
                };
                (reset || !referenced.contains(key)).then(|| key.clone())
            })
            .collect();
        for key in stale {
            images.retire(&key);
        }
        for (key, &visible) in &wanted {
            if visible && let Some(Decode::Ready { used, .. }) = images.decoded.get_mut(key) {
                *used = images.clock;
            }
        }
        let complete: Vec<_> = images
            .decoded
            .iter()
            .filter_map(|(key, value)| match value {
                Decode::Loading(item) => item.get().map(|result| (key.clone(), result)),
                _ => None,
            })
            .collect();
        for (key, result) in complete {
            let visible = wanted.get(&key) == Some(&true);
            match result {
                Ok(image) => images.admit(key, image, visible, &wanted, &mut changes),
                Err(_) => {
                    images.decoded.insert(key, Decode::Failed { visible });
                }
            }
        }
        let mut available = LOAD_LIMIT.saturating_sub(
            images
                .decoded
                .values()
                .filter(|entry| matches!(entry, Decode::Loading(_)))
                .count(),
        );
        for key in order {
            if available == 0 {
                break;
            }
            images.decoded.entry(key).or_insert_with_key(|key| {
                available -= 1;
                let item = ImageCacheItem::new(key, cx);
                item.use_image(window);
                Decode::Loading(item)
            });
        }
        let available = LOAD_LIMIT.saturating_sub(
            images
                .references
                .values()
                .filter(|entry| matches!(entry, Reference::Resolving { .. }))
                .count(),
        );
        unique.clear();
        let resolve: Vec<_> = images
            .open
            .as_deref()
            .into_iter()
            .chain(nearby)
            .chain(open_nearby)
            .filter(|r| !images.references.contains_key(*r) && unique.insert(*r))
            .take(available)
            .map(str::to_owned)
            .collect();
        self.pending_images
            .extend(images.references.iter().filter_map(|(reference, state)| {
                if changes.contains(state.resource()?) {
                    Some(reference.clone())
                } else {
                    None
                }
            }));
        images.release(Some(window), cx);
        for reference in resolve {
            self.resolve_image(reference, resolver.clone(), cx);
        }
        if !self.pending_images.is_empty() {
            self.sync_layout(cx.text_system());
            if self.core.marked_range().is_some() {
                window.notify_text_selection_changed(&self.focus);
            }
        }
    }

    fn resolve_image(
        &mut self,
        reference: String,
        resolver: ImageResolver,
        cx: &mut Context<Self>,
    ) {
        let lookup = reference.clone();
        let task = cx.spawn(async move |editor, cx| {
            let query = lookup.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let source = resolver(&query)?;
                    let resource = match &source {
                        ImageSource::Local(path) => Some(Resource::from(
                            path.canonicalize().unwrap_or_else(|_| path.clone()),
                        )),
                        ImageSource::Remote(_) => None,
                    };
                    Some((source, resource))
                })
                .await;
            let _ = editor.update(cx, |editor, cx| {
                if !matches!(
                    editor.images.references.get(&lookup),
                    Some(Reference::Resolving { .. })
                ) {
                    return;
                }
                if !editor.layout.has_image_reference(&lookup) {
                    editor.images.references.remove(&lookup);
                    return;
                }
                let state = if let Some((source, resource)) = result {
                    if editor.images.open.as_deref() == Some(&lookup) {
                        cx.emit(EditorEvent::OpenImage {
                            reference: lookup.clone(),
                            source: source.clone(),
                        });
                    }
                    Reference::Resolved { source, resource }
                } else {
                    Reference::Missing
                };
                if editor.images.open.as_deref() == Some(&lookup) {
                    editor.images.open = None;
                }
                editor.images.references.insert(lookup.clone(), state);
                if editor.images.ready(&lookup).is_some() {
                    editor.pending_images.push(lookup);
                }
                cx.notify();
            });
        });
        self.images
            .references
            .insert(reference, Reference::Resolving { _task: task });
    }

    pub(crate) fn image_paint_failed(&mut self, id: ImageId, cx: &mut Context<Self>) {
        let Some(key) = self.images.decoded.iter().find_map(|(key, entry)| {
            matches!(entry, Decode::Ready { image, .. } if image.id == id).then(|| key.clone())
        }) else {
            return;
        };
        self.images.retire(&key);
        self.images
            .decoded
            .insert(key.clone(), Decode::Failed { visible: true });
        self.pending_images.extend(
            self.images
                .references
                .iter()
                .filter(|(_, state)| state.resource() == Some(&key))
                .map(|(reference, _)| reference.clone()),
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorTheme, PreviewOptions, layout::Hit};
    use gpui::{EntityInputHandler, ScrollDelta, ScrollEvent, TestAppContext};
    use std::{
        fs,
        sync::atomic::{AtomicBool, Ordering},
    };

    struct Bmp(PathBuf);

    impl Bmp {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "noiets-image-cache-{}-{name}.bmp",
                std::process::id()
            ));
            let mut data = b"BM".to_vec();
            for n in [58_u32, 0, 54, 40, 1, 1] {
                data.extend(n.to_le_bytes());
            }
            data.extend([1, 0, 24, 0]);
            data.resize(58, 0);
            fs::write(&path, data).unwrap();
            Self(path)
        }
    }

    impl Drop for Bmp {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[gpui::test]
    fn viewport_cache_shares_resources_evicts_and_retries(cx: &mut TestAppContext) {
        let shared = Bmp::new("shared");
        let far = Bmp::new("far");
        let recovered = Bmp::new("recovered");
        let exists = Arc::new(AtomicBool::new(false));
        let text = format!(
            "intro\r\n![[one.bmp]]\r\n![[alias.bmp]]\r\n![[missing.bmp]]\r\n\r\n| a |\r\n|---|\r\n\r\n---\r\n\r\n{}![[far.bmp]]\r\nafter",
            "line\r\n".repeat(240)
        );
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut editor = Editor::new(&text, EditorTheme::standard(cx), cx);
            editor.images.byte_budget = Some(8);
            let (shared, far, recovered, exists) = (
                shared.0.clone(),
                far.0.clone(),
                recovered.0.clone(),
                exists.clone(),
            );
            editor.set_image_resolver(
                Some(Arc::new(move |reference| match reference {
                    "one.bmp" | "alias.bmp" => Some(ImageSource::Local(shared.clone())),
                    "far.bmp" => Some(ImageSource::Local(far.clone())),
                    "missing.bmp" if exists.load(Ordering::Relaxed) => {
                        Some(ImageSource::Local(recovered.clone()))
                    }
                    _ => None,
                })),
                cx,
            );
            editor.set_preview_options(
                PreviewOptions {
                    always_preview: true,
                    ..Default::default()
                },
                cx,
            );
            editor
        });
        cx.simulate_resize(size(px(700.), px(320.)));
        cx.run_until_parked();
        let original = view.read_with(cx, |editor, _| {
            let image = editor.images.ready("one.bmp").unwrap();
            assert!(Arc::ptr_eq(
                image,
                editor.images.ready("alias.bmp").unwrap()
            ));
            assert_eq!(editor.images.decoded.len(), 1);
            assert!(editor.images.source("missing.bmp").is_none());
            for line in [1, 6, 8] {
                let buffer = editor.core.buffer();
                let offset = buffer.line_range(line).start;
                let hit = editor.layout.row_edge(
                    buffer,
                    Hit {
                        offset,
                        affinity: Default::default(),
                    },
                    true,
                );
                assert_eq!(hit.offset, buffer.line_range(line).end - 1);
            }
            image.id
        });
        let scroll = |cx: &mut gpui::VisualTestContext, delta| {
            cx.simulate_event(ScrollEvent {
                position: point(px(100.), px(70.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            })
        };
        scroll(cx, -10_000.);
        cx.run_until_parked();
        let far_id = view.read_with(cx, |editor, _| editor.images.ready("far.bmp").unwrap().id);
        exists.store(true, Ordering::Relaxed);
        scroll(cx, 10_000.);
        cx.run_until_parked();
        view.update_in(cx, |editor, _, cx| {
            assert!(editor.images.ready("missing.bmp").is_some());
            assert!(editor.images.ready("far.bmp").is_none());
            assert_eq!(editor.images.ready("one.bmp").unwrap().id, original);
            editor.image_paint_failed(original, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |editor, _| {
            assert!(editor.layout.block(1).text.is_some());
            assert!(editor.layout.block(2).text.is_some());
        });
        scroll(cx, -10_000.);
        cx.run_until_parked();
        view.update_in(cx, |editor, window, cx| {
            assert_ne!(editor.images.ready("far.bmp").unwrap().id, far_id);
            editor.replace_text_in_range(Some(0..text.len()), "short", window, cx);
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |editor, _| editor.images.references.is_empty()
                && editor.images.decoded.is_empty())
        );
    }
}
