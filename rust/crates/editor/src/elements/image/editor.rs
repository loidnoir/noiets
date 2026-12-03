use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use gpui::{Context, ImageCacheItem, ImageId, Pixels, Resource, Window};

use super::{ImageResolver, ImageSource, Images, Reference, cache::CacheKey};
use crate::{
    Editor, EditorEvent,
    elements::{self, generated::GeneratedKey},
    layout::LayoutCache,
};

const LOAD_LIMIT: usize = 2;
const GENERATE_LIMIT: usize = 2;

struct Demand<'a> {
    onscreen: HashSet<&'a str>,
    unique: HashSet<&'a str>,
    nearby: Vec<&'a str>,
    open_nearby: HashSet<&'a str>,
}

impl<'a> Demand<'a> {
    fn new(layout: &'a LayoutCache, scroll: Pixels, height: Pixels) -> Self {
        let visible = scroll..scroll + height;
        let margin = height * 2.;
        let near = visible.start - margin..visible.end + margin;
        let refs = |y: Range<Pixels>| {
            layout
                .intersecting_blocks(y)
                .filter_map(|index| layout.image_reference(index))
        };
        let onscreen: HashSet<_> = refs(visible.clone()).collect();
        let mut unique = HashSet::new();
        let nearby: Vec<_> = refs(visible)
            .chain(refs(near))
            .filter(|reference| unique.insert(*reference))
            .collect();
        let open_nearby = layout
            .intersecting_blocks(scroll..scroll + height)
            .filter_map(|index| layout.image_open_reference(index))
            .collect();
        Self {
            onscreen,
            unique,
            nearby,
            open_nearby,
        }
    }
}

struct WantedResources {
    wanted: HashMap<CacheKey, bool>,
    order: Vec<Resource>,
}

impl Images {
    fn retain_references(&mut self, layout: &LayoutCache, demand: &Demand<'_>) {
        let exists = |reference: &str| layout.has_image_reference(reference);
        self.open = self.open.take().filter(|reference| exists(reference));
        self.references.retain(|reference, state| {
            if !exists(reference) {
                return false;
            }
            demand.unique.contains(reference.as_str())
                || demand.open_nearby.contains(reference.as_str())
                || self.open.as_ref() == Some(reference)
                || !matches!(state, Reference::Missing)
                    && !state.resource().is_some_and(|key| self.cache.failed(key))
        });
    }

    fn wanted_resources(&self, demand: &Demand<'_>) -> WantedResources {
        let mut wanted = HashMap::new();
        let mut order = Vec::new();
        for &reference in &demand.nearby {
            if let Some(key) = self.references.get(reference).and_then(Reference::resource) {
                let visible = demand.onscreen.contains(reference);
                wanted
                    .entry(CacheKey::File(key.clone()))
                    .and_modify(|was| *was |= visible)
                    .or_insert_with(|| {
                        order.push(key.clone());
                        visible
                    });
            }
        }
        WantedResources { wanted, order }
    }

