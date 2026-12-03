use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui::{App, ImageCacheItem, ImageId, RenderImage, Resource, Window};

use crate::elements::generated::{GeneratedImage, GeneratedKey};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum CacheKey {
    File(Resource),
    Generated(GeneratedKey),
}

const DECODED_BUDGET: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(super) struct DecodedCache {
    entries: HashMap<CacheKey, Decode>,
    retired: Vec<Arc<RenderImage>>,
    clock: u64,
    #[cfg(test)]
    pub(super) byte_budget: Option<usize>,
}

enum Decode {
    Loading(ImageCacheItem),
    Failed {
        visible: bool,
    },
    Rejected,
    Ready {
        image: Arc<RenderImage>,
        generated: Option<GeneratedImage>,
        bytes: usize,
        used: u64,
    },
}

impl DecodedCache {
    pub(super) fn ready(&self, resource: &Resource) -> Option<&Arc<RenderImage>> {
        match self.entries.get(&CacheKey::File(resource.clone()))? {
            Decode::Ready { image, .. } => Some(image),
            _ => None,
        }
    }

    pub(super) fn failed(&self, resource: &Resource) -> bool {
        matches!(
            self.entries.get(&CacheKey::File(resource.clone())),
            Some(Decode::Failed { .. })
        )
    }

    pub(super) fn generated(&self, key: &GeneratedKey) -> Option<&GeneratedImage> {
        match self.entries.get(&CacheKey::Generated(key.clone()))? {
            Decode::Ready { generated, .. } => generated.as_ref(),
            _ => None,
        }
    }

    pub(super) fn contains(&self, key: &GeneratedKey) -> bool {
        self.entries.contains_key(&CacheKey::Generated(key.clone()))
    }

    pub(super) fn clear(&mut self) {
        self.retired
            .extend(self.entries.drain().filter_map(|(_, value)| match value {
                Decode::Ready { image, .. } => Some(image),
                _ => None,
            }));
    }

    pub(super) fn clear_files(&mut self) {
        let keys: Vec<_> = self
            .entries
            .keys()
            .filter(|key| matches!(key, CacheKey::File(_)))
            .cloned()
            .collect();
        for key in keys {
            self.retire(&key);
        }
    }

    fn retire(&mut self, resource: &CacheKey) {
        if let Some(Decode::Ready { image, .. }) = self.entries.remove(resource) {
            self.retired.push(image);
        }
    }

    pub(super) fn release(&mut self, window: Option<&mut Window>, cx: &mut App) {
        let mut window = window;
        for image in self.retired.drain(..) {
            cx.drop_image(image, window.as_deref_mut());
        }
    }

    pub(super) fn prune(
        &mut self,
        referenced: &HashSet<CacheKey>,
        wanted: &HashMap<CacheKey, bool>,
    ) {
        self.clock = self.clock.wrapping_add(1);
        let stale: Vec<_> = self
            .entries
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
            self.retire(&key);
        }
        for (key, &visible) in wanted {
            if visible && let Some(Decode::Ready { used, .. }) = self.entries.get_mut(key) {
                *used = self.clock;
            }
        }
    }

    pub(super) fn complete(&mut self, wanted: &HashMap<CacheKey, bool>) -> HashSet<CacheKey> {
        let mut changes = HashSet::new();
        let complete: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(key, value)| match value {
                Decode::Loading(item) => item.get().map(|result| (key.clone(), result)),
                _ => None,
            })
            .collect();
        for (key, result) in complete {
            let visible = wanted.get(&key) == Some(&true);
            match result {
                Ok(image) => self.admit(key, (image, None), visible, wanted, &mut changes),
                Err(_) => {
                    self.entries.insert(key, Decode::Failed { visible });
                }
            }
        }
        changes
    }

    pub(super) fn start_pending(
        &mut self,
        order: Vec<Resource>,
        limit: usize,
        mut start: impl FnMut(&Resource) -> ImageCacheItem,
    ) {
        let mut available = limit.saturating_sub(
            self.entries
                .values()
                .filter(|entry| matches!(entry, Decode::Loading(_)))
                .count(),
        );
        for key in order {
            if available == 0 {
                break;
            }
            self.entries
                .entry(CacheKey::File(key.clone()))
                .or_insert_with(|| {
                    available -= 1;
                    Decode::Loading(start(&key))
                });
        }
    }

    pub(super) fn complete_generated(
        &mut self,
        key: GeneratedKey,
        result: Option<GeneratedImage>,
        wanted: &HashMap<CacheKey, bool>,
        changes: &mut HashSet<CacheKey>,
    ) {
        let key = CacheKey::Generated(key);
        if let Some(result) = result {
            let visible = wanted.get(&key) == Some(&true);
            self.admit(
                key,
                (result.image.clone(), Some(result)),
                visible,
                wanted,
                changes,
            );
        } else {
            self.entries.insert(key, Decode::Rejected);
        }
    }

    pub(super) fn paint_failed(&mut self, id: ImageId) -> Option<CacheKey> {
        let key = self.entries.iter().find_map(|(key, entry)| {
            matches!(entry, Decode::Ready { image, .. } if image.id == id).then(|| key.clone())
        })?;
        self.retire(&key);
        let failed = match key {
            CacheKey::File(_) => Decode::Failed { visible: true },
            CacheKey::Generated(_) => Decode::Rejected,
        };
        self.entries.insert(key.clone(), failed);
        Some(key)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn admit(
        &mut self,
        resource: CacheKey,
        (image, generated): (Arc<RenderImage>, Option<GeneratedImage>),
        visible: bool,
        wanted: &HashMap<CacheKey, bool>,
        changes: &mut HashSet<CacheKey>,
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
            for (path, entry) in &self.entries {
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
                    self.entries
                        .insert(path.clone(), Decode::Failed { visible });
                }
                changes.insert(path);
                retained -= size;
            }
            if retained + bytes <= budget {
                self.entries.insert(
                    resource.clone(),
                    Decode::Ready {
                        image,
                        generated,
                        bytes,
                        used: self.clock,
                    },
                );
                changes.insert(resource);
                return;
            }
        }
        self.entries.insert(resource, Decode::Failed { visible });
    }
}
