use super::*;
use crate::app::vim::ShellKey;
use noiets_core::{TrashEntry, TrashTarget};
use noiets_editor::{MarkdownPreview, theme::Metrics};

pub(super) enum TrashRequest {
    Item {
        target: TrashTarget,
        tree_row: Option<usize>,
    },
    Folders {
        targets: Vec<TrashTarget>,
        tree_row: usize,
    },
    Notes(Vec<TrashTarget>),
}

impl TrashRequest {
    fn targets(&self) -> &[TrashTarget] {
        match self {
            Self::Item { target, .. } => std::slice::from_ref(target),
            Self::Folders { targets, .. } | Self::Notes(targets) => targets,
        }
    }
}

#[derive(Default)]
pub(super) struct Collection {
    pub entries: Vec<TrashEntry>,
    pub preview: Option<Preview>,
    bodies: Vec<Vec<OnceCell<String>>>,
}

pub(super) struct Preview {
    pub index: usize,
    note: Option<usize>,
    child_cursor: usize,
    text: Option<MarkdownPreview>,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl Collection {
    pub(super) fn matches(&self, query: &Query) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let path = entry.original.to_string_lossy().to_lowercase();
                let matches = query.terms.iter().all(|term| match term.split_once(':') {
                    Some(("folder", folder)) if entry.is_folder => {
                        Query::matches_folder(&path, folder)
                    }
                    Some(("title", title)) if entry.is_folder => entry
                        .original
                        .file_name()
                        .is_some_and(|s| s.to_string_lossy().to_lowercase().contains(title)),
                    _ => path.contains(term),
                }) || entry
                    .notes
                    .iter()
                    .zip(&self.bodies[i])
                    .any(|(note, body)| query.matches(note, body));
                matches.then_some(i)
            })
            .collect()
    }
}

impl Sidebar {
    pub(super) fn load_trash(&mut self, vault: &Vault, filter: &str) {
        self.trash = Collection::default();
        match vault.trash_entries() {
            Ok(entries) => {
                self.trash.bodies = entries
                    .iter()
                    .map(|item| vec![OnceCell::new(); item.notes.len()])
                    .collect();
                self.trash.entries = entries;
            }
            Err(err) => self.message = Some(format!("Cannot open Trash: {err}")),
        }
        self.refresh(vault, filter);
    }

    pub(in crate::app) fn previewing(&self) -> bool {
        self.trash.preview.is_some()
    }

    pub(in crate::app) fn selected_folder(&self) -> Option<&Path> {
        match &self.location {
            Location::Templates => Some(Path::new(TEMPLATES)),
            Location::Folder(path) if !path.as_os_str().is_empty() => Some(path),
            _ => None,
        }
    }

