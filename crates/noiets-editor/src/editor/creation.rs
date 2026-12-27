use std::{
    io,
    path::{Path, PathBuf},
};

use gpui::{Context, Window};
use noiets_core::{TEMPLATES, Vault};

use super::Editor;

impl Editor {
    pub fn add_note(
        &mut self,
        parent: Option<&Path>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> io::Result<PathBuf> {
        self.create_note(window, cx, |vault| {
            if parent == Some(Path::new(TEMPLATES)) {
                vault.create_template()
            } else {
                vault.create_untitled_note(parent)
            }
        })
    }

    pub fn add_note_from_template(
        &mut self,
        parent: Option<&Path>,
        template: &Path,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> io::Result<PathBuf> {
        self.create_note(window, cx, |vault| {
            vault.create_note_from_template(parent, template)
        })
    }

    fn create_note(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        create: impl FnOnce(&mut Vault) -> io::Result<PathBuf>,
    ) -> io::Result<PathBuf> {
        if self.vault.is_single_file() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "creation is unavailable in single-file mode",
            ));
        }
        let result = self.commit_composition().and_then(|()| {
            let path = create(&mut self.vault)?;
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
        result
    }

    pub fn add_folder(&mut self, parent: Option<&Path>, cx: &mut Context<Self>) -> Option<PathBuf> {
        if self.vault.is_single_file() || parent.is_some_and(|path| path.starts_with(TEMPLATES)) {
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
