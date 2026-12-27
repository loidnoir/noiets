use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use gpui::{prelude::*, *};
use noiets_core::{NoteSummary, TEMPLATES, Vault, is_template};
use noiets_editor::{
    Editor,
    theme::{PROSE, Palette},
};
use noiets_store::{LayoutStore, SavedLayout};

use super::WritingWindow;
use crate::field::{Field, FieldEvent, single_line};

mod completion;
mod context_menu;
pub(super) use context_menu::ContextMenu;
pub(super) mod destinations;
mod disclosure;
mod layout_ops;
mod notes;
mod operations;
mod switching;
mod templates;
#[cfg(all(test, target_os = "macos"))]
mod tests;
mod trash;
mod view;
pub(super) use view::{NAVIGATION_WIDTH, NOTES_WIDTH};
mod vim;

#[derive(Debug, PartialEq, Clone)]
enum Location {
    Templates,
    Trash,
    Folder(PathBuf),
    Search,
    Layout(usize),
}

pub(super) struct VisualSelection {
    revision: u64,
    tree_anchor: Option<Location>,
    note_anchor: Option<usize>,
}

pub(super) struct Sidebar {
    pub(super) visible: bool,
    slide: Option<disclosure::Transition>,
    location: Location,
    trash: trash::Collection,
    expanded: HashSet<PathBuf>,
    disclosure: disclosure::Disclosure,
    folders: ScrollHandle,
    notes: UniformListScrollHandle,
    tree_focus: FocusHandle,
    list_focus: FocusHandle,
    tree_cursor: Location,
    tree_anchor: Option<Location>,
    tree_delete: Option<Location>,
    tree_count: usize,
    tree_g: bool,
    tree_search: Option<vim::TreeSearch>,
    tree_search_query: String,
    note_cursor: Option<usize>,
    note_keys: notes::NoteKeys,
    store: Option<LayoutStore>,
    pub(super) layouts: Vec<SavedLayout>,
    filter: Entity<Field>,
    completion: completion::Completion,
    picker: Option<templates::Picker>,
    name: Entity<Field>,
    naming: bool,
    message: Option<String>,
    results: Vec<usize>,
    order: Vec<usize>,
    rank: Vec<usize>,
    sort: Sort,
    bodies: Vec<OnceCell<String>>,
    active: Option<usize>,
    drafts: HashMap<usize, NoteSummary>,
    revision: u64,
}

