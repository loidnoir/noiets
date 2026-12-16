use std::{
    io,
    path::{Path, PathBuf},
};

use gpui::{Context, ScrollHandle};
use noiets_core::{PartialRelocation, TrashEntry, TrashTarget, Vault};
use noiets_history::Selection;

use super::Editor;
use crate::{source::header_range, surface::Geometry};

impl Editor {
    pub fn open_note(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let previous = self.vault.current_path().map(PathBuf::from);
        let result = self.commit_composition().and_then(|()| {
            self.vault.open_note(path)?;
            let current = self.vault.current_path().unwrap();
            self.selection = if self.opened_notes.insert(current.to_owned()) {
                Self::initial_selection(&mut self.vault)?
            } else {
                self.vault.history()?.selection()
            };
            if self.vault.current_path() != previous.as_deref() {
                self.focus = cx.focus_handle();
            }
            self.reset_note_view();
            self.advance_revision();
            Ok(())
        });
        self.status = result
            .err()
            .map(|err| format!("Open {} failed: {err}", path.display()));
        cx.notify();
        self.status.is_none()
    }

    pub fn discard_inactive_draft(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.vault.current_path() != Some(path) {
            self.vault.discard_inactive_draft(path);
            self.opened_notes.remove(path);
            self.advance_revision();
            cx.notify();
        }
    }

    pub fn rename_item(
        &mut self,
        target: &TrashTarget,
        name: &str,
        cx: &mut Context<Self>,
    ) -> io::Result<PathBuf> {
        let result = self.vault.rename_item(target, name);
        self.relocate_opened(target.path(), &result, cx);
        result
    }

    pub fn move_item(
        &mut self,
        target: &TrashTarget,
        folder: Option<&TrashTarget>,
        cx: &mut Context<Self>,
    ) -> io::Result<PathBuf> {
        let result = match folder {
            Some(folder) => self.vault.move_item_to(target, folder),
            None => self.vault.move_item(target, Path::new("")),
        };
        self.relocate_opened(target.path(), &result, cx);
        result
    }

    pub fn relocated_path(result: &io::Result<PathBuf>) -> Option<&Path> {
        match result {
            Ok(path) => Some(path),
            Err(err) => err
                .get_ref()?
                .downcast_ref::<PartialRelocation>()?
                .reconciled_path(),
        }
    }

    fn relocate_opened(
        &mut self,
        source: &Path,
        result: &io::Result<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(dest) = Self::relocated_path(result) else {
            return;
        };
        self.images = Default::default();
        self.opened_notes = self
            .opened_notes
            .drain()
            .map(|path| match path.strip_prefix(source) {
                Ok(suffix) if suffix.as_os_str().is_empty() => dest.to_owned(),
                Ok(suffix) => dest.join(suffix),
                Err(_) => path,
            })
            .collect();
        self.advance_revision();
        cx.notify();
    }

    pub fn rescan(&mut self, cx: &mut Context<Self>) -> io::Result<()> {
        self.vault.rescan()?;
        self.images = Default::default();
        self.advance_revision();
        cx.notify();
        Ok(())
    }

    pub fn trash_needs_save(&self, path: &Path) -> bool {
        !path.as_os_str().is_empty()
            && ((self.composition.is_some() && self.current_is_under(path))
                || self
                    .vault
                    .dirty_notes()
                    .any(|dirty| dirty.starts_with(path)))
    }

    pub fn move_to_trash(
        &mut self,
        target: &TrashTarget,
        save_dirty: bool,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        if self.vault.is_single_file() {
            return self.vault.move_confirmed_to_trash(target, save_dirty);
        }
        let path = target.path();
        let affects_current = self.current_is_under(path);
        if affects_current && self.composition.is_some() {
            if !save_dirty {
                return Err(io::Error::other(
                    "Save the active composition before moving to Trash",
                ));
            }
            self.commit_composition()?;
        }
        let result = self.vault.move_confirmed_to_trash(target, save_dirty);
        if target.is_folder() {
            self.images = Default::default();
        }
        let current_removed = affects_current && self.vault.current_path().is_none();
        if result.is_ok() || current_removed {
            self.opened_notes.retain(|opened| !opened.starts_with(path));
        }
        if current_removed {
            self.selection = Selection::default();
            self.focus = cx.focus_handle();
            self.reset_note_view();
            self.status = None;
        }
        self.advance_revision();
        cx.notify();
        result
    }

    pub fn restore_from_trash(
        &mut self,
        entry: &TrashEntry,
        cx: &mut Context<Self>,
    ) -> io::Result<PathBuf> {
        let path = self.vault.restore_from_trash(entry)?;
        self.images = Default::default();
        self.advance_revision();
        cx.notify();
        Ok(path)
    }

    fn current_is_under(&self, path: &Path) -> bool {
        self.vault
            .current_path()
            .is_some_and(|current| current.starts_with(path))
    }

    pub fn draft_state(&self) -> impl PartialEq + use<> {
        let pending = self
            .composition
            .as_ref()
            .map(|edit| (edit.source_range.clone(), edit.text.clone()));
        (self.revision(), pending)
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.is_dirty() || self.vault.dirty_notes().next().is_some()
    }

    pub fn save_all(&mut self, cx: &mut Context<Self>) -> bool {
        self.advance_revision();
        let result = self
            .commit_composition()
            .and_then(|()| self.vault.save_all_changes());
        self.status = result.err().map(|err| format!("Save all failed: {err}"));
        cx.notify();
        self.status.is_none()
    }

    pub(super) fn initial_selection(vault: &mut Vault) -> io::Result<Selection> {
        let history = vault.history()?;
        let stored = history.selection();
        if stored != Selection::default() || history.can_undo() || history.can_redo() {
            return Ok(stored);
        }
        let selection = Selection::caret(header_range(history.text()).map_or(0, |range| range.end));
        history.set_selection(selection)?;
        Ok(selection)
    }

    pub(super) fn reset_note_view(&mut self) {
        self.vim_note_changed();
        self.outdent_end_inclusive = false;
        self.vertical_x = None;
        self.wrap_end = false;
        self.geometry = Geometry::default();
        self.images = Default::default();
        self.scroll = ScrollHandle::new();
        self.drag = None;
        self.task_press = None;
    }
}