    pub(in crate::app) fn trash_view(
        &self,
        colors: Palette,
        vim: bool,
        blurred: bool,
        window: &Window,
        cx: &Context<WritingWindow>,
    ) -> Option<Div> {
        let preview = self.trash.preview.as_ref()?;
        let index = preview.index;
        let entry = self.trash.entries.get(index)?;
        let note = preview.note.and_then(|i| entry.notes.get(i));
        let path = note.map_or(&entry.original, |item| &item.note.path);
        let action = |label: &'static str| {
            div()
                .id(label)
                .cursor_pointer()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(colors.heading))
                .hover(|s| s.underline())
                .child(label)
        };
        let controls = div()
            .flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .px(px(Metrics::GUTTER))
            .pb(px(10.))
            .text_size(px(Metrics::LABEL))
            .text_color(rgb(colors.muted))
            .when(entry.is_folder && note.is_some(), |d| {
                d.child(action("Back").on_click(
                    cx.listener(move |this, _, w, cx| this.preview_trash(index, None, w, cx)),
                ))
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(single_line(&path.to_string_lossy()).into_owned()),
            )
            .child(
                action(if entry.is_folder {
                    "Restore Folder"
                } else {
                    "Restore"
                })
                .on_click(cx.listener(|this, _, w, cx| this.restore_trash(w, cx))),
            )
            .child(
                action("Done").on_click(cx.listener(|this, _, w, cx| this.dismiss_preview(w, cx))),
            );
        let mut content = div()
            .id("trash-preview")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&preview.scroll)
            .px(px(Metrics::GUTTER))
            .py(px(20.))
            .border_t_1()
            .border_color(rgb(colors.marker).opacity(0.2))
            .text_size(px(Metrics::FONT))
            .line_height(px(Metrics::LINE));
        let row = || div().mx_auto().w_full().max_w(px(Metrics::WIDTH));
        if let Some(text) = &preview.text {
            content = content.child(text.clone().blurred_backdrop(blurred));
        } else if entry.is_folder {
            content = content.child(row().font_weight(FontWeight::SEMIBOLD).mb(px(10.)).child(
                if entry.notes.is_empty() {
                    "No Markdown notes in this folder"
                } else {
                    "Notes in this folder"
                },
            ));
            for (i, note) in entry.notes.iter().enumerate() {
                let relative = note
                    .note
                    .path
                    .strip_prefix(&entry.original)
                    .unwrap_or(&note.note.path);
                content = content.child(
                    row()
                        .id(("trashed-child", i))
                        .cursor_pointer()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded_md()
                        .hover(|s| s.bg(rgb(colors.marker).opacity(0.1)))
                        .when(
                            vim && preview.focus.is_focused(window) && i == preview.child_cursor,
                            |row| row.bg(rgb(colors.heading).opacity(0.20)),
                        )
                        .child(
                            div()
                                .truncate()
                                .child(single_line(&note.note.name).into_owned()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(colors.muted))
                                .text_size(px(12.))
                                .child(single_line(&relative.to_string_lossy()).into_owned()),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.preview_trash(index, Some(i), w, cx)
                        })),
                );
            }
        }
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .track_focus(&preview.focus)
                .key_context(if vim {
                    "TrashPreview NoietsVimShell"
                } else {
                    "TrashPreview"
                })
                .child(controls)
                .child(content),
        )
    }
}

impl WritingWindow {
    pub(in crate::app) fn content_focus(&self, cx: &App) -> FocusHandle {
        self.sidebar
            .as_ref()
            .and_then(|bar| bar.trash.preview.as_ref())
            .map_or_else(|| self.editor.focus_handle(cx), |p| p.focus.clone())
    }