impl Sidebar {
    pub(super) fn new(
        editor: &Entity<Editor>,
        layouts: impl FnOnce(&Path) -> std::io::Result<LayoutStore>,
        window: &mut Window,
        cx: &mut Context<WritingWindow>,
    ) -> Option<Self> {
        let vault = editor.read(cx).vault();
        if vault.is_single_file() {
            return None;
        }
        let folder = vault
            .current_path()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""))
            .to_owned();
        let (store, layouts, message) =
            match layouts(vault.root()).and_then(|store| Ok((store.load()?, store))) {
                Ok((layouts, store)) => (Some(store), layouts, None),
                Err(err) => (
                    None,
                    Vec::new(),
                    Some(format!("Cannot load layouts: {err}")),
                ),
            };
        let filter = cx.new(|cx| Field::new("Filter", cx));
        let completion = completion::Completion::new(&filter, window, cx);
        let name = cx.new(|cx| Field::new("Layout name", cx));
        cx.subscribe_in(&filter, window, |this, field, event, window, cx| {
            let Some(bar) = this.sidebar.as_mut() else {
                return;
            };
            match event {
                FieldEvent::Changed => {
                    bar.notes = UniformListScrollHandle::new();
                    bar.refresh(this.editor.read(cx).vault(), field.read(cx).text());
                    cx.notify();
                }
                FieldEvent::Submit if bar.location == Location::Search => {}
                FieldEvent::Cancel | FieldEvent::Submit => {
                    if this.editor.read(cx).vim_enabled() {
                        bar.focus_list(window, cx);
                    } else {
                        window.focus(&this.content_focus(cx), cx);
                        cx.notify();
                    }
                }
            }
        })
        .detach();
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            FieldEvent::Submit => this.persist_layout(window, cx),
            FieldEvent::Cancel => this.cancel_layout(window, cx),
            FieldEvent::Changed => {}
        })
        .detach();
        let editor = editor.read(cx);
        let vault = editor.vault();
        let location = if folder == Path::new(TEMPLATES) {
            Location::Templates
        } else {
            Location::Folder(folder.clone())
        };
        let mut bar = Self {
            visible: true,
            slide: None,
            expanded: folder.ancestors().map(Path::to_owned).collect(),
            disclosure: disclosure::Disclosure::default(),
            folders: ScrollHandle::new(),
            notes: UniformListScrollHandle::new(),
            tree_focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            tree_cursor: location.clone(),
            tree_anchor: None,
            tree_delete: None,
            tree_count: 0,
            tree_g: false,
            tree_search: None,
            tree_search_query: String::new(),
            note_cursor: None,
            note_keys: Default::default(),
            location,
            trash: trash::Collection::default(),
            store,
            layouts,
            filter,
            completion,
            picker: None,
            name,
            naming: false,
            message,
            results: Vec::new(),
            order: Vec::new(),
            rank: Vec::new(),
            sort: Sort::ModifiedDesc,
            bodies: Vec::new(),
            active: None,
            drafts: HashMap::new(),
            revision: editor.revision(),
        };
        bar.reload(vault, "");
        if let Some(ix) = bar
            .results
            .iter()
            .position(|&ix| Some(vault.summaries()[ix].note.path.as_path()) == vault.current_path())
        {
            bar.notes.scroll_to_item(ix, ScrollStrategy::Center);
        }
        cx.on_blur(&bar.tree_focus, window, |this, _, cx| {
            if let Some(bar) = &mut this.sidebar {
                bar.cancel_tree_operator();
                bar.cancel_tree_search(this.editor.read(cx).vault(), cx);
                cx.notify();
            }
        })
        .detach();
        cx.on_blur(&bar.list_focus, window, |this, _, cx| {
            if let Some(bar) = &mut this.sidebar {
                bar.note_keys = Default::default();
                cx.notify();
            }
        })
        .detach();
        Some(bar)
    }

    pub(super) fn sync(&mut self, editor: &Editor, cx: &App) {
        if self.revision == editor.revision() {
            return;
        }
        self.revision = editor.revision();
        self.note_keys = Default::default();
        if self.location == Location::Trash {
            return;
        }
        let vault = editor.vault();
        let filter = self.filter.read(cx).text();
        let items = vault.summaries();
        let same_active = self.active.filter(|&ix| {
            items.len() == self.order.len()
                && Some(items[ix].note.path.as_path()) == vault.current_path()
        });
        if let Some(ix) = same_active
            && vault.is_dirty()
            && vault.dirty_notes().count()
                == self.drafts.len() + usize::from(!self.drafts.contains_key(&ix))
        {
            let draft = items[ix].with_text(vault.text().unwrap());
            let date_changed = matches!(self.sort, Sort::DateAsc | Sort::DateDesc)
                && draft.note.date != self.summary(vault, ix).note.date;
            self.drafts.insert(ix, draft);
            self.bodies[ix].take();
            if date_changed {
                let highlighted = self
                    .note_cursor
                    .and_then(|row| self.results.get(row).copied());
                self.order.clear();
                self.refresh(vault, filter);
                self.note_cursor = highlighted.and_then(|i| self.result_position(i).ok());
                return;
            }
            let position = self.result_position(ix);
            match (position, self.matches(vault, ix, &Query::parse(filter))) {
                (Ok(at), false) => {
                    self.results.remove(at);
                    self.note_cursor = self
                        .note_cursor
                        .filter(|&row| row != at)
                        .map(|row| row - usize::from(row > at));
                }
                (Err(at), true) => {
                    self.results.insert(at, ix);
                    self.note_cursor = self.note_cursor.map(|row| row + usize::from(row >= at));
                }
                _ => {}
            }
        } else {
            let highlighted = same_active
                .and(self.note_cursor)
                .and_then(|row| self.results.get(row).copied());
            self.reload(vault, filter);
            self.note_cursor = highlighted.and_then(|ix| self.result_position(ix).ok());
        }
    }

    fn reload(&mut self, vault: &Vault, filter: &str) {
        let items = vault.summaries();
        self.active = vault
            .current_path()
            .and_then(|path| vault.summary_index(path));
        self.order.clear();
        self.bodies = vec![OnceCell::new(); items.len()];
        self.drafts.clear();
        for path in vault.dirty_notes() {
            if let Some(ix) = vault.summary_index(path)
                && let Some(text) = vault.draft_text(path)
            {
                self.drafts.insert(ix, items[ix].with_text(text));
            }
        }
        self.refresh(vault, filter);
    }

    fn summary<'a>(&'a self, vault: &'a Vault, ix: usize) -> &'a NoteSummary {
        self.drafts.get(&ix).unwrap_or(&vault.summaries()[ix])
    }

    fn matches(&self, vault: &Vault, ix: usize, query: &Query) -> bool {
        let item = self.summary(vault, ix);
        if is_template(&item.note.path) != (self.location == Location::Templates) {
            return false;
        }
        if let Location::Folder(folder) = &self.location
            && item.note.path.parent() != Some(folder)
        {
            return false;
        }
        query.matches(item, &self.bodies[ix])
    }

    fn result_position(&self, ix: usize) -> Result<usize, usize> {
        self.results
            .binary_search_by_key(&self.rank[ix], |&i| self.rank[i])
    }

    fn order_by(&mut self, vault: &Vault, sort: Sort) {
        if self.sort == sort && self.order.len() == vault.summaries().len() {
            return;
        }
        self.sort = sort;
        let mut order: Vec<_> = (0..vault.summaries().len()).collect();
        let note = |i| &self.summary(vault, i).note;
        match sort {
            Sort::ModifiedDesc => order.sort_unstable_by_key(|&i| sort_key(&vault.summaries()[i])),
            Sort::ModifiedAsc => order.sort_unstable_by_key(|&i| (note(i).updated_at, i)),
            Sort::DateDesc | Sort::DateAsc => {
                let zone = jiff::tz::TimeZone::system();
                let date = |i| {
                    note(i)
                        .date
                        .unwrap_or_else(|| zone.to_datetime(note(i).updated_at).date())
                };
                if sort == Sort::DateDesc {
                    order.sort_by_cached_key(|&i| std::cmp::Reverse(date(i)));
                } else {
                    order.sort_by_cached_key(|&i| date(i));
                }
            }
        }
        self.rank.resize(order.len(), 0);
        for (rank, &ix) in order.iter().enumerate() {
            self.rank[ix] = rank;
        }
        self.order = order;
    }

    fn refresh(&mut self, vault: &Vault, filter: &str) {
        self.note_cursor = None;
        self.note_keys = Default::default();
        if self.location == Location::Trash {
            self.results = self.trash.matches(&Query::parse_terms(filter, false));
            if self
                .trash
                .preview
                .as_ref()
                .is_some_and(|p| !self.results.contains(&p.index))
            {
                self.trash.preview = None;
            }
            return;
        }
        let query = Query::parse(filter);
        self.order_by(vault, query.sort);
        self.results = self
            .order
            .iter()
            .copied()
            .filter(|&ix| self.matches(vault, ix, &query))
            .collect();
    }
}

