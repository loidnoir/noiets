use std::path::Path;

use gpui::{Context, FocusHandle, Window};

use super::WritingWindow;

impl WritingWindow {
    pub(super) fn creation_parent(&self, focus: Option<&FocusHandle>) -> Option<&Path> {
        self.sidebar.as_ref()?.creation_parent(focus)
    }

    pub(super) fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self
            .creation_parent(window.focused(cx).as_ref())
            .map(Path::to_owned);
        self.add_note_in(parent.as_deref(), window, cx);
    }

    pub(super) fn add_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.creation_parent(window.focused(cx).as_ref());
        self.editor
            .update(cx, |editor, cx| editor.add_folder(parent, cx));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::{fs, io, path::Path};

    use gpui::{EntityInputHandler, Focusable, TestApp};
    use noiets_core::{TEMPLATES, Vault};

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
        app.update(super::super::bind_keys);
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
        assert!(shell.read(|shell, _| shell.commands.is_some()));
        shell.simulate_keystroke("escape");
        shell.update(|shell, window, cx| {
            assert!(shell.commands.is_none());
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
    fn first_template_checks_its_missing_parent_before_saving_the_draft() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let source = Path::new("Original.md");
        let parent = Path::new(TEMPLATES);
        let created = parent.join("Untitled.md");
        fs::write(root.path().join(source), "original")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note(source)?;
        vault.edit("draft")?;
        let mut app = TestApp::new();
        app.update(super::super::bind_keys);
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(
                vault,
                "Original".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                window,
                cx,
            )
        });
        shell.update(|shell, window, cx| shell.add_note_in(Some(parent), window, cx));
        assert!(app.has_pending_prompt());
        fs::create_dir(root.path().join(parent))?;
        app.simulate_prompt_answer("Save");
        app.run_until_parked();
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("OK");
        app.run_until_parked();
        assert_eq!(fs::read_to_string(root.path().join(source))?, "original");
        assert!(!root.path().join(&created).exists());
        fs::remove_dir(root.path().join(parent))?;
        shell.update(|shell, window, cx| {
            assert_eq!(shell.editor.read(cx).vault().text(), Some("draft"));
            shell.add_note_in(Some(parent), window, cx);
        });
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Discard");
        app.run_until_parked();
        assert!(shell.read(|shell, _| shell.commands.is_some()));
        shell.simulate_keystroke("escape");
        shell.update(|shell, window, cx| {
            let editor = shell.editor.read(cx);
            assert_eq!(editor.vault().current_path(), Some(created.as_path()));
            assert!(!editor.has_unsaved_changes());
            assert!(editor.focus_handle(cx).is_focused(window));
            assert_eq!(
                shell.sidebar.as_ref().and_then(Sidebar::selected_folder),
                Some(parent)
            );
        });
        assert_eq!(fs::read_to_string(root.path().join(source))?, "original");
        assert!(root.path().join(created).is_file());
        Ok(())
    }

    #[test]
    fn creating_from_template_refuses_a_replacement_and_preserves_the_saved_text() -> io::Result<()>
    {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let dir = root.path();
        let source = "Work/Original.md";
        let template = Path::new(TEMPLATES).join("Agenda.md");
        let saved_text = "---\nname: Metadata title\ntags: [meeting]\n---\n# Heading\n";
        fs::create_dir(dir.join("Work"))?;
        fs::create_dir(dir.join(TEMPLATES))?;
        fs::write(dir.join(source), "original")?;
        fs::write(dir.join(&template), saved_text)?;
        let mut vault = Vault::with_cache(dir, cache.path())?;
        vault.open_note(source)?;
        vault.edit("draft")?;
        let mut app = TestApp::new();
        app.update(super::super::bind_keys);
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(
                vault,
                "Original".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                window,
                cx,
            )
        });
        shell.update(|shell, window, cx| shell.toggle_sidebar(window, cx));
        assert!(!shell.read(|shell, _| shell.sidebar.as_ref().unwrap().visible));
        let pick = |shell: &mut gpui::TestAppWindow<WritingWindow>| {
            shell.simulate_keystroke("cmd-p");
            shell.simulate_input("Add Note from Template");
            shell.simulate_keystroke("enter");
            shell.simulate_input("Agenda");
            shell.simulate_keystroke("enter");
        };
        pick(&mut shell);
        assert!(shell.read(|shell, _| shell.sidebar.as_ref().unwrap().visible));
        assert!(app.has_pending_prompt());
        let moved = dir.join(TEMPLATES).join("Original Agenda.md");
        fs::rename(dir.join(&template), &moved)?;
        fs::write(dir.join(&template), "replacement")?;
        app.simulate_prompt_answer("Discard");
        app.run_until_parked();
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("OK");
        app.run_until_parked();
        assert!(!dir.join("Work/Untitled.md").exists());
        shell.read(|shell, cx| {
            let vault = shell.editor.read(cx).vault();
            assert_eq!(vault.current_path(), Some(Path::new(source)));
            assert_eq!(vault.text(), Some("draft"));
        });
        fs::rename(moved, dir.join(&template))?;
        shell.update(|shell, _, cx| shell.editor.update(cx, |editor, cx| editor.rescan(cx)))?;
        pick(&mut shell);
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Save");
        app.run_until_parked();
        assert_eq!(
            fs::read_to_string(dir.join("Work/Untitled.md")).expect("the copied note"),
            saved_text
        );
        shell.simulate_input("Renamed copy");
        shell.simulate_keystroke("enter");
        assert!(!dir.join("Work/Untitled.md").exists());
        assert_eq!(
            fs::read_to_string(dir.join("Work/Renamed copy.md")).expect("the renamed copy"),
            saved_text
        );
        assert_eq!(fs::read_to_string(dir.join(template))?, saved_text);
        assert_eq!(fs::read_to_string(dir.join(source))?, "draft");
        Ok(())
    }

    #[test]
    fn creation_shortcuts_and_palette_use_the_highlighted_tree_folder() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir(dir.join("Work"))?;
        fs::write(dir.join("Work/Original.md"), "original")?;
        let mut vault = Vault::with_cache(dir, cache.path())?;
        vault.open_note("Work/Original.md")?;
        let mut app = TestApp::new();
        app.update(super::super::bind_keys);
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Original".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                cache.path().join("settings.toml"),
                window,
                cx,
            )
        });
        shell.simulate_keystrokes("ctrl-h ctrl-h g g");
        assert_eq!(
            shell.read(|s, _| s
                .sidebar
                .as_ref()
                .and_then(Sidebar::selected_folder)
                .map(Path::to_owned)),
            Some("Work".into())
        );
        shell.simulate_keystrokes("cmd-n escape");
        assert!(dir.join(TEMPLATES).join("Untitled.md").is_file());
        assert!(!dir.join("Work/Untitled.md").exists());

        shell.simulate_keystrokes("ctrl-h ctrl-h shift-g cmd-n escape");
        assert!(dir.join("Work/Untitled.md").is_file());
        assert!(!dir.join(TEMPLATES).join("Untitled 2.md").exists());

        shell.simulate_keystrokes("ctrl-h ctrl-h g g enter shift-g");
        assert_eq!(
            shell.read(|s, _| s
                .sidebar
                .as_ref()
                .and_then(Sidebar::selected_folder)
                .map(Path::to_owned)),
            Some(TEMPLATES.into())
        );
        shell.simulate_keystroke("cmd-p");
        shell.simulate_input("Add Note from Template");
        shell.simulate_keystroke("enter");
        shell.simulate_input("Untitled");
        shell.simulate_keystrokes("enter escape");
        assert!(dir.join("Work/Untitled 2.md").is_file());
        Ok(())
    }

    #[test]
    fn failed_first_template_creation_shows_an_error_in_an_empty_vault() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        for readonly in [false, true] {
            let root = tempfile::tempdir()?;
            let cache = tempfile::tempdir()?;
            let templates = root.path().join(TEMPLATES);
            if readonly {
                fs::create_dir(&templates)?;
                fs::set_permissions(&templates, fs::Permissions::from_mode(0o500))?;
            } else {
                fs::write(&templates, "not a folder")?;
            }
            let vault = Vault::with_cache(root.path(), cache.path())?;
            let mut app = TestApp::new();
            let mut shell = app.open_window(|window, cx| {
                WritingWindow::with_layouts(
                    vault,
                    "Vault".into(),
                    |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                    window,
                    cx,
                )
            });
            shell.update(|s, w, cx| s.add_note_in(Some(Path::new(TEMPLATES)), w, cx));
            assert!(app.has_pending_prompt(), "read-only directory: {readonly}");
            app.simulate_prompt_answer("OK");
            app.run_until_parked();
            shell.read(|s, cx| {
                assert!(s.editor.read(cx).vault().current_path().is_none());
                assert!(s.commands.is_none());
            });
            if readonly {
                assert!(fs::read_dir(&templates)?.next().is_none());
            } else {
                assert_eq!(fs::read_to_string(&templates)?, "not a folder");
            }
        }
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
