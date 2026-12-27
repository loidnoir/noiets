use super::*;
use noiets_core::TrashTarget;

#[cfg(all(test, target_os = "macos"))]
mod tests;

impl WritingWindow {
    pub(super) fn item_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if mods.platform
            || mods.control
            || mods.alt
            || !matches!(key.key.as_str(), "r" | "m")
            || mods.shift && key.key != "r"
        {
            return;
        }
        let Some(bar) = self.sidebar.as_mut().filter(|bar| bar.visible) else {
            return;
        };
        let tree = bar.tree_focus.is_focused(window);
        if !tree && (!bar.list_focus.is_focused(window) || bar.location == Location::Trash) {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let editor = self.editor.read(cx);
        if event.is_held
            || self.prompting
            || !editor.vim_enabled()
            || bar.revision != editor.revision()
        {
            return;
        }
        let vault = editor.vault();
        if mods.shift {
            let highlighted = bar.highlighted_path(vault);
            bar.cancel_tree_operator();
            bar.note_keys = Default::default();
            match self.editor.update(cx, |editor, cx| editor.rescan(cx)) {
                Ok(()) => bar.refresh_paths(self.editor.read(cx), highlighted.as_deref(), cx),
                Err(err) => bar.message = Some(format!("Cannot refresh vault: {err}")),
            }
            cx.notify();
            return;
        }
        let moving = key.key == "m";
        if moving && !tree && bar.location == Location::Templates {
            return;
        }
        let paths = if tree {
            if let Location::Layout(index) = bar.tree_cursor
                && !bar.tree_visual()
            {
                bar.cancel_tree_operator();
                if !moving {
                    self.request_rename_layout(index, window, cx);
                }
                return;
            }
            bar.selected_folders(vault)
        } else {
            let Some(row) = bar.focused_note() else {
                return;
            };
            let range = bar.note_keys.selection(row).unwrap_or(row..row + 1);
            bar.results[range]
                .iter()
                .map(|&index| vault.summaries()[index].note.path.clone())
                .collect()
        };
        if paths.is_empty() {
            bar.cancel_tree_operator();
            bar.note_keys = Default::default();
            cx.notify();
            return;
        }
        let targets = paths
            .iter()
            .map(|path| {
                if tree {
                    vault.trash_target(path)
                } else if moving {
                    vault.listed_trash_target(path)
                } else {
                    vault.listed_rename_target(path)
                }
            })
            .collect::<std::io::Result<Vec<_>>>();
        cx.notify();
        match targets {
            Ok(targets) if targets.iter().all(|target| target.is_folder() == tree) => {
                self.show_item_panel(targets, moving, window, cx);
                return;
            }
            Ok(_) => bar.message = Some("Item changed on disk. Press R to refresh.".into()),
            Err(err) => bar.message = Some(format!("Cannot select item: {err}")),
        }
        bar.cancel_tree_operator();
        bar.note_keys = Default::default();
    }

    pub(in crate::app) fn rename_items(
        &mut self,
        targets: Vec<TrashTarget>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let base = name.trim();
        if base.is_empty() {
            return;
        }
        let batch = targets.len() > 1;
        self.relocate_items(targets, window, cx, |editor, target, i, cx| {
            if batch {
                editor.rename_item(target, &format!("{base}-{}", i + 1), cx)
            } else {
                editor.rename_item(target, base, cx)
            }
        });
    }

    pub(in crate::app) fn move_items(
        &mut self,
        targets: Vec<TrashTarget>,
        folder: Option<&TrashTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.relocate_items(targets, window, cx, |editor, target, _, cx| {
            editor.move_item(target, folder, cx)
        });
    }