    pub(in crate::app) fn open_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &mut self.sidebar {
            bar.visible = true;
        }
        self.browse(Location::Trash, window, cx);
    }

    pub(in crate::app) fn request_trash(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_trash_item(path, None, window, cx);
    }

    pub(super) fn request_trash_item(
        &mut self,
        path: PathBuf,
        tree_row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting || self.sidebar.is_none() || path.as_os_str().is_empty() {
            return;
        }
        let editor = self.editor.read(cx);
        let folder = editor.vault().folders().binary_search(&path).is_ok();
        if !folder && (tree_row.is_some() || editor.vault().summary_index(&path).is_none()) {
            return;
        }
        if let Some(target) = self.snapshot_trash_target(&path, folder, true, cx) {
            self.confirm_trash(TrashRequest::Item { target, tree_row }, window, cx);
        }
    }

    pub(super) fn request_trash_folders(
        &mut self,
        paths: Vec<PathBuf>,
        tree_row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting || self.sidebar.is_none() || paths.is_empty() {
            return;
        }
        if paths.len() == 1 {
            self.request_trash_item(
                paths.into_iter().next().unwrap(),
                Some(tree_row),
                window,
                cx,
            );
            return;
        }
        let mut targets = Vec::with_capacity(paths.len());
        for path in &paths {
            let Some(target) = self.snapshot_trash_target(path, true, true, cx) else {
                return;
            };
            targets.push(target);
        }
        self.confirm_trash(TrashRequest::Folders { targets, tree_row }, window, cx);
    }

    pub(in crate::app) fn request_trash_notes(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting || self.sidebar.is_none() || paths.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        let mut targets = Vec::with_capacity(paths.len());
        for path in &paths {
            if !seen.insert(path) {
                continue;
            }
            let Some(target) = self.snapshot_trash_target(path, false, false, cx) else {
                return;
            };
            targets.push(target);
        }
        self.confirm_trash(TrashRequest::Notes(targets), window, cx);
    }

    pub(super) fn snapshot_trash_target(
        &mut self,
        path: &Path,
        folder: bool,
        reveal_on_error: bool,
        cx: &mut Context<Self>,
    ) -> Option<TrashTarget> {
        let vault = self.editor.read(cx).vault();
        let target = if folder {
            vault.trash_target(path)
        } else {
            vault.listed_trash_target(path)
        };
        match target {
            Ok(target) if target.is_folder() == folder => Some(target),
            result => {
                let bar = self.sidebar.as_mut().unwrap();
                bar.visible |= reveal_on_error;
                bar.message = Some(match result {
                    Err(err) => format!("Cannot move to Trash: {err}"),
                    Ok(_) => "The item changed on disk. Reopen the vault before moving it.".into(),
                });
                cx.notify();
                None
            }
        }
    }

    pub(super) fn confirm_trash(
        &mut self,
        request: TrashRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        let save = request
            .targets()
            .iter()
            .any(|target| editor.trash_needs_save(target.path()));
        let verb = if save {
            "Save and Move to Trash"
        } else {
            "Move to Trash"
        };
        let (title, detail) = match &request {
            TrashRequest::Item { target, .. } => {
                let title = format!("Move “{}” to Trash?", target.path().display());
                let detail = match (target.is_folder(), save) {
                    (true, true) => {
                        "Save changes to notes in this folder, then move it and all its contents to Trash."
                    }
                    (true, false) => {
                        "This moves the folder and all its contents, including attachments. You can restore it from Trash."
                    }
                    (false, true) => {
                        "Save this note's changes before moving it to Trash. Other drafts will not be saved."
                    }
                    (false, false) => "You can restore this note from Trash.",
                };
                (title, detail)
            }
            TrashRequest::Folders { targets, .. } => {
                let detail = if save {
                    "Save changes to notes in the selected folders, then move the folders and all their contents to Trash. Other drafts will not be saved."
                } else {
                    "This moves the selected folders and all their contents, including attachments. You can restore them from Trash."
                };
                (format!("Move {} folders to Trash?", targets.len()), detail)
            }
            TrashRequest::Notes(targets) => {
                let count = targets.len();
                let notes = if count == 1 { "note" } else { "notes" };
                let detail = if save {
                    "Save changes to the selected notes before moving them to Trash. Other drafts will not be saved."
                } else {
                    "You can restore the selection from Trash."
                };
                (format!("Move {count} {notes} to Trash?"), detail)
            }
        };
        let list_location = self
            .sidebar
            .as_ref()
            .filter(|bar| {
                matches!(&request, TrashRequest::Notes(_))
                    && bar.visible
                    && bar.list_focus.is_focused(window)
            })
            .map(|bar| bar.location.clone());
        self.prompting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(detail),
            &[verb, "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = answer.await == Ok(0);
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                if !confirmed {
                    return;
                }
                this.move_confirmed_trash(&request, save, list_location.as_ref(), window, cx);
            });
        })
        .detach();
    }

    fn move_confirmed_trash(
        &mut self,
        request: &TrashRequest,
        save: bool,
        list_location: Option<&Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        let targets = request.targets();
        let list_rows = (list_location == Some(&bar.location)
            && bar.location != Location::Trash
            && bar.visible
            && bar.list_focus.is_focused(window))
        .then(|| {
            let notes = self.editor.read(cx).vault().summaries();
            let rows = bar
                .results
                .iter()
                .enumerate()
                .filter_map(|(row, &i)| Some((notes.get(i)?.note.path.as_path(), row)))
                .collect::<HashMap<_, _>>();
            let selected = targets
                .iter()
                .map(|target| rows.get(target.path()).copied())
                .collect::<Vec<_>>();
            (selected, bar.focused_note())
        });
        let (moved, error) = self.editor.update(cx, |editor, cx| {
            for (i, target) in targets.iter().enumerate() {
                if let Err(err) = editor.move_to_trash(target, save, cx) {
                    return (i, Some(err));
                }
            }
            (targets.len(), None)
        });
        let vault = self.editor.read(cx).vault();
        let single = matches!(request, TrashRequest::Item { .. });
        let message = match error {
            Some(err) if single => {
                bar.visible = true;
                bar.message = Some(format!("Cannot move to Trash: {err}"));
                cx.notify();
                return;
            }
            Some(err) => Some(format!(
                "Moved {moved} of {} to Trash. Stopped at “{}”: {err}",
                targets.len(),
                targets[moved].path().display(),
            )),
            None => None,
        };
        if vault.current_path().is_none() {
            self.title = folder_name(vault, Path::new("")).into();
            window.set_window_title(&self.title);
            bar.visible |= single;
        }
        if !matches!(request, TrashRequest::Notes(_)) {
            for target in &targets[..moved] {
                let path = target.path();
                bar.expanded.retain(|folder| !folder.starts_with(path));
                if matches!(&bar.location, Location::Folder(folder) if folder.starts_with(path)) {
                    bar.location =
                        Location::Folder(path.parent().unwrap_or(Path::new("")).to_owned());
                    bar.filter.update(cx, |f, cx| f.set_text("", cx));
                }
            }
        }
        bar.message = None;
        let editor = self.editor.read(cx);
        let vault = editor.vault();
        let filter = bar.filter.read(cx).text();
        if bar.location == Location::Trash {
            bar.load_trash(vault, filter);
        } else {
            bar.reload(vault, filter);
        }
        if !single {
            bar.revision = editor.revision();
            if message.is_some() {
                bar.message = message;
            }
        }
        let tree_row = match request {
            TrashRequest::Item { tree_row, .. } => *tree_row,
            TrashRequest::Folders { tree_row, .. } => Some(*tree_row),
            TrashRequest::Notes(_) => None,
        };
        if let Some((rows, previous)) = list_rows {
            let row = rows[..moved].iter().copied().flatten().min().or(previous);
            bar.note_cursor = row
                .zip(bar.results.len().checked_sub(1))
                .map(|(row, last)| row.min(last));
            bar.focus_list(window, cx);
        } else if let Some(row) = tree_row
            && moved > 0
            && bar.visible
            && editor.vim_enabled()
        {
            let path = bar
                .visible_folders(vault)
                .take(row + 1)
                .last()
                .unwrap_or(Path::new(""));
            bar.tree_cursor = Location::Folder(path.to_owned());
            bar.reveal_tree_cursor();
            window.focus(&bar.tree_focus, cx);
        } else if single {
            window.focus(&self.content_focus(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn preview_trash(
        &mut self,
        index: usize,
        child: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        let Some(entry) = bar.trash.entries.get(index) else {
            return;
        };
        let note = if entry.is_folder { child } else { Some(0) };
        let previous_child = bar
            .trash
            .preview
            .as_ref()
            .filter(|p| p.index == index)
            .and_then(|p| p.note);
        bar.message = None;
        let text = if let Some(err) = &entry.preview_error {
            bar.message = Some(format!("Cannot preview: {err}"));
            Some(MarkdownPreview::new("Preview unavailable".into()))
        } else if let Some(i) = note {
            let Some(item) = entry.notes.get(i) else {
                return;
            };
            match self
                .editor
                .read(cx)
                .vault()
                .read_trashed(entry, &item.note.path)
            {
                Ok(text) => Some(MarkdownPreview::new(text)),
                Err(err) => {
                    bar.message = Some(format!("Cannot preview: {err}"));
                    Some(MarkdownPreview::new("Preview unavailable".into()))
                }
            }
        } else {
            None
        };
        let focus = bar
            .trash
            .preview
            .as_ref()
            .map_or_else(|| cx.focus_handle(), |p| p.focus.clone());
        window.focus(&focus, cx);
        let scroll = ScrollHandle::new();
        let child_cursor = note.or(previous_child).unwrap_or(0);
        if text.is_none() && child_cursor != 0 && self.editor.read(cx).vim_enabled() {
            scroll.scroll_to_item(child_cursor + 1);
        }
        bar.note_cursor = bar.results.iter().position(|&row| row == index);
        bar.trash.preview = Some(Preview {
            index,
            note,
            child_cursor,
            text,
            focus,
            scroll,
        });
        cx.notify();
    }

    pub(super) fn navigate_preview(
        &mut self,
        key: ShellKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        let Some(preview) = bar
            .trash
            .preview
            .as_mut()
            .filter(|p| p.focus.is_focused(window))
        else {
            return;
        };
        let entry = &bar.trash.entries[preview.index];
        let index = preview.index;
        if entry.is_folder && preview.note.is_some() && key == ShellKey::TreeLeft {
            self.preview_trash(index, None, window, cx);
        } else if entry.is_folder && preview.text.is_none() {
            if matches!(key, ShellKey::Enter | ShellKey::Open) && !entry.notes.is_empty() {
                let child = preview.child_cursor;
                self.preview_trash(index, Some(child), window, cx);
            } else if let Some(row) = key.row(Some(preview.child_cursor), entry.notes.len()) {
                preview.child_cursor = row;
                preview.scroll.scroll_to_item(row + 1);
                cx.notify();
            }
        } else {
            let offset = preview.scroll.offset();
            let max = preview.scroll.max_offset().y;
            let line = px(Metrics::LINE);
            let y = match key {
                ShellKey::Down => offset.y - line,
                ShellKey::Up => offset.y + line,
                ShellKey::First => px(0.),
                ShellKey::Last => -max,
                _ => return,
            };
            preview
                .scroll
                .set_offset(point(offset.x, y.clamp(-max, px(0.))));
            cx.notify();
        }
    }

    pub(in crate::app) fn dismiss_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &mut self.sidebar {
            bar.trash.preview = None;
            if bar.visible && self.editor.read(cx).vim_enabled() {
                bar.focus_list(window, cx);
            } else {
                window.focus(&self.editor.focus_handle(cx), cx);
                cx.notify();
            }
        }
    }

    pub(in crate::app) fn restore_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.sidebar else { return };
        let Some(preview) = &bar.trash.preview else {
            return;
        };
        let entry = &bar.trash.entries[preview.index];
        match self
            .editor
            .update(cx, |e, cx| e.restore_from_trash(entry, cx))
        {
            Ok(path) => {
                bar.message = Some(format!("Restored {}", path.display()));
                bar.visible = true;
                bar.expanded
                    .extend(path.ancestors().skip(1).map(Path::to_owned));
                let cursor = bar.focused_note();
                bar.load_trash(self.editor.read(cx).vault(), bar.filter.read(cx).text());
                if self.editor.read(cx).vim_enabled() {
                    bar.note_cursor = cursor;
                    bar.focus_list(window, cx);
                } else {
                    window.focus(&self.content_focus(cx), cx);
                }
            }
            Err(err) => {
                bar.visible = true;
                bar.message = Some(format!("Cannot restore: {err}"));
            }
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{LayoutStore, Vault, WritingWindow};
    use gpui::{App, EntityInputHandler, TestApp, px};
    use std::{fs, io, path::Path};

    #[test]
    fn tree_visual_trash_deduplicates_folders_and_keeps_unrelated_drafts() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir_all(dir.join("A/Child"))?;
        fs::create_dir(dir.join("B"))?;
        fs::create_dir(dir.join("C"))?;
        fs::write(dir.join("A/Child/Note.md"), "A")?;
        fs::write(dir.join("C/Home.md"), "Home")?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note("A/Child/Note.md")?;
        vault.edit("Draft A")?;
        vault.open_note("C/Home.md")?;
        vault.edit("Draft home")?;
        let store = LayoutStore::new(state.path());
        store.save(&[super::SavedLayout {
            name: "Layout".into(),
            query: "".into(),
        }])?;
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Home".into(),
                |_| Ok(store),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.update(|s, _, cx| {
            let vault = s.editor.read(cx).vault();
            s.sidebar.as_mut().unwrap().expanded.insert("A".into());
            assert!(
                vault
                    .folders()
                    .iter()
                    .any(|path| path == Path::new("A/Child"))
            );
        });
        shell.simulate_keystrokes("ctrl-h ctrl-h 8 g g v g g");
        for answer in ["Cancel", "Save and Move to Trash"] {
            shell.simulate_keystroke("d");
            assert!(!app.has_pending_prompt());
            assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().tree_visual()));
            shell.simulate_keystroke("d");
            assert!(app.has_pending_prompt());
            assert!(!dir.join(".trash").exists());
            assert_eq!(fs::read_to_string(dir.join("A/Child/Note.md"))?, "A");
            app.simulate_prompt_answer(answer);
            app.run_until_parked();
            assert!(!app.has_pending_prompt());
            assert_eq!(fs::read_to_string(dir.join("C/Home.md"))?, "Home");
            shell.update(|s, w, cx| -> io::Result<()> {
                let bar = s.sidebar.as_ref().unwrap();
                assert!(bar.tree_focus.is_focused(w));
                let vault = s.editor.read(cx).vault();
                assert_eq!(vault.text(), Some("Draft home"));
                let entries = vault.trash_entries()?;
                if answer == "Cancel" {
                    assert!(entries.is_empty());
                    assert_eq!(
                        vault.draft_text(Path::new("A/Child/Note.md")),
                        Some("Draft A")
                    );
                } else {
                    assert_eq!(bar.tree_cursor, super::Location::Folder("C".into()));
                    assert_eq!(entries.len(), 2);
                    let a = entries
                        .iter()
                        .find(|entry| entry.original == Path::new("A"))
                        .unwrap();
                    assert!(entries.iter().any(|entry| entry.original == Path::new("B")));
                    assert_eq!(
                        vault.read_trashed(a, Path::new("A/Child/Note.md"))?,
                        "Draft A"
                    );
                }
                Ok(())
            })?;
            if answer == "Cancel" {
                shell.simulate_keystrokes("8 shift-g v g g");
            }
        }
        assert!(dir.is_dir() && dir.join("C").is_dir());
        Ok(())
    }

    #[test]
    fn batch_trash_cancel_and_confirm_preserve_unrelated_draft_and_restore_selected_notes()
    -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir(dir.join("Selected"))?;
        fs::write(dir.join("Selected/Draft.md"), "Draft")?;
        fs::write(dir.join("Selected/Clean.md"), "Clean")?;
        fs::write(dir.join("Home.md"), "Home")?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note("Selected/Draft.md")?;
        vault.edit("Edited draft")?;
        vault.open_note("Home.md")?;
        vault.edit("Home draft")?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Home".into(),
                |_| Ok(LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.update(|s, w, cx| {
            s.browse(super::Location::Search, w, cx);
            s.editor.update(cx, |e, cx| {
                e.set_vim(false, cx);
                e.replace_and_mark_text_in_range(Some(10..10), "仮", None, w, cx);
                assert_eq!(e.marked_text_range(w, cx), Some(10..11));
            });
            let bar = s.sidebar.as_mut().unwrap();
            bar.note_cursor = Some(2);
            bar.focus_list(w, cx);
        });
        for answer in ["Cancel", "Save and Move to Trash"] {
            shell.update(|s, w, cx| {
                let vault = s.editor.read(cx).vault();
                let paths = s
                    .sidebar
                    .as_ref()
                    .unwrap()
                    .results
                    .iter()
                    .map(|&i| &vault.summaries()[i].note.path)
                    .filter(|p| p.starts_with("Selected"))
                    .cloned()
                    .collect();
                s.request_trash_notes(paths, w, cx);
            });
            assert!(app.has_pending_prompt());
            assert_eq!(fs::read(dir.join("Selected/Draft.md"))?, b"Draft");
            assert!(!dir.join(".trash").exists());
            app.simulate_prompt_answer(answer);
            app.run_until_parked();
            assert!(!app.has_pending_prompt());
            assert_eq!(fs::read(dir.join("Home.md"))?, b"Home");
            shell.update(|s, w, cx| {
                let bar = s.sidebar.as_ref().unwrap();
                assert!(bar.list_focus.is_focused(w));
                assert_eq!(
                    bar.note_cursor,
                    Some(if answer == "Cancel" { 2 } else { 0 })
                );
                s.editor.update(cx, |e, cx| {
                    assert_eq!(e.vault().text(), Some("Home draft"));
                    assert_eq!(e.marked_text_range(w, cx), Some(10..11));
                });
            });
        }
        assert!(!dir.join("Selected/Draft.md").exists());
        assert!(!dir.join("Selected/Clean.md").exists());
        shell.update(|s, w, cx| {
            s.open_trash(w, cx);
            assert_eq!(s.sidebar.as_ref().unwrap().results.len(), 2);
            for index in [1, 0] {
                s.preview_trash(index, None, w, cx);
                s.restore_trash(w, cx);
            }
        });
        assert_eq!(fs::read(dir.join("Selected/Draft.md"))?, b"Edited draft");
        assert_eq!(fs::read(dir.join("Selected/Clean.md"))?, b"Clean");
        Ok(())
    }

    #[test]
    fn batch_trash_reports_partial_failure_without_moving_a_replacement_or_refocusing_list()
    -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::write(dir.join("Clean.md"), "Clean")?;
        fs::write(dir.join("Stale.md"), "Original")?;
        fs::write(dir.join("Unattempted.md"), "Untouched")?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note("Clean.md")?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Clean".into(),
                |_| Ok(LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.update(|s, w, cx| {
            s.sidebar.as_ref().unwrap().focus_list(w, cx);
            s.request_trash_notes(
                vec![
                    "Clean.md".into(),
                    "Stale.md".into(),
                    "Unattempted.md".into(),
                ],
                w,
                cx,
            );
        });
        assert!(app.has_pending_prompt());
        shell.update(|s, w, cx| {
            let bar = s.sidebar.as_mut().unwrap();
            bar.visible = false;
            w.focus(&bar.tree_focus, cx);
        });
        fs::rename(dir.join("Stale.md"), dir.join(".original.md"))?;
        fs::write(dir.join("Stale.md"), "Replacement")?;
        app.simulate_prompt_answer("Move to Trash");
        app.run_until_parked();
        assert!(!app.has_pending_prompt());
        assert!(!dir.join("Clean.md").exists());
        assert_eq!(fs::read(dir.join("Stale.md"))?, b"Replacement");
        assert_eq!(fs::read(dir.join(".original.md"))?, b"Original");
        assert_eq!(fs::read(dir.join("Unattempted.md"))?, b"Untouched");
        shell.update(|s, w, cx| -> io::Result<()> {
            let entries = s.editor.read(cx).vault().trash_entries()?;
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].original, Path::new("Clean.md"));
            let bar = s.sidebar.as_ref().unwrap();
            assert!(!bar.visible);
            assert!(!bar.list_focus.is_focused(w));
            assert_eq!(bar.results.len(), 2);
            let message = bar.message.as_deref().unwrap();
            assert!(
                message.contains("1 of 3") && message.contains("Stale.md"),
                "{message}"
            );
            Ok(())
        })
    }

    #[test]
    fn vim_previews_scroll_and_restore_only_through_the_explicit_command() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir(dir.join("Archive"))?;
        fs::write(dir.join("Home.md"), "Home")?;
        let text = "A long note.\n\n".repeat(80);
        for index in 0..30 {
            fs::write(dir.join(format!("Archive/{index:02}.md")), &text)?;
        }
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note("Home.md")?;
        vault.edit("Draft")?;
        vault.move_to_trash(Path::new("Archive"), false)?;
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Home".into(),
                |_| Ok(LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        let preview = |shell: &WritingWindow, _: &App| {
            let preview = shell
                .sidebar
                .as_ref()
                .unwrap()
                .trash
                .preview
                .as_ref()
                .unwrap();
            (
                preview.note,
                preview.child_cursor,
                preview.scroll.offset().y,
            )
        };
        shell.simulate_keystrokes("cmd-p t r a s h enter escape enter shift-g");
        let (note, row, offset) = shell.read(preview);
        assert_eq!(note, None);
        assert_eq!(row, 29);
        assert!(offset < px(0.));
        shell.simulate_keystrokes("enter shift-g");
        let (note, _, offset) = shell.read(preview);
        assert_eq!(note, Some(29));
        assert!(offset < px(0.));
        shell.simulate_keystrokes("g g h");
        let (note, row, _) = shell.read(preview);
        assert_eq!(note, None);
        assert_eq!(row, 29);
        assert!(!dir.join("Archive").exists());
        fs::create_dir(dir.join("Archive"))?;
        fs::write(dir.join("Archive/29.md"), "Replacement")?;
        shell.simulate_keystrokes("cmd-p r e s t enter");
        assert_eq!(fs::read(dir.join("Archive/29.md"))?, b"Replacement");
        assert_eq!(
            fs::read_to_string(dir.join("Archive (restored)/29.md"))?,
            text
        );
        assert_eq!(fs::read(dir.join("Home.md"))?, b"Home");
        shell.read(|s, cx| {
            assert!(!s.sidebar.as_ref().unwrap().previewing());
            assert_eq!(s.editor.read(cx).vault().text(), Some("Draft"));
        });
        assert!(!state.path().join("settings.toml").exists());
        Ok(())
    }
}
