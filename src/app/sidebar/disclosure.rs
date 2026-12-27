use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use super::*;

const DURATION: Duration = Duration::from_millis(160);
pub(super) const ROW_HEIGHT: Pixels = px(28.);

#[derive(Default)]
pub(super) struct Disclosure {
    transitions: RefCell<HashMap<PathBuf, Transition>>,
    reveal_cursor: Cell<bool>,
}

pub(super) struct Transition {
    started: Instant,
    from: f32,
    to: f32,
}

impl Transition {
    fn at(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.started).as_secs_f32() / DURATION.as_secs_f32();
        self.from + (self.to - self.from) * ease_in_out(t.min(1.))
    }
}

pub(super) struct FolderRow<'a> {
    pub(super) path: &'a Path,
    pub(super) progress: f32,
    pub(super) height: Pixels,
    pub(super) interactive: bool,
}

impl Sidebar {
    pub(in crate::app) fn toggle(&mut self, cx: &App) {
        let started = cx.background_executor().now();
        let from = self
            .slide
            .take()
            .map_or(f32::from(self.visible), |slide| slide.at(started));
        self.visible = !self.visible;
        self.picker = None;
        let to = f32::from(self.visible);
        if !cx.reduce_motion() && from != to {
            self.slide = Some(Transition { started, from, to });
        }
    }

    pub(in crate::app) fn reveal_fraction(&mut self, window: &Window, cx: &App) -> f32 {
        let target = f32::from(self.visible);
        if let Some(slide) = &mut self.slide
            && !cx.reduce_motion()
        {
            let now = cx.background_executor().now();
            let fraction = slide.at(now);
            if fraction != target {
                if slide.to != target {
                    *slide = Transition {
                        started: now,
                        from: fraction,
                        to: target,
                    };
                }
                window.request_animation_frame();
                return fraction;
            }
        }
        self.slide = None;
        target
    }

    pub(super) fn set_folder_expanded(
        &mut self,
        path: &Path,
        open: bool,
        vault: &Vault,
        cx: &App,
    ) -> bool {
        let branch = Self::first_child(vault, path).is_some();
        let changed = if open {
            self.expanded.insert(path.to_owned())
        } else {
            branch && self.expanded.remove(path)
        };
        if !changed || !branch {
            return changed;
        }
        let transitions = self.disclosure.transitions.get_mut();
        if cx.reduce_motion() {
            transitions.clear();
        } else {
            let now = cx.background_executor().now();
            let to = if open { 1. } else { 0. };
            let from = transitions.remove(path).map_or(1. - to, |t| t.at(now));
            if from != to {
                transitions.insert(
                    path.to_owned(),
                    Transition {
                        started: now,
                        from,
                        to,
                    },
                );
            }
        }
        changed
    }

    pub(super) fn folder_rows<'a>(&self, vault: &'a Vault, cx: &App) -> Vec<FolderRow<'a>> {
        let now = cx.background_executor().now();
        let mut transitions = self.disclosure.transitions.borrow_mut();
        transitions.retain(|path, transition| {
            !cx.reduce_motion()
                && now.saturating_duration_since(transition.started) < DURATION
                && Self::first_child(vault, path).is_some()
        });
        let animating = !transitions.is_empty();
        let mut rows: Vec<_> = Self::folder_paths(vault)
            .filter_map(|path| {
                let interactive = self.folder_is_visible(path);
                if !interactive
                    && (!animating
                        || !path.ancestors().skip(1).all(|parent| {
                            self.expanded.contains(parent) || transitions.contains_key(parent)
                        }))
                {
                    return None;
                }
                let progress = transitions.get(path).map_or_else(
                    || if self.expanded.contains(path) { 1. } else { 0. },
                    |transition| transition.at(now),
                );
                Some(FolderRow {
                    path,
                    progress,
                    height: ROW_HEIGHT,
                    interactive,
                })
            })
            .collect();
        if animating {
            for i in (0..rows.len()).rev() {
                let FolderRow { path, progress, .. } = rows[i];
                if progress == 1. || !transitions.contains_key(path) {
                    continue;
                }
                let descendants = &mut rows[i + 1..];
                let end = descendants.partition_point(|row| row.path.starts_with(path));
                let descendants = &mut descendants[..end];
                let height = descendants.iter().map(|row| row.height).sum::<Pixels>();
                let mut remaining = height * progress;
                for row in descendants {
                    row.height = row.height.min(remaining);
                    remaining -= row.height;
                }
            }
        }
        rows
    }

    pub(super) fn render_folder_rows<'a>(
        &self,
        vault: &'a Vault,
        window: &Window,
        cx: &App,
    ) -> Vec<FolderRow<'a>> {
        let rows = self.folder_rows(vault, cx);
        let transitions = self.disclosure.transitions.borrow();
        if !transitions.is_empty() {
            window.request_animation_frame();
        }
        if self.disclosure.reveal_cursor.replace(false) && self.tree_focus.is_focused(window) {
            let index = match &self.tree_cursor {
                Location::Templates => Some(0),
                Location::Search => Some(1),
                Location::Trash => Some(2),
                Location::Layout(i) => Some(i + 4),
                Location::Folder(path) => rows.iter().position(|row| row.path == path).map(|i| {
                    self.disclosure
                        .reveal_cursor
                        .set(transitions.keys().any(|branch| branch < path));
                    4 + self.layouts.len() + usize::from(!self.layouts.is_empty()) + i
                }),
            };
            if let Some(index) = index {
                self.folders.scroll_to_item(index);
            }
        }
        rows
    }

    pub(super) fn reveal_tree_cursor(&self) {
        self.disclosure.reveal_cursor.set(true);
    }
}

impl WritingWindow {
    pub(super) fn folder_is_visible(&self, path: &Path) -> bool {
        self.sidebar
            .as_ref()
            .is_some_and(|bar| bar.folder_is_visible(path))
    }

    pub(super) fn toggle_folder(&mut self, path: &Path, window: &Window, cx: &mut Context<Self>) {
        let Some(bar) = self
            .sidebar
            .as_mut()
            .filter(|bar| bar.folder_is_visible(path))
        else {
            return;
        };
        let open = !bar.expanded.contains(path);
        if let Some(search) = &mut bar.tree_search {
            search.opened.retain(|opened| opened != path);
        }
        bar.set_folder_expanded(path, open, self.editor.read(cx).vault(), cx);
        if !open && matches!(&bar.tree_cursor, Location::Folder(cursor) if cursor.starts_with(path))
        {
            bar.tree_cursor = Location::Folder(path.to_owned());
            if bar.tree_focus.is_focused(window) {
                bar.reveal_tree_cursor();
            }
        }
        cx.notify();
    }
}
