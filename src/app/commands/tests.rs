use super::{Settings, WritingWindow};
use gpui::{EntityInputHandler, Focusable, MouseButton, TestApp, point, px};
use noiets_core::Vault;
use noiets_store::{LayoutStore, SavedLayout};
use std::{fs, io, path::Path};

#[test]
fn escaping_the_palette_opened_over_the_template_picker_returns_to_the_editor() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    fs::write(root.path().join("Home.md"), "Home")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Home".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.update(|s, w, cx| {
        s.pick_template(Default::default(), w, cx);
        assert!(!s.editor.focus_handle(cx).is_focused(w));
    });
    shell.simulate_keystroke("cmd-p");
    assert!(shell.read(|s, _| s.commands.is_some()));
    shell.simulate_keystroke("escape");
    shell.update(|s, w, cx| assert!(s.editor.focus_handle(cx).is_focused(w)));
    Ok(())
}

#[test]
fn panel_order_selection_aliases_cancel_and_shortcuts() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    let settings = state.path().join("settings.toml");
    fs::write(dir.join("Home.md"), "Saved")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Home.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Home".into(),
            |_| Ok(LayoutStore::new(state.path())),
            settings.clone(),
            w,
            cx,
        )
    });
    shell.simulate_keystrokes("ctrl-h cmd-p up");
    shell.read(|s, _| {
        let panel = s.commands.as_ref().unwrap();
        assert_eq!(panel.cursor, 0);
        assert_eq!(
            panel
                .rows
                .iter()
                .take(9)
                .map(|item| item.title.as_str())
                .collect::<Vec<_>>(),
            [
                "Add Note",
                "Add Folder",
                "Add Note from Template",
                "Open Trash",
                "Toggle Sidebar",
                "Toggle transparency",
                "Reveal in Finder",
                "Open Docs",
                "Save Note"
            ]
        );
    });
    shell.simulate_keystrokes("ctrl-j down ctrl-k");
    assert_eq!(shell.read(|s, _| s.commands.as_ref().unwrap().cursor), 1);
    shell.simulate_input("unknown jkg");
    shell.simulate_keystrokes("down enter");
    shell.read(|s, _| assert!(s.commands.as_ref().unwrap().rows.is_empty()));
    shell.simulate_keystrokes("cmd-o cmd-p escape");
    shell.update(|s, w, cx| assert_eq!(s.vim_status(w, cx).unwrap(), "LIST · NORMAL"));
    shell.simulate_keystroke("cmd-p");
    shell.simulate_input("  GLASS blur background  ");
    shell.simulate_keystroke("enter");
    assert!(Settings::load(&settings)?.transparency);
    shell.simulate_keystroke("cmd-shift-n");
    assert!(dir.join("Untitled Folder").is_dir());
    assert!(!app.has_pending_prompt());
    shell.simulate_keystroke("cmd-n");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    assert!(dir.join("Untitled.md").is_file());
    shell.simulate_keystrokes("escape i x escape cmd-p a d d down enter");
    assert!(dir.join("Untitled Folder 2").is_dir());
    shell.simulate_keystrokes("cmd-p d o c s enter");
    assert_eq!(app.windows().len(), 2);
    let docs = app
        .windows()
        .into_iter()
        .find(|w| w.downcast::<WritingWindow>().is_none())
        .unwrap();
    app.update(|cx| {
        docs.update(cx, |_, w, cx| {
            w.draw(cx).clear(cx);
            assert!(w.dispatch_keystroke(gpui::Keystroke::parse("cmd-q").unwrap(), cx));
        })
        .unwrap()
    });
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(app.windows().len(), 1);
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "Saved");
    assert_eq!(
        fs::read_to_string(dir.join("Untitled.md"))?,
        "---\ntags: []\n---\n"
    );
    Ok(())
}

