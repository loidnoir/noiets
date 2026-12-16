use std::{cell::RefCell, collections::{BTreeMap, BTreeSet, HashMap}, hash::{DefaultHasher, Hash, Hasher}, ops::Range, sync::Arc};

use gpui::{Pixels, RenderImage, Size};

use super::{Generator, math, mermaid};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RenderInputs {
    Formula(math::Inputs),
    Diagram(mermaid::Inputs),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GeneratedKey {
    pub recipe: GeneratedSource,
    pub inputs: RenderInputs,
    pub font: u32,
    pub scale: u32,
}

impl GeneratedKey {
    pub fn new(recipe: GeneratedSource, inputs: RenderInputs, font: Pixels, scale: f32) -> Self {
        #[cfg(test)]
        KEY_COUNTS.with(|count| count.set((count.get().0 + 1, count.get().1)));
        Self { recipe, inputs, font: font.as_f32().to_bits(), scale: scale.to_bits() }
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static KEY_COUNTS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

#[derive(Clone)]
pub(crate) struct GeneratedImage {
    pub image: Arc<RenderImage>,
    pub size: Size<Pixels>,
    pub baseline: Pixels,
}

#[derive(Clone, Debug)]
pub(crate) struct GeneratedSource {
    pub source: Arc<str>,
    pub producer: Generator,
    digest: u64,
}

impl GeneratedSource {
    pub fn new(source: impl Into<Arc<str>>, producer: Generator) -> Self {
        let source = source.into();
        let mut hash = DefaultHasher::new();
        source.hash(&mut hash);
        producer.hash(&mut hash);
        #[cfg(test)]
        KEY_COUNTS.with(|count| count.set((count.get().0, count.get().1 + 1)));
        Self { source, producer, digest: hash.finish() }
    }
}

impl Hash for GeneratedSource {
    fn hash<H: Hasher>(&self, state: &mut H) { self.digest.hash(state); }
}

impl PartialEq for GeneratedSource {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest && self.producer == other.producer
            && (Arc::ptr_eq(&self.source, &other.source) || self.source == other.source)
    }
}

impl Eq for GeneratedSource {}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct InlineSource {
    pub span: Range<usize>,
    pub recipe: GeneratedSource,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum GeneratedLine {
    Inline(Vec<InlineSource>),
    Display { recipe: GeneratedSource, owner: usize },
    Empty,
}

impl GeneratedLine {
    pub fn recipes(&self) -> impl Iterator<Item = &GeneratedSource> {
        let (inline, display) = match self {
            Self::Inline(spans) => (spans.as_slice(), None),
            Self::Display { recipe, .. } => (&[][..], Some(recipe)),
            Self::Empty => (&[][..], None),
        };
        inline.iter().map(|span| &span.recipe).chain(display)
    }
}

#[derive(Default)]
pub(crate) struct GeneratedIndex {
    pub blocks: BTreeMap<usize, (usize, GeneratedLine)>,
    recipes: HashMap<GeneratedSource, RecipeEntry>,
}

#[derive(Default)]
struct RecipeEntry {
    starts: BTreeSet<usize>,
    key: RefCell<Option<GeneratedKey>>,
}

impl GeneratedIndex {
    pub fn remove(&mut self, start: usize) -> Option<(usize, GeneratedLine)> {
        let old = self.blocks.remove(&start)?;
        for recipe in old.1.recipes() {
            if let Some(entry) = self.recipes.get_mut(recipe) {
                entry.starts.remove(&start);
            }
        }
        Some(old)
    }

    pub fn insert(&mut self, start: usize, len: usize, mut block: GeneratedLine) {
        let mut intern = |recipe: &mut GeneratedSource| {
            let entry = self.recipes.entry(recipe.clone()).or_default();
            entry.starts.insert(start);
            if let Some((interned, _)) = self.recipes.get_key_value(recipe) {
                *recipe = interned.clone();
            }
        };
        match &mut block {
            GeneratedLine::Display { recipe, .. } => intern(recipe),
            GeneratedLine::Inline(items) => items.iter_mut().for_each(|item| intern(&mut item.recipe)),
            GeneratedLine::Empty => {}
        }
        self.blocks.insert(start, (len, block));
    }

    pub fn remove_unused(&mut self, removed: impl IntoIterator<Item = GeneratedLine>) {
        for block in removed {
            for recipe in block.recipes() {
                if self.recipes.get(recipe).is_some_and(|entry| entry.starts.is_empty()) {
                    self.recipes.remove(recipe);
                }
            }
        }
    }

    pub fn clear_keys(&mut self) {
        for entry in self.recipes.values_mut() { *entry.key.get_mut() = None; }
    }

    pub fn key(&self, recipe: &GeneratedSource, build: impl FnOnce() -> GeneratedKey) -> GeneratedKey {
        let Some(entry) = self.recipes.get(recipe) else { return build(); };
        entry.key.borrow_mut().get_or_insert_with(build).clone()
    }

    pub fn owners(&self, key: &GeneratedKey) -> impl Iterator<Item = usize> + '_ {
        self.recipes.get(&key.recipe)
            .filter(|entry| entry.key.borrow().as_ref() == Some(key))
            .into_iter().flat_map(|entry| entry.starts.iter().copied())
    }
}
