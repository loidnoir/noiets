use super::*;
use crate::app::vim::ShellKey;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct TreeSearch {
    start: Location,
    query: String,
    pub(super) opened: Vec<PathBuf>,
}

impl Sidebar {
    pub(super) fn folder_paths(vault: &Vault) -> impl Iterator<Item = &Path> {
        std::iter::once(Path::new("")).chain(vault.folders().iter().map(PathBuf::as_path))
    }

    pub(super) fn folder_is_visible(&self, path: &Path) -> bool {
        path.ancestors()
            .skip(1)
            .all(|parent| self.expanded.contains(parent))
    }

    pub(super) fn visible_folders<'a>(
        &'a self,
        vault: &'a Vault,
    ) -> impl Iterator<Item = &'a Path> {
        Self::folder_paths(vault).filter(|path| self.folder_is_visible(path))
    }

    pub(super) fn first_child<'a>(vault: &'a Vault, path: &Path) -> Option<&'a Path> {
        let index = vault
            .folders()
            .partition_point(|candidate| candidate.as_path() <= path);
        let child = vault.folders().get(index)?.as_path();
        (child.parent() == Some(path)).then_some(child)
    }

    fn tree_rows(&self, vault: &Vault) -> Vec<Location> {
        [Location::Templates, Location::Search, Location::Trash]
            .into_iter()
            .chain((0..self.layouts.len()).map(Location::Layout))
            .chain(
                self.visible_folders(vault)
                    .map(|path| Location::Folder(path.to_owned())),
            )
            .collect()
    }

    fn tree_selection<'a>(&self, rows: &'a [Location]) -> Option<&'a [Location]> {
        let cursor = rows.iter().position(|row| *row == self.tree_cursor)?;
        let anchor = match &self.tree_anchor {
            Some(anchor) => rows.iter().position(|row| row == anchor)?,
            None => cursor,
        };
        Some(&rows[anchor.min(cursor)..=anchor.max(cursor)])
    }

    pub(super) fn tree_visual(&self) -> bool {
        self.tree_anchor.is_some()
    }

    fn tree_folders<'a>(&self, rows: &'a [Location]) -> impl Iterator<Item = &'a Path> {
        self.tree_selection(rows)
            .into_iter()
            .flatten()
            .filter_map(|row| match row {
                Location::Folder(path) if !path.as_os_str().is_empty() => Some(path.as_path()),
                _ => None,
            })
    }

    pub(super) fn visual_tree_folders(&self, vault: &Vault) -> HashSet<PathBuf> {
        if !self.tree_visual() {
            return HashSet::new();
        }
        self.tree_folders(&self.tree_rows(vault))
            .map(Path::to_owned)
            .collect()
    }

    pub(super) fn selected_folders(&self, vault: &Vault) -> Vec<PathBuf> {
        let mut selected: Vec<PathBuf> = Vec::new();
        for path in self.tree_folders(&self.tree_rows(vault)) {
            if !selected
                .last()
                .is_some_and(|parent| path.starts_with(parent))
            {
                selected.push(path.to_owned());
            }
        }
        selected
    }

    pub(super) fn cancel_tree_operator(&mut self) {
        self.tree_anchor = None;
        self.tree_delete = None;
        self.tree_count = 0;
        self.tree_g = false;
    }

    fn tree_search_match(
        &self,
        from: &Location,
        query: &str,
        backwards: bool,
        vault: &Vault,
    ) -> Option<Location> {
        if query.is_empty() {
            return None;
        }
        let query = query.to_lowercase();
        let rows = std::iter::once(Location::Templates)
            .chain((0..self.layouts.len()).map(Location::Layout))
            .chain(Self::folder_paths(vault).map(|path| Location::Folder(path.to_owned())))
            .collect::<Vec<_>>();
        let split = rows
            .iter()
            .position(|row| row == from)
            .map_or(0, |i| i + usize::from(!backwards));
        let (before, after) = rows.split_at(split);
        let matches = |row: &&Location| match row {
            Location::Templates => "templates".contains(&query),
            Location::Layout(i) => single_line(&self.layouts[*i].name)
                .to_lowercase()
                .contains(&query),
            Location::Folder(path) => single_line(&folder_name(vault, path))
                .to_lowercase()
                .contains(&query),
            _ => false,
        };
        if backwards {
            before.iter().rev().chain(after.iter().rev()).find(matches)
        } else {
            after.iter().chain(before).find(matches)
        }
        .cloned()
    }

    fn reveal_tree_match(&mut self, cursor: Location, vault: &Vault, cx: &App) -> Vec<PathBuf> {
        let opened = match &cursor {
            Location::Folder(path) => path
                .ancestors()
                .skip(1)
                .filter(|parent| self.set_folder_expanded(parent, true, vault, cx))
                .map(Path::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        self.tree_cursor = cursor;
        self.reveal_tree_cursor();
        opened
    }

    fn preview_tree_search(&mut self, search: &mut TreeSearch, vault: &Vault, cx: &App) {
        let cursor = self
            .tree_search_match(&search.start, &search.query, false, vault)
            .unwrap_or_else(|| search.start.clone());
        search.opened.retain(|path| {
            if matches!(&cursor, Location::Folder(target) if target != path && target.starts_with(path)) {
                true
            } else {
                self.set_folder_expanded(path, false, vault, cx);
                false
            }
        });
        search
            .opened
            .extend(self.reveal_tree_match(cursor, vault, cx));
    }

    pub(super) fn cancel_tree_search(&mut self, vault: &Vault, cx: &App) {
        if let Some(search) = self.tree_search.take() {
            for path in search.opened {
                self.set_folder_expanded(&path, false, vault, cx);
            }
            self.tree_cursor = search.start;
            self.reveal_tree_cursor();
        }
    }

    pub(in crate::app) fn tree_status(&self, window: &Window) -> Option<String> {
        if !self.visible || !self.tree_focus.is_focused(window) {
            return None;
        }
        if let Some(search) = &self.tree_search {
            return Some(format!("TREE · NORMAL  /{}", search.query));
        }
        let mode = if self.tree_visual() {
            "TREE · VISUAL"
        } else {
            "TREE · NORMAL"
        };
        Some(if self.tree_count > 0 {
            format!("{mode} {}", self.tree_count)
        } else {
            mode.to_owned()
        })
    }

    fn prepare_tree_focus(&mut self, vault: &Vault) {
        self.cancel_tree_operator();
        let rows = self.tree_rows(vault);
        if !rows.contains(&self.tree_cursor) {
            self.tree_cursor = match &self.tree_cursor {
                Location::Folder(path) => path
                    .ancestors()
                    .skip(1)
                    .map(|path| Location::Folder(path.to_owned()))
                    .find(|parent| rows.contains(parent))
                    .unwrap_or(Location::Folder(PathBuf::new())),
                _ => self.location.clone(),
            };
        }
        self.reveal_tree_cursor();
    }

    pub(super) fn focused_note(&self) -> Option<usize> {
        let active = if self.location == Location::Trash {
            self.trash.preview.as_ref().map(|p| p.index)
        } else {
            self.active
        };
        self.results.len().checked_sub(1).map(|last| {
            self.note_cursor
                .map(|index| index.min(last))
                .or_else(|| self.results.iter().position(|&i| Some(i) == active))
                .unwrap_or(0)
        })
    }

    pub(super) fn focus_list(&self, window: &mut Window, cx: &mut Context<WritingWindow>) {
        if let Some(row) = self.focused_note() {
            self.notes.scroll_to_item(row, ScrollStrategy::Center);
        }
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    pub(in crate::app) fn focused_pane(&self, window: &Window, cx: &App) -> crate::app::vim::Pane {
        use crate::app::vim::Pane;
        if self.tree_focus.is_focused(window) {
            Pane::Tree
        } else if self.list_focus.is_focused(window)
            || self.filter.focus_handle(cx).is_focused(window)
        {
            Pane::List
        } else {
            Pane::Content
        }
    }

    pub(in crate::app) fn vim_focused(&self, window: &Window) -> bool {
        self.vim_pane_label(window).is_some()
    }

    pub(in crate::app) fn vim_pane_label(&self, window: &Window) -> Option<&'static str> {
        if self.visible && self.tree_focus.is_focused(window) {
            Some("TREE")
        } else if self.visible && self.list_focus.is_focused(window) {
            Some("LIST")
        } else {
            None
        }
    }
}

impl WritingWindow {
    pub(super) fn tree_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        let Some(search) = &mut bar.tree_search else {
            return;
        };
        let key = &event.keystroke;
        let text = key.key_char.as_deref();
        if key.modifiers.platform || key.modifiers.control || key.modifiers.alt && text.is_none() {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let vault = self.editor.read(cx).vault();
        match (!key.modifiers.alt).then_some(key.key.as_str()) {
            Some("escape") => bar.cancel_tree_search(vault, cx),
            Some("enter") => {
                if event.is_held {
                    return;
                }
                let query = bar.tree_search.take().unwrap().query;
                if !query.is_empty() {
                    bar.tree_search_query = query;
                }
            }
            Some("backspace") if search.query.is_empty() => bar.cancel_tree_search(vault, cx),
            name => {
                match name {
                    Some("backspace") => {
                        let (i, _) = search.query.grapheme_indices(true).next_back().unwrap();
                        search.query.truncate(i);
                    }
                    Some("space") => search.query.push(' '),
                    _ if let Some(text) = text => {
                        if text.is_empty() || text.chars().any(char::is_control) {
                            return;
                        }
                        search.query.push_str(text);
                    }
                    Some(name) => {
                        let mut chars = name.chars();
                        let Some(ch) = chars
                            .next()
                            .filter(|ch| !ch.is_control() && chars.next().is_none())
                        else {
                            return;
                        };
                        search.query.push(if key.modifiers.shift {
                            ch.to_ascii_uppercase()
                        } else {
                            ch
                        });
                    }
                    None => return,
                }
                let mut search = bar.tree_search.take().unwrap();
                bar.preview_tree_search(&mut search, vault, cx);
                bar.tree_search = Some(search);
            }
        }
        cx.notify();
    }

    pub(super) fn tree_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        if !bar.visible || !bar.tree_focus.is_focused(window) || !self.editor.read(cx).vim_enabled()
        {
            return;
        }
        let key = &event.keystroke;
        let name = key.key.as_str();
        if name == "enter" && key.modifiers == Modifiers::default() {
            cx.stop_propagation();
            window.prevent_default();
            if !event.is_held {
                self.navigate_tree(ShellKey::Enter, cx);
            }
            return;
        }
        let pending_delete = bar.tree_delete.take();
        let pending_g = std::mem::take(&mut bar.tree_g);
        let count = std::mem::take(&mut bar.tree_count);
        if count > 0 {
            cx.notify();
        }
        let plain = key.modifiers == Modifiers::default();
        let direct_focus = matches!(name, "j" | "k")
            && key.modifiers
                == (Modifiers {
                    control: true,
                    ..Default::default()
                });
        let visual = name == "v"
            && (plain
                || key.modifiers
                    == (Modifiers {
                        shift: true,
                        ..Default::default()
                    }));
        let digit = (plain && name.len() == 1 && name.as_bytes()[0].is_ascii_digit())
            .then(|| usize::from(name.as_bytes()[0] - b'0'))
            .filter(|&digit| digit > 0 || count > 0);
        if !direct_focus
            && !visual
            && digit.is_none()
            && !(plain && matches!(name, "escape" | "g" | "d" | "x" | "delete" | "backspace"))
        {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if self.prompting
            || (event.is_held && (visual || matches!(name, "d" | "x" | "delete" | "backspace")))
        {
            return;
        }
        if let Some(digit) = digit {
            bar.tree_count = (count * 10 + digit).min(9999);
            cx.notify();
        } else if visual {
            bar.tree_anchor = if bar.tree_visual() {
                None
            } else {
                let vault = self.editor.read(cx).vault();
                bar.tree_rows(vault)
                    .contains(&bar.tree_cursor)
                    .then(|| bar.tree_cursor.clone())
            };
            cx.notify();
        } else if name == "escape" || direct_focus {
            if !direct_focus
                && (bar.tree_visual() || pending_delete.is_some() || pending_g || count > 0)
            {
                bar.cancel_tree_operator();
            } else if !event.is_held {
                bar.cancel_tree_operator();
                window.focus(&self.content_focus(cx), cx);
                self.pulse_focus(window, cx);
            }
            cx.notify();
        } else if name == "g" {
            bar.tree_g = true;
        } else {
            self.trash_tree_selection(name == "d", pending_delete, window, cx);
        }
    }

    fn trash_tree_selection(
        &mut self,
        chord: bool,
        pending: Option<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bar = self.sidebar.as_mut().unwrap();
        let vault = self.editor.read(cx).vault();
        if bar.tree_visual() {
            let paths = bar.selected_folders(vault);
            let first = paths.first().and_then(|path| {
                let rows = bar
                    .folder_rows(vault, cx)
                    .into_iter()
                    .filter(|row| row.interactive)
                    .enumerate()
                    .filter_map(|(index, row)| (row.height > px(0.)).then_some((row.path, index)))
                    .collect::<HashMap<_, _>>();
                let first = *rows.get(path.as_path())?;
                paths
                    .iter()
                    .all(|path| rows.contains_key(path.as_path()))
                    .then_some(first)
            });
            if let Some(first) = first {
                if chord && pending.as_ref() != Some(&bar.tree_cursor) {
                    bar.tree_delete = Some(bar.tree_cursor.clone());
                } else {
                    bar.cancel_tree_operator();
                    cx.notify();
                    self.request_trash_folders(paths, first, window, cx);
                }
            }
            return;
        }
        match &bar.tree_cursor {
            Location::Layout(index) if chord && *index < bar.layouts.len() => {
                if pending.as_ref() == Some(&bar.tree_cursor) {
                    let index = *index;
                    self.request_delete_layout(index, window, cx);
                } else {
                    bar.tree_delete = Some(bar.tree_cursor.clone());
                }
            }
            Location::Folder(path) if !path.as_os_str().is_empty() => {
                let Some((row, _)) = bar
                    .folder_rows(vault, cx)
                    .into_iter()
                    .filter(|row| row.interactive)
                    .enumerate()
                    .find(|(_, row)| row.path == path && row.height > px(0.))
                else {
                    return;
                };
                if chord && pending.as_ref() != Some(&bar.tree_cursor) {
                    bar.tree_delete = Some(bar.tree_cursor.clone());
                } else {
                    let path = path.clone();
                    self.request_trash_item(path, Some(row), window, cx);
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn transfer_pane(
        &mut self,
        left: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content = self.content_focus(cx);
        let Some(bar) = self.sidebar.as_mut().filter(|bar| bar.visible) else {
            return;
        };
        if bar.tree_focus.is_focused(window) {
            if left {
                return;
            }
            bar.focus_list(window, cx);
        } else if bar.list_focus.is_focused(window)
            || bar.filter.focus_handle(cx).is_focused(window)
        {
            bar.note_keys = Default::default();
            if left {
                bar.prepare_tree_focus(self.editor.read(cx).vault());
                window.focus(&bar.tree_focus, cx);
                cx.notify();
            } else {
                window.focus(&content, cx);
                cx.notify();
            }
        } else if content.is_focused(window) && left {
            bar.slide = None;
            bar.focus_list(window, cx);
        } else {
            return;
        }
        self.pulse_focus(window, cx);
    }

    pub(in crate::app) fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompting || self.commands.is_some() || self.context_menu.is_some() {
            return;
        }
        if let Some(bar) = self.sidebar.as_mut() {
            if bar.naming && bar.name.focus_handle(cx).is_focused(window)
                || bar.tree_search.is_some()
                || bar.picker.is_some()
            {
                return;
            }
            if !bar.visible {
                bar.toggle(cx);
            }
            let changing_panes = !bar.list_focus.is_focused(window);
            window.focus(&bar.filter.focus_handle(cx), cx);
            if changing_panes {
                self.pulse_focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(in crate::app) fn navigate_sidebar(
        &mut self,
        key: ShellKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        if key == ShellKey::SaveLayout && bar.filter.focus_handle(cx).is_focused(window) {
            match bar.location {
                Location::Search if !bar.naming => self.begin_layout(window, cx),
                Location::Layout(_) => self.persist_layout(window, cx),
                _ => (),
            }
        } else if bar.visible && bar.tree_focus.is_focused(window) {
            self.navigate_tree(key, cx);
        } else if bar.visible && bar.list_focus.is_focused(window) {
            if matches!(
                key,
                ShellKey::Down | ShellKey::Up | ShellKey::First | ShellKey::Last
            ) {
                self.move_note_cursor(key, window, cx);
            } else if matches!(key, ShellKey::Enter | ShellKey::Open)
                && let Some(row) = bar.focused_note()
            {
                bar.note_keys = Default::default();
                let index = bar.results[row];
                if bar.location == Location::Trash {
                    self.preview_trash(index, None, window, cx);
                } else {
                    let path = self.editor.read(cx).vault().summaries()[index]
                        .note
                        .path
                        .clone();
                    self.choose_note(path, window, cx);
                }
                if self.content_focus(cx).is_focused(window) {
                    self.pulse_focus(window, cx);
                }
            }
        } else {
            self.navigate_preview(key, window, cx);
        }
    }

    fn navigate_tree(&mut self, key: ShellKey, cx: &mut Context<Self>) {
        if self.prompting {
            return;
        }
        let bar = self.sidebar.as_mut().unwrap();
        let vault = self.editor.read(cx).vault();
        bar.tree_delete = None;
        bar.tree_g = false;
        let count = std::mem::take(&mut bar.tree_count);
        match key {
            ShellKey::TreeSearch => {
                bar.cancel_tree_operator();
                bar.tree_search = Some(TreeSearch {
                    start: bar.tree_cursor.clone(),
                    query: String::new(),
                    opened: Vec::new(),
                });
                cx.notify();
                return;
            }
            ShellKey::TreeNextMatch | ShellKey::TreePreviousMatch => {
                if bar.tree_visual() && bar.tree_selection(&bar.tree_rows(vault)).is_none() {
                    bar.cancel_tree_operator();
                }
                if let Some(cursor) = bar.tree_search_match(
                    &bar.tree_cursor,
                    &bar.tree_search_query,
                    key == ShellKey::TreePreviousMatch,
                    vault,
                ) {
                    bar.reveal_tree_match(cursor, vault, cx);
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        let rows = bar.tree_rows(vault);
        let index = rows.iter().position(|row| *row == bar.tree_cursor);
        match key {
            ShellKey::Enter | ShellKey::Open => {
                bar.cancel_tree_operator();
                if let Some(index) = index {
                    if key == ShellKey::Open
                        && bar.location == rows[index]
                        && let Location::Folder(path) = &rows[index]
                    {
                        bar.set_folder_expanded(path, true, vault, cx);
                    } else {
                        self.activate_location(rows[index].clone(), key == ShellKey::Enter, cx);
                    }
                }
            }
            ShellKey::TreeLeft => {
                bar.cancel_tree_operator();
                if index.is_some() {
                    for _ in 0..count.max(1) {
                        let Location::Folder(path) = bar.tree_cursor.clone() else {
                            break;
                        };
                        if bar.set_folder_expanded(&path, false, vault, cx) {
                            continue;
                        }
                        let Some(parent) = path.parent() else { break };
                        bar.tree_cursor = Location::Folder(parent.to_owned());
                    }
                }
            }
            ShellKey::Down | ShellKey::Up | ShellKey::First | ShellKey::Last => {
                let last = rows.len() - 1;
                let steps = count.max(1);
                let next = match key {
                    ShellKey::Down => index
                        .map_or(steps - 1, |i| i.saturating_add(steps))
                        .min(last),
                    ShellKey::Up => index.map_or(0, |i| i.saturating_sub(steps)),
                    ShellKey::Last if bar.tree_visual() => last,
                    ShellKey::First | ShellKey::Last if count > 0 => (count - 1).min(last),
                    ShellKey::First => 0,
                    _ => last,
                };
                if bar.tree_visual() && bar.tree_selection(&rows).is_none() {
                    bar.cancel_tree_operator();
                }
                bar.tree_cursor = rows[next].clone();
            }
            _ => {}
        }
        self.sidebar.as_ref().unwrap().reveal_tree_cursor();
        cx.notify();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{LayoutStore, Location, SavedLayout, Vault, WritingWindow};
    use gpui::{KeyDownEvent, Keystroke, TestApp};
    use std::{
        fs, io,
        path::{Path, PathBuf},
    };

    #[test]
    fn tree_counts_and_visual_ranges_follow_visible_rows_without_activating_them() -> io::Result<()>
    {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        fs::create_dir_all(root.path().join("A/Child"))?;
        fs::create_dir(root.path().join("B"))?;
        fs::write(root.path().join("A/Child/Note.md"), "A")?;
        let mut vault = Vault::with_cache(root.path(), state.path())?;
        vault.open_note("A/Child/Note.md")?;
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Note".into(),
                |_| Ok(LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        let cursor =
            |s: &WritingWindow, _: &gpui::App| s.sidebar.as_ref().unwrap().tree_cursor.clone();
        let status =
            |s: &mut WritingWindow, w: &mut gpui::Window, cx: &mut gpui::Context<WritingWindow>| {
                s.vim_status(w, cx).unwrap()
            };
        shell.simulate_keystrokes("ctrl-h ctrl-h 2 h");
        assert_eq!(shell.read(cursor), Location::Folder("A".into()));
        shell.simulate_keystrokes("g g 5 g g");
        assert_eq!(shell.read(cursor), Location::Folder("A".into()));
        assert_eq!(shell.update(status), "TREE · NORMAL");
        shell.simulate_keystroke("3");
        assert_eq!(shell.update(status), "TREE · NORMAL 3");
        shell.simulate_keystroke("shift-g");
        assert_eq!(shell.read(cursor), Location::Trash);
        shell.simulate_keystrokes("2 j shift-v 2 shift-g");
        assert_eq!(shell.read(cursor), Location::Folder("B".into()));
        assert_eq!(shell.update(status), "TREE · VISUAL");
        shell.simulate_keystrokes("3 k");
        assert_eq!(shell.read(cursor), Location::Trash);
        shell.simulate_keystrokes("escape g escape");
        shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert!(bar.tree_focus.is_focused(w));
            assert_eq!(bar.location, Location::Folder("A/Child".into()));
            assert_eq!(
                s.editor.read(cx).vault().current_path(),
                Some(Path::new("A/Child/Note.md"))
            );
        });
        shell.simulate_keystroke("escape");
        shell.update(|s, w, cx| assert!(s.content_focus(cx).is_focused(w)));
        for key in ["ctrl-j", "ctrl-k"] {
            shell.simulate_keystrokes("ctrl-h ctrl-h v 2");
            shell.simulate_keystroke(key);
            shell.update(|s, w, cx| {
                assert!(s.content_focus(cx).is_focused(w), "{key}");
                let bar = s.sidebar.as_ref().unwrap();
                assert!(!bar.tree_visual());
                assert_eq!(bar.tree_count, 0);
            });
        }
        Ok(())
    }

    #[test]
    fn tree_trash_targets_highlight_not_location_and_preserves_other_drafts() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir_all(dir.join("A/Child"))?;
        fs::create_dir(dir.join("B"))?;
        fs::write(dir.join("A/Child/Note.md"), "Original A")?;
        fs::write(dir.join("B/Note.md"), "Original B")?;
        fs::write(dir.join("Other.md"), "Original other")?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        for (path, draft) in [
            ("A/Child/Note.md", "Draft A"),
            ("Other.md", "Draft other"),
            ("B/Note.md", "Draft B"),
        ] {
            vault.open_note(path)?;
            vault.edit(draft)?;
        }
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Note".into(),
                |_| Ok(LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.simulate_keystrokes("ctrl-h ctrl-h k d");
        assert!(!app.has_pending_prompt());
        for (keys, answer, cursor) in [("d", "Cancel", "A"), ("x", "Save and Move to Trash", "B")] {
            shell.simulate_keystrokes(keys);
            assert!(app.has_pending_prompt(), "{keys}");
            assert_eq!(
                fs::read_to_string(dir.join("A/Child/Note.md"))?,
                "Original A"
            );
            app.simulate_prompt_answer(answer);
            app.run_until_parked();
            assert!(!app.has_pending_prompt());
            assert_eq!(dir.join("A").exists(), answer == "Cancel");
            assert_eq!(fs::read_to_string(dir.join("B/Note.md"))?, "Original B");
            assert_eq!(fs::read_to_string(dir.join("Other.md"))?, "Original other");
            shell.update(|s, w, cx| -> io::Result<()> {
                let bar = s.sidebar.as_ref().unwrap();
                assert!(bar.tree_focus.is_focused(w));
                assert_eq!(bar.location, Location::Folder("B".into()));
                assert_eq!(bar.tree_cursor, Location::Folder(cursor.into()));
                let vault = s.editor.read(cx).vault();
                assert_eq!(vault.current_path(), Some(Path::new("B/Note.md")));
                assert_eq!(vault.text(), Some("Draft B"));
                assert_eq!(vault.draft_text(Path::new("Other.md")), Some("Draft other"));
                let entries = vault.trash_entries()?;
                if answer == "Cancel" {
                    assert!(entries.is_empty());
                    assert_eq!(
                        vault.draft_text(Path::new("A/Child/Note.md")),
                        Some("Draft A")
                    );
                } else {
                    assert_eq!(entries.len(), 1);
                    assert!(entries[0].is_folder);
                    assert_eq!(entries[0].original, Path::new("A"));
                    assert_eq!(
                        vault.read_trashed(&entries[0], Path::new("A/Child/Note.md"))?,
                        "Draft A"
                    );
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn tree_trash_rejects_protected_rows_and_clears_interrupted_delete() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir_all(dir.join("A/Child"))?;
        fs::create_dir(dir.join("B"))?;
        fs::write(dir.join("A/Child/Note.md"), "A")?;
        fs::write(dir.join("B/Note.md"), "B")?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note("B/Note.md")?;
        let store = LayoutStore::new(state.path());
        store.save(&[SavedLayout {
            name: "A".into(),
            query: "".into(),
        }])?;
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Note".into(),
                |_| Ok(store),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        let a = Location::Folder("A".into());
        shell.simulate_keystrokes("ctrl-h ctrl-h k");
        for keys in ["d escape d", "d j d", "d g d", "d ctrl-l ctrl-h d"] {
            shell.update(|s, w, _| {
                let bar = s.sidebar.as_mut().unwrap();
                assert!(bar.tree_focus.is_focused(w));
                bar.cancel_tree_operator();
                bar.tree_cursor = a.clone();
            });
            shell.simulate_keystrokes(keys);
            assert!(!app.has_pending_prompt(), "{keys}");
        }
        shell.simulate_keystrokes("escape d");
        for key in ["d", "x", "delete", "backspace"] {
            shell.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse(key).unwrap(),
                is_held: true,
                prefer_character_input: false,
            });
            assert!(!app.has_pending_prompt(), "held {key}");
        }
        shell.simulate_keystroke("d");
        assert!(!app.has_pending_prompt());
        for location in [
            Location::Trash,
            Location::Search,
            Location::Layout(0),
            Location::Folder(PathBuf::new()),
            Location::Folder("A/Child".into()),
            Location::Folder("Missing".into()),
        ] {
            shell.update(|s, _, _| {
                let bar = s.sidebar.as_mut().unwrap();
                bar.cancel_tree_operator();
                bar.tree_cursor = location.clone();
            });
            let keys = if matches!(location, Location::Layout(_)) {
                "x delete backspace v d d"
            } else {
                "d d x delete backspace v d"
            };
            shell.simulate_keystrokes(keys);
            assert!(!app.has_pending_prompt(), "{location:?}");
            shell.read(|s, _| assert!(s.sidebar.as_ref().unwrap().tree_delete.is_none()));
        }
        shell.update(|s, _, cx| {
            let bar = s.sidebar.as_mut().unwrap();
            let child = Location::Folder("A/Child".into());
            bar.expanded.insert("A".into());
            bar.tree_cursor = child.clone();
            bar.tree_anchor = Some(child);
            assert!(bar.set_folder_expanded(Path::new("A"), false, s.editor.read(cx).vault(), cx));
        });
        shell.simulate_keystrokes("d d");
        assert!(!app.has_pending_prompt(), "closing child");
        shell.update(|s, _, _| {
            let bar = s.sidebar.as_mut().unwrap();
            bar.cancel_tree_operator();
            bar.tree_cursor = a;
        });
        for key in ["delete", "backspace"] {
            shell.simulate_keystroke(key);
            assert!(app.has_pending_prompt(), "{key}");
            app.simulate_prompt_answer("Cancel");
            app.run_until_parked();
        }
        shell.update(|s, _, cx| s.editor.update(cx, |e, cx| e.set_vim(false, cx)));
        shell.simulate_keystrokes("d d x delete backspace");
        assert!(!app.has_pending_prompt());
        assert!(!dir.join(".trash").exists());
        Ok(())
    }
}