#[test]
fn pdf_menu_shortcut_and_palette_protect_the_active_draft() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path().join("Work");
    fs::create_dir(&dir)?;
    let note = dir.join("Day.one.md");
    fs::write(&note, "Saved")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Work/Day.one.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    app.update(super::super::set_menus);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Day.one".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    let before = shell.read(|s, cx| s.editor.read(cx).draft_state());
    shell.simulate_keystroke("cmd-alt-shift-e");
    assert!(app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|directory| {
        assert_eq!(directory, dir.canonicalize().unwrap());
        None
    });
    app.run_until_parked();
    assert!(!app.has_pending_prompt());
    let output = dir.join("Day.one.pdf");
    assert!(!output.exists());
    shell.simulate_keystroke("cmd-alt-shift-e");
    app.simulate_new_path_selection(|_| Some(output.clone()));
    fs::write(&output, "New arrival")?;
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(fs::read(output)?, b"New arrival");
    shell.simulate_keystrokes("cmd-p p d f enter");
    assert!(app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| Some(note.clone()));
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("OK");
    app.run_until_parked();
    shell.update(|_, w, cx| {
        let menu = cx
            .get_menus()
            .unwrap()
            .into_iter()
            .find(|menu| menu.name == "File")
            .unwrap();
        let action = menu
            .items
            .into_iter()
            .find_map(|item| match item {
                gpui::OwnedMenuItem::Action {
                    name,
                    action,
                    disabled: false,
                    ..
                } if name == "Export as PDF…" => Some(action),
                _ => None,
            })
            .unwrap();
        w.dispatch_action(action, cx);
    });
    app.run_until_parked();
    assert!(app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| None);
    app.run_until_parked();
    shell.read(|s, cx| {
        assert!(!s.prompting);
        assert!(s.commands.is_none());
        assert!(s.editor.read(cx).draft_state() == before);
    });
    assert_eq!(fs::read_to_string(note)?, "Saved");
    Ok(())
}

#[test]
fn quick_open_matches_folder_paths_and_opens_the_chosen_note() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    let target = "Archive/Letters/Lisboa/Log.md";
    fs::create_dir_all(dir.join("Archive/Letters/Lisboa"))?;
    fs::create_dir_all(dir.join("Other/Archive"))?;
    fs::create_dir(dir.join("PreArchive"))?;
    for path in [
        target,
        "Other/Archive/Log.md",
        "PreArchive/Log.md",
        "Archive index.md",
    ] {
        fs::write(dir.join(path), "Saved")?;
    }
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Archive index.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Index".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.simulate_keystroke("cmd-o");
    shell.simulate_input("ARCHIVE");
    shell.read(|s, _| {
        let rows = &s.commands.as_ref().unwrap().rows;
        assert_eq!(rows[0].subtitle.as_deref(), Some("Archive index.md"));
        assert!(rows.iter().any(|r| r.subtitle.as_deref() == Some(target)));
    });
    shell.simulate_input("/");
    shell.read(|s, _| {
        let rows = &s.commands.as_ref().unwrap().rows;
        assert_eq!(
            rows.iter()
                .map(|r| r.subtitle.as_deref().unwrap())
                .collect::<Vec<_>>(),
            [target, "Other/Archive/Log.md"]
        );
    });
    shell.simulate_keystroke("cmd-a");
    shell.simulate_input("letters/lis");
    shell.simulate_keystroke("enter");
    assert!(app.has_pending_prompt());
    shell.read(|s, cx| {
        let vault = s.editor.read(cx).vault();
        assert_eq!(vault.current_path(), Some(Path::new("Archive index.md")));
        assert_eq!(vault.text(), Some("Draft"));
    });
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    shell.read(|s, cx| {
        let editor = s.editor.read(cx);
        assert_eq!(editor.vault().current_path(), Some(Path::new(target)));
        assert!(!editor.has_unsaved_changes());
    });
    assert_eq!(fs::read_to_string(dir.join("Archive index.md"))?, "Saved");
    Ok(())
}

#[test]
fn move_to_trash_only_targets_the_open_note() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let folder = root.path().join("Work");
    fs::create_dir(&folder)?;
    fs::write(folder.join("Note.md"), "Keep the folder")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Work/Note.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Note".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.simulate_keystrokes("cmd-p m o v e");
    shell.read(|s, _| {
        let results = &s.commands.as_ref().unwrap().rows;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Move to trash");
    });
    shell.simulate_keystroke("enter");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Move to Trash");
    app.run_until_parked();
    assert!(folder.is_dir());
    assert!(!folder.join("Note.md").exists());
    shell.simulate_keystrokes("cmd-alt-shift-e cmd-p p d f");
    assert!(!app.did_prompt_for_new_path());
    assert!(shell.read(|s, _| s.commands.as_ref().unwrap().rows.is_empty()));
    shell.simulate_keystrokes("escape cmd-p m o v e");
    assert!(shell.read(|s, _| s.commands.as_ref().unwrap().rows.is_empty()));
    Ok(())
}