fn sort_key(item: &NoteSummary) -> (std::cmp::Reverse<jiff::Timestamp>, &Path) {
    (std::cmp::Reverse(item.note.updated_at), &item.note.path)
}

fn folder_name(vault: &Vault, path: &Path) -> String {
    path.file_name()
        .or_else(|| vault.root().file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Vault".into())
}

impl WritingWindow {
    fn browse(&mut self, location: Location, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_location(location, true, cx);
        let Some(bar) = self.sidebar.as_ref() else {
            return;
        };
        match bar.location {
            Location::Search => window.focus(&bar.filter.focus_handle(cx), cx),
            Location::Folder(_) => window.focus(&self.content_focus(cx), cx),
            Location::Templates | Location::Trash | Location::Layout(_) => {
                self.focus_destination(window, cx)
            }
        }
    }

    fn set_location(&mut self, location: Location, cx: &mut Context<Self>) {
        self.activate_location(location, false, cx);
    }

    fn activate_location(&mut self, location: Location, toggle: bool, cx: &mut Context<Self>) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        let vault = self.editor.read(cx).vault();
        bar.cancel_tree_search(vault, cx);
        bar.cancel_tree_operator();
        bar.picker = None;
        bar.tree_cursor = location.clone();
        if let Location::Folder(path) = &location {
            let open = !toggle || !bar.expanded.contains(path);
            bar.set_folder_expanded(path, open, vault, cx);
            if toggle && bar.location == location && Sidebar::first_child(vault, path).is_some() {
                cx.notify();
                return;
            }
        }
        let query = if let Location::Layout(ix) = location {
            single_line(&bar.layouts[ix].query).into_owned()
        } else {
            String::new()
        };
        bar.filter
            .update(cx, |field, cx| field.set_text(&query, cx));
        let leaving_trash = bar.location == Location::Trash;
        bar.location = location;
        bar.naming = false;
        if bar.store.is_some() {
            bar.message = None;
        }
        bar.notes = UniformListScrollHandle::new();
        let vault = self.editor.read(cx).vault();
        if bar.location == Location::Trash {
            bar.load_trash(vault, &query);
        } else if leaving_trash {
            bar.trash = trash::Collection::default();
            bar.reload(vault, &query);
        } else {
            bar.refresh(vault, &query);
        }
        cx.notify();
    }

    pub(super) fn save_active(&mut self, window: &Window, cx: &mut Context<Self>) {
        let vault = self.editor.read(cx).vault();
        if vault.current_path().is_none() || self.sidebar.as_ref().is_some_and(Sidebar::previewing)
        {
            return;
        }
        let highlighted = self.sidebar.as_ref().and_then(|bar| {
            if bar.location == Location::Trash || !bar.list_focus.is_focused(window) {
                return None;
            }
            let index = bar.results[bar.focused_note()?];
            Some(vault.summaries()[index].note.path.clone())
        });
        self.editor.update(cx, |editor, cx| editor.save(cx));
        if let (Some(bar), Some(path)) = (&mut self.sidebar, highlighted) {
            let editor = self.editor.read(cx);
            bar.sync(editor, cx);
            bar.note_keys = Default::default();
            bar.note_cursor = editor
                .vault()
                .summary_index(&path)
                .and_then(|ix| bar.results.iter().position(|&i| ix == i));
            if let Some(row) = bar.note_cursor {
                bar.notes.scroll_to_item(row, ScrollStrategy::Center);
            }
            cx.notify();
        }
    }

    pub(super) fn reveal_note(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.sidebar else { return };
        let editor = self.editor.read(cx);
        let vault = editor.vault();
        bar.revision = editor.revision();
        bar.note_cursor = None;
        bar.reload(vault, "");
        let parent = path.parent().unwrap_or(Path::new(""));
        for folder in parent.ancestors().skip(1) {
            bar.set_folder_expanded(folder, true, vault, cx);
        }
        let destination = if is_template(path) {
            Location::Templates
        } else {
            Location::Folder(parent.to_owned())
        };
        self.set_location(destination, cx);
        let bar = self.sidebar.as_ref().unwrap();
        bar.reveal_tree_cursor();
        if let Some(row) = bar.results.iter().position(|&ix| Some(ix) == bar.active) {
            bar.notes.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    fn begin_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        bar.naming = true;
        bar.message = None;
        bar.name.update(cx, |f, cx| f.set_text("", cx));
        window.focus(&bar.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn cancel_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        bar.naming = false;
        bar.message = None;
        window.focus(&bar.filter.focus_handle(cx), cx);
        cx.notify();
    }

    fn persist_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        let Some(store) = &bar.store else { return };
        let query = bar.filter.read(cx).text().to_owned();
        let mut layouts = bar.layouts.clone();
        let index = match bar.location {
            Location::Search if bar.naming => {
                let name = bar.name.read(cx).text().trim().to_owned();
                if name.is_empty()
                    || layouts
                        .iter()
                        .any(|layout| layout.name.eq_ignore_ascii_case(&name))
                {
                    bar.message = Some("Choose a unique layout name.".into());
                    cx.notify();
                    return;
                }
                layouts.push(SavedLayout { name, query });
                layouts.len() - 1
            }
            Location::Layout(ix) => {
                layouts[ix].query = query;
                ix
            }
            _ => return,
        };
        match store.save_if_unchanged(&bar.layouts, &layouts) {
            Ok(()) => {
                bar.layouts = layouts;
                bar.location = Location::Layout(index);
                bar.tree_cursor = bar.location.clone();
                bar.naming = false;
                bar.message = None;
                self.focus_destination(window, cx);
            }
            Err(e) => {
                bar.message = Some(format!("Cannot save layout: {e}"));
                cx.notify();
            }
        }
    }
}

pub(super) fn tag_color(tag: &str, colors: Palette) -> Hsla {
    let hash = tag.to_lowercase().bytes().fold(0u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x9e37_79b9_7f4a_7c15)
    });
    let index = (hash >> 61) as usize;
    rgb(colors.category[index]).into()
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    ModifiedDesc,
    ModifiedAsc,
    DateDesc,
    DateAsc,
}