    fn references_to_resolve<'a>(&'a self, mut demand: Demand<'a>) -> Vec<String> {
        let available = LOAD_LIMIT.saturating_sub(
            self.references
                .values()
                .filter(|entry| matches!(entry, Reference::Resolving { .. }))
                .count(),
        );
        demand.unique.clear();
        self.open
            .as_deref()
            .into_iter()
            .chain(demand.nearby)
            .chain(demand.open_nearby)
            .filter(|r| !self.references.contains_key(*r) && demand.unique.insert(*r))
            .take(available)
            .map(str::to_owned)
            .collect()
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
        let Some(viewport) = self.viewport() else {
            return;
        };
        let demand = Demand::new(&self.layout, self.scroll, viewport.size.height);
        self.images.retain_references(&self.layout, &demand);
        let mut resources = self.images.wanted_resources(&demand);
        let mut referenced: HashSet<_> = self
            .images
            .references
            .values()
            .filter_map(Reference::resource)
            .map(|key| CacheKey::File(key.clone()))
            .collect();
        let visible = self.scroll..self.scroll + viewport.size.height;
        let margin = viewport.size.height * 2.;
        let near = self
            .layout
            .intersecting_blocks(visible.start - margin..visible.end + margin);
        let visible = self.layout.intersecting_blocks(visible);
        let active = self.layout.active_lines();
        let mut onscreen = Vec::new();
        let mut nearby = Vec::new();
        for (index, key) in self
            .layout
            .generated_keys(&self.theme, self.palette(), self.scale)
        {
            let cache_key = CacheKey::Generated(key.clone());
            referenced.insert(cache_key.clone());
            if !near.contains(&index) || active.contains(&index) {
                continue;
            }
            let visible = visible.contains(&index);
            resources
                .wanted
                .entry(cache_key)
                .and_modify(|was| *was |= visible)
                .or_insert(visible);
            if visible {
                onscreen.push(key);
            } else {
                nearby.push(key);
            }
        }
        self.images.cache.prune(&referenced, &resources.wanted);
        let mut changes = self.images.cache.complete(&resources.wanted);
        for (key, image) in self.images.completed.drain(..) {
            if referenced.contains(&CacheKey::Generated(key.clone())) {
                self.images
                    .cache
                    .complete_generated(key, image, &resources.wanted, &mut changes);
            }
        }
        self.images
            .cache
            .start_pending(resources.order, LOAD_LIMIT, |key| {
                let item = ImageCacheItem::new(key, cx);
                item.use_image(window);
                item
            });
        let resolve = self
            .images
            .resolver
            .clone()
            .map(|resolver| (resolver, self.images.references_to_resolve(demand)));
        self.pending_images
            .extend(
                self.images
                    .references
                    .iter()
                    .filter_map(|(reference, state)| {
                        if changes.contains(&CacheKey::File(state.resource()?.clone())) {
                            Some(reference.clone())
                        } else {
                            None
                        }
                    }),
            );
        self.pending_generated
            .extend(changes.into_iter().filter_map(|key| match key {
                CacheKey::Generated(key) => Some(key),
                CacheKey::File(_) => None,
            }));
        self.images.release(Some(window), cx);
        if let Some((resolver, resolve)) = resolve {
            for reference in resolve {
                self.resolve_image(reference, resolver.clone(), cx);
            }
        }
        for key in onscreen.into_iter().chain(nearby) {
            if self.images.jobs.len() >= GENERATE_LIMIT {
                break;
            }
            if !self.images.jobs.contains_key(&key) && !self.images.cache.contains(&key) {
                self.generate_image(key, cx);
            }
        }
        if !self.pending_images.is_empty() || !self.pending_generated.is_empty() {
            self.sync_layout(cx.text_system());
            if self.core.marked_range().is_some() {
                window.notify_text_selection_changed(&self.focus);
            }
        }
    }

    fn generate_image(&mut self, key: GeneratedKey, cx: &mut Context<Self>) {
        let svg = cx.svg_renderer();
        let work = key.clone();
        let render = cx
            .background_executor()
            .spawn(async move { elements::render_generated(&work, &svg) });
        let lookup = key.clone();
        let task = cx.spawn(async move |editor, cx| {
            let result = render.await;
            let _ = editor.update(cx, |editor, cx| {
                editor.images.jobs.remove(&lookup);
                editor.images.completed.push((lookup, result));
                cx.notify();
            });
        });
        self.images.jobs.insert(key, task);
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
        let Some(key) = self.images.cache.paint_failed(id) else {
            return;
        };
        match key {
            CacheKey::File(key) => self.pending_images.extend(
                self.images
                    .references
                    .iter()
                    .filter(|(_, state)| state.resource() == Some(&key))
                    .map(|(reference, _)| reference.clone()),
            ),
            CacheKey::Generated(key) => {
                self.pending_generated.insert(key);
            }
        }
        cx.notify();
    }
}