#[test]
fn move_picker_excludes_selected_subtrees_and_chooses_full_paths() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path().join("Move Vault");
    for folder in ["Art/Inside", "Artist/Inside", "Work/Inside"] {
        fs::create_dir_all(dir.join(folder))?;
    }
    let vault = Vault::with_cache(&dir, state.path())?;
    let target = vault.trash_target(Path::new("Art"))?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Vault".into(),
            |_| Ok(LayoutStore::new(state.path())),
            state.path().join("settings.toml"),
            w,
            cx,
        )
    });
    shell.simulate_keystroke("ctrl-h");
    let previous = shell.update(|s, w, cx| {
        let previous = w.focused(cx).unwrap();
        s.show_item_panel(vec![target.clone()], true, w, cx);
        previous
    });
    shell.read(|s, _| {
        assert_eq!(
            s.commands
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .map(|row| row.title.as_str())
                .collect::<Vec<_>>(),
            [
                "Move Vault",
                "Artist",
                "Artist/Inside",
                "Work",
                "Work/Inside"
            ]
        );
    });
    shell.simulate_keystrokes("down ctrl-j up");
    assert_eq!(shell.read(|s, _| s.commands.as_ref().unwrap().cursor), 1);
    shell.simulate_keystroke("ctrl-k");
    assert_eq!(shell.read(|s, _| s.commands.as_ref().unwrap().cursor), 0);
    shell.simulate_input("MOVE VAULT");
    shell.read(|s, _| {
        let rows = &s.commands.as_ref().unwrap().rows;
        assert!(matches!(
            rows.as_slice(),
            [super::Item {
                target: super::Target::Folder(None),
                ..
            }]
        ));
    });
    shell.simulate_keystroke("escape");
    shell.update(|s, w, _| {
        assert!(s.commands.is_none());
        assert!(previous.is_focused(w));
    });
    assert!(dir.join("Art/Inside").is_dir());
    shell.update(|s, w, cx| s.show_item_panel(vec![target], true, w, cx));
    shell.simulate_input("ARTIST/IN");
    shell.read(|s, _| {
        let panel = s.commands.as_ref().unwrap();
        assert_eq!(panel.rows.len(), 1);
        assert_eq!(panel.rows[0].title, "Artist/Inside");
    });
    shell.simulate_keystrokes("cmd-a");
    shell.simulate_input("INSIDE");
    let second_match = shell.update(|_, w, _| point(w.viewport_size().width / 2., px(212.)));
    shell.simulate_click(second_match, MouseButton::Left);
    assert_eq!(shell.read(|s, _| s.commands.as_ref().unwrap().cursor), 1);
    shell.simulate_keystroke("enter");
    assert!(shell.read(|s, _| s.commands.is_none()));
    assert!(dir.join("Work/Inside/Art/Inside").is_dir());
    assert!(!dir.join("Art").exists());
    Ok(())
}

#[test]
fn new_note_and_template_prompt_replace_the_filename_stem() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::write(dir.join("Occupied.md"), "existing")?;
    let vault = Vault::with_cache(dir, state.path())?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Vault".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.simulate_keystroke("cmd-p");
    shell.simulate_input("add note from template");
    assert_eq!(
        shell.read(|s, _| s.commands.as_ref().unwrap().rows.len()),
        1
    );
    shell.simulate_keystroke("escape");

    for (input, expected) in [
        ("Occupied", "Untitled.md"),
        ("../invalid", "Untitled 2.md"),
        ("Meeting notes", "Meeting notes.md"),
    ] {
        shell.simulate_keystroke("cmd-n");
        let before = shell.read(|s, cx| {
            let vault = s.editor.read(cx).vault();
            let path = vault.current_path().unwrap();
            assert_eq!(
                s.commands.as_ref().unwrap().field.read(cx).text(),
                path.file_stem().unwrap().to_str().unwrap()
            );
            fs::read(dir.join(path)).unwrap()
        });
        shell.simulate_input(input);
        shell.simulate_keystroke("enter");
        assert_eq!(fs::read(dir.join(expected))?, before);
        shell.read(|s, cx| {
            assert_eq!(
                s.editor.read(cx).vault().current_path(),
                Some(Path::new(expected))
            );
        });
    }
    assert_eq!(fs::read_to_string(dir.join("Occupied.md"))?, "existing");
    assert!(!dir.join("Untitled 3.md").exists());

    let parent = Path::new(noiets_core::TEMPLATES);
    shell.update(|s, w, cx| s.add_note_in(Some(parent), w, cx));
    let created = parent.join("Untitled.md");
    let contents = fs::read(dir.join(&created))?;
    shell.read(|s, cx| {
        assert_eq!(
            s.commands.as_ref().unwrap().field.read(cx).text(),
            "Untitled"
        );
    });
    shell.simulate_input("Meeting template");
    shell.simulate_keystroke("enter");
    let renamed = parent.join("Meeting template.md");
    assert_eq!(fs::read(dir.join(&renamed))?, contents);
    assert!(!dir.join(created).exists());
    shell.read(|s, cx| {
        assert_eq!(
            s.editor.read(cx).vault().current_path(),
            Some(renamed.as_path())
        );
        assert_eq!(&*s.title, "Meeting template");
    });
    shell.simulate_keystroke("cmd-shift-n");
    assert!(!dir.join(parent).join("Untitled Folder").exists());
    Ok(())
}