struct Query {
    terms: Vec<String>,
    sort: Sort,
}

impl Query {
    fn value(key: &str, value: &str) -> String {
        if value.contains('"') || value.chars().any(char::is_whitespace) {
            format!("{key}:\"{}\"", value.replace('"', "\"\""))
        } else {
            format!("{key}:{value}")
        }
    }

    fn unquote(term: &str) -> String {
        let mut quoted = false;
        let mut text = String::new();
        let mut chars = term.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '"' {
                text.push(c);
            } else if quoted && chars.next_if_eq(&'"').is_some() {
                text.push('"');
            } else {
                quoted = !quoted;
            }
        }
        text.to_lowercase()
    }

    fn parse(filter: &str) -> Self {
        Self::parse_terms(filter, true)
    }

    fn parse_terms(filter: &str, allow_sort: bool) -> Self {
        let mut quoted = false;
        let mut sort = Sort::ModifiedDesc;
        let terms = filter
            .split(|c: char| {
                if c == '"' {
                    quoted = !quoted;
                }
                !quoted && c.is_whitespace()
            })
            .filter_map(|raw| {
                let term = Self::unquote(raw);
                if term.is_empty() {
                    return None;
                }
                if !allow_sort || raw.contains('"') {
                    return Some(term);
                }
                sort = match term.as_str() {
                    "sort:date" | "sort:date:desc" => Sort::DateDesc,
                    "sort:date:asc" => Sort::DateAsc,
                    "sort:modified" | "sort:modified:desc" => Sort::ModifiedDesc,
                    "sort:modified:asc" => Sort::ModifiedAsc,
                    _ => return Some(term),
                };
                None
            })
            .collect();
        Self { terms, sort }
    }

    fn matches_folder(path: &str, folder: &str) -> bool {
        if folder.contains('/') {
            Path::new(path).starts_with(folder.trim_matches('/'))
        } else {
            path.split('/').any(|name| name.contains(folder))
        }
    }

    fn matches(&self, item: &NoteSummary, body: &OnceCell<String>) -> bool {
        let note = &item.note;
        let title_matches = |text: &str| {
            note.name.to_lowercase().contains(text)
                || is_template(&note.path)
                    && templates::template_name(&note.path)
                        .to_lowercase()
                        .contains(text)
        };
        self.terms.iter().all(|term| match term.split_once(':') {
            Some(("tag", tag)) => note.tags.iter().any(|t| t.to_lowercase() == tag),
            Some(("title", text)) => title_matches(text),
            Some(("folder", folder)) => {
                let path = note.path.parent().unwrap_or(Path::new(""));
                Self::matches_folder(&path.to_string_lossy().to_lowercase(), folder)
            }
            _ => {
                title_matches(term) || body.get_or_init(|| item.body.to_lowercase()).contains(term)
            }
        })
    }
}