    fn relocate_items(
        &mut self,
        targets: Vec<TrashTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl Fn(
            &mut Editor,
            &TrashTarget,
            usize,
            &mut Context<Editor>,
        ) -> std::io::Result<PathBuf>,
    ) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        if self.prompting || targets.is_empty() {
            return;
        }
        let folders = targets[0].is_folder();
        let mut last = None;
        let mut failures = Vec::new();
        let mut stopped = None;
        self.editor.update(cx, |editor, cx| {
            for (i, target) in targets.iter().enumerate() {
                let result = operation(editor, target, i, cx);
                if let Some(dest) = Editor::relocated_path(&result) {
                    if folders {
                        bar.remap_folder(target.path(), dest);
                    }
                    last = Some(dest.to_owned());
                }
                if let Err(err) = result {
                    if err
                        .get_ref()
                        .is_some_and(|e| e.is::<noiets_core::PartialRelocation>())
                    {
                        let mut message =
                            format!("Stopped at {} of {}. {err}", i + 1, targets.len());
                        if let Err(refresh) = editor.rescan(cx) {
                            message.push_str(&format!(" Cannot refresh vault: {refresh}"));
                        }
                        stopped = Some(message);
                        break;
                    }
                    failures.push(format!("{}: {err}", target.path().display()));
                }
            }
        });
        if let Some(path) = last.as_deref() {
            if folders {
                bar.tree_cursor = Location::Folder(path.to_owned());
            } else if let Location::Folder(folder) = &mut bar.location
                && let Some(parent) = path.parent()
                && parent != folder
            {
                *folder = parent.to_owned();
                bar.filter.update(cx, |field, cx| field.set_text("", cx));
                bar.tree_cursor = bar.location.clone();
            }
            let vault = self.editor.read(cx).vault();
            self.title = crate::app::open_vault::initial_title(vault);
            window.set_window_title(&self.title);
            for parent in path.ancestors().skip(1) {
                bar.set_folder_expanded(parent, true, vault, cx);
            }
            bar.reveal_tree_cursor();
        }
        bar.refresh_paths(self.editor.read(cx), last.as_deref(), cx);
        if stopped.is_some() {
            bar.message = stopped;
        } else if let Some(first) = failures.first() {
            bar.message = Some(if targets.len() == 1 {
                first.clone()
            } else {
                format!("{} of {} failed. {first}", failures.len(), targets.len())
            });
        }
        cx.notify();
    }
}

impl Sidebar {
    pub(in crate::app) fn take_visual_selection(&mut self) -> VisualSelection {
        let selection = VisualSelection {
            revision: self.revision,
            tree_anchor: self.tree_anchor.take(),
            note_anchor: self.note_keys.anchor,
        };
        self.cancel_tree_operator();
        self.note_keys = Default::default();
        selection
    }

    pub(in crate::app) fn restore_selection(
        &mut self,
        selection: VisualSelection,
        window: &Window,
    ) {
        if selection.revision != self.revision || !self.visible {
            return;
        }
        if self.tree_focus.is_focused(window) {
            self.tree_anchor = selection.tree_anchor;
        } else if self.list_focus.is_focused(window) {
            self.note_keys.anchor = selection.note_anchor.filter(|&i| i < self.results.len());
        }
    }

    fn highlighted_path(&self, vault: &Vault) -> Option<PathBuf> {
        if self.location == Location::Trash {
            return None;
        }
        let index = self.results[self.focused_note()?];
        Some(vault.summaries()[index].note.path.clone())
    }

    fn remap_folder(&mut self, source: &Path, dest: &Path) {
        let remap = |path: &mut PathBuf| {
            if let Ok(suffix) = path.strip_prefix(source) {
                *path = if suffix.as_os_str().is_empty() {
                    dest.to_owned()
                } else {
                    dest.join(suffix)
                };
            }
        };
        if let Location::Folder(path) = &mut self.location {
            remap(path);
        }
        self.expanded = self
            .expanded
            .drain()
            .map(|mut path| {
                remap(&mut path);
                path
            })
            .collect();
    }

    fn refresh_paths(&mut self, editor: &Editor, highlight: Option<&Path>, cx: &App) {
        let vault = editor.vault();
        self.revision = editor.revision();
        if self.store.is_some() {
            self.message = None;
        }
        self.expanded.retain(|path| {
            path.as_os_str().is_empty() || vault.folders().binary_search(path).is_ok()
        });
        for location in [&mut self.location, &mut self.tree_cursor] {
            if let Location::Folder(path) = location {
                while !path.as_os_str().is_empty() && vault.folders().binary_search(path).is_err() {
                    path.pop();
                }
            }
        }
        if self.location == Location::Trash {
            return;
        }
        let previous = self.note_cursor;
        self.reload(vault, self.filter.read(cx).text());
        self.note_cursor = highlight
            .and_then(|path| vault.summary_index(path))
            .and_then(|index| self.results.iter().position(|&i| i == index))
            .or_else(|| Some(previous?.min(self.results.len().checked_sub(1)?)));
        if let Some(row) = self.note_cursor {
            self.notes.scroll_to_item(row, ScrollStrategy::Center);
        }
    }
}