#[test]
fn rename_panel_selects_the_file_stem_and_uses_a_blank_batch_base() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::write(dir.join("旧🙂.md"), "# Display heading")?;
    fs::create_dir(dir.join("Folder.with.dot"))?;
    let vault = Vault::with_cache(dir, state.path())?;
    let note = vault.trash_target(Path::new("旧🙂.md"))?;
    let folder = vault.trash_target(Path::new("Folder.with.dot"))?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Vault".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.update(|s, w, cx| s.show_item_panel(vec![folder.clone()], false, w, cx));
    shell.read(|s, cx| {
        assert_eq!(
            s.commands.as_ref().unwrap().field.read(cx).text(),
            "Folder.with.dot"
        )
    });
    shell.simulate_keystroke("escape");
    shell.update(|s, w, cx| {
        s.show_item_panel(vec![note], false, w, cx);
        s.commands.as_ref().unwrap().field.update(cx, |field, cx| {
            assert_eq!(field.text(), "旧🙂");
            field.replace_and_mark_text_in_range(None, "Renamed", None, w, cx);
        });
    });
    shell.simulate_keystroke("enter");
    assert!(dir.join("旧🙂.md").is_file());
    assert!(shell.read(|s, _| s.commands.is_some()));
    shell.simulate_keystroke("enter");
    assert!(!dir.join("旧🙂.md").exists());
    assert_eq!(
        fs::read_to_string(dir.join("Renamed.md"))?,
        "# Display heading"
    );
    shell.update(|s, w, cx| {
        let note = s
            .editor
            .read(cx)
            .vault()
            .trash_target(Path::new("Renamed.md"))
            .unwrap();
        s.show_item_panel(vec![note, folder], false, w, cx);
        assert_eq!(s.commands.as_ref().unwrap().field.read(cx).text(), "");
    });
    shell.simulate_input("  Project  ");
    shell.simulate_keystroke("enter");
    assert!(shell.read(|s, _| s.commands.is_none()));
    assert!(dir.join("Project-1.md").is_file());
    assert!(dir.join("Project-2").is_dir());
    Ok(())
}

#[test]
fn rename_panel_prefills_and_replaces_the_full_layout_name() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let store = LayoutStore::new(state.path());
    let layout = SavedLayout {
        name: "Personal notes.md".into(),
        query: "#personal".into(),
    };
    store.save(std::slice::from_ref(&layout))?;
    let vault = Vault::with_cache(root.path(), state.path())?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Vault".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.update(|s, w, cx| {
        s.show_rename_layout(0, w, cx);
        assert_eq!(
            s.commands.as_ref().unwrap().field.read(cx).text(),
            layout.name
        );
    });
    shell.simulate_input("New Name");
    shell.simulate_keystroke("enter");
    assert!(shell.read(|s, _| s.commands.is_none()));
    assert_eq!(
        store.load()?,
        [SavedLayout {
            name: "New Name".into(),
            ..layout
        }]
    );
    Ok(())
}

#[test]
fn uncommitted_text_must_not_activate_a_palette_command() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let vault = Vault::with_cache(root.path(), state.path())?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Vault".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.simulate_keystroke("cmd-p");
    shell.update(|s, w, cx| {
        s.commands.as_ref().unwrap().field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "add", None, w, cx)
        })
    });
    shell.simulate_keystroke("enter");
    assert!(!root.path().join("Untitled.md").exists());
    assert!(shell.read(|s, _| s.commands.is_some()));
    shell.simulate_keystroke("escape");
    Ok(())
}
