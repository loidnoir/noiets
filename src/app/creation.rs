use gpui::{Context, Window};

use super::{Sidebar, WritingWindow};

impl WritingWindow {
    pub(super) fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self
            .sidebar
            .as_ref()
            .and_then(Sidebar::selected_folder)
            .map(std::path::Path::to_owned);
        self.add_note_in(parent.as_deref(), window, cx);
    }

    pub(super) fn add_folder(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let parent = self.sidebar.as_ref().and_then(Sidebar::selected_folder);
        self.editor
            .update(cx, |editor, cx| editor.add_folder(parent, cx));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::{fs, io, path::Path};

    use gpui::{EntityInputHandler, Focusable, TestApp};
    use noiets_core::Vault;

    use super::super::{Sidebar, WritingWindow};

    #[test]
    fn adding_a_folder_keeps_preedit_and_adding_a_note_prompts_to_save_it() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let source = Path::new("Work/Original.md");
        let created = Path::new("Work/Untitled 2.md");
        fs::create_dir(root.path().join("Work"))?;
        fs::write(root.path().join(source), "original")?;
        fs::write(root.path().join("Work/Untitled.md"), "occupied")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note(source)?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(
                vault,
                "Original".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                window,
                cx,
            )
        });
        shell.update(|shell, window, cx| {
            shell.editor.update(cx, |editor, cx| {
                editor.replace_and_mark_text_in_range(Some(8..8), "雪", None, window, cx);
                assert!(editor.marked_text_range(window, cx).is_some());
            });
            shell.add_folder(window, cx);
            shell.editor.update(cx, |editor, cx| {
                assert_eq!(editor.vault().current_path(), Some(source));
                assert_eq!(editor.vault().text(), Some("original"));
                assert!(editor.marked_text_range(window, cx).is_some());
                assert!(
                    editor
                        .vault()
                        .folders()
                        .iter()
                        .any(|path| path == Path::new("Work/Untitled Folder"))
                );
            });
        });
        assert!(!app.has_pending_prompt());
        shell.update(|shell, window, cx| shell.add_note(window, cx));
        assert!(app.has_pending_prompt());
        assert!(!root.path().join(created).exists());
        app.simulate_prompt_answer("Cancel");
        app.run_until_parked();
        assert!(!root.path().join(created).exists());
        assert_eq!(fs::read_to_string(root.path().join(source))?, "original");
        shell.update(|shell, window, cx| {
            shell.editor.update(cx, |editor, cx| {
                assert_eq!(editor.vault().current_path(), Some(source));
                assert_eq!(editor.vault().text(), Some("original"));
                assert!(editor.marked_text_range(window, cx).is_some());
            });
            shell.add_note(window, cx);
        });
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Save");
        app.run_until_parked();
        shell.update(|shell, window, cx| {
            shell.editor.update(cx, |editor, cx| {
                assert!(editor.focus_handle(cx).is_focused(window));
                assert_eq!(editor.vault().current_path(), Some(created));
                assert!(editor.marked_text_range(window, cx).is_none());
                assert!(!editor.is_dirty());
            });
            assert_eq!(&*shell.title, "Untitled 2");
            assert_eq!(
                shell.sidebar.as_ref().and_then(Sidebar::selected_folder),
                created.parent()
            );
        });
        assert!(root.path().join("Work/Untitled Folder").is_dir());
        assert_eq!(fs::read_to_string(root.path().join(source))?, "original雪");
        assert_eq!(
            fs::read_to_string(root.path().join(created))?,
            "---\ntags: []\n---\n"
        );
        Ok(())
    }

    #[test]
    fn adding_from_trash_targets_root_and_opens_the_note() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let mut app = TestApp::new();
        let vault = Vault::with_cache(root.path(), cache.path())?;
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(
                vault,
                "Vault".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                window,
                cx,
            )
        });
        shell.update(|shell, window, cx| {
            shell.open_trash(window, cx);
            shell.add_folder(window, cx);
            assert!(shell.editor.read(cx).vault().current_path().is_none());
            shell.add_note(window, cx);
            assert_eq!(
                shell.editor.read(cx).vault().current_path(),
                Some(Path::new("Untitled.md"))
            );
        });
        assert!(root.path().join("Untitled Folder").is_dir());
        assert!(root.path().join("Untitled.md").is_file());
        Ok(())
    }
}
