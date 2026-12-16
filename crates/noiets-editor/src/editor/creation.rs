use std::path::{Path, PathBuf};

use gpui::{Context, Window};

use super::Editor;

impl Editor {
    pub fn add_note(
        &mut self,
        parent: Option<&Path>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        if self.vault.is_single_file() {
            return None;
        }
        let result = self.commit_composition().and_then(|()| {
            let path = self.vault.create_untitled_note(parent)?;
            self.selection = Self::initial_selection(&mut self.vault)?;
            self.opened_notes.insert(path.clone());
            self.focus = cx.focus_handle();
            self.reset_note_view();
            Ok(path)
        });
        self.advance_revision();
        self.text_changed(window);
        self.status = result
            .as_ref()
            .err()
            .map(|err| format!("Add Note failed: {err}"));
        cx.notify();
        result.ok()
    }

    pub fn add_folder(&mut self, parent: Option<&Path>, cx: &mut Context<Self>) -> Option<PathBuf> {
        if self.vault.is_single_file() {
            return None;
        }
        let result = self.vault.create_untitled_folder(parent);
        if result.is_ok() {
            self.advance_revision();
        }
        self.status = result
            .as_ref()
            .err()
            .map(|err| format!("Add Folder failed: {err}"));
        cx.notify();
        result.ok()
    }
}
