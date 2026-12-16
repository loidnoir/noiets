use super::super::{LayoutStore, Location, Vault, WritingWindow};
use gpui::{TestApp, TestAppWindow};
use std::{fs, io, path::Path};

fn open(app: &mut TestApp, vault: Vault, state: &Path) -> TestAppWindow<WritingWindow> {
    app.update(crate::app::bind_keys);
    app.update(|cx| cx.set_reduce_motion(true));
    app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Log".into(),
            |_| Ok(LayoutStore::new(state)),
            state.join("settings.toml"),
            w,
            cx,
        )
    })
}

#[test]
fn sidebar_rename_and_move_keep_the_active_draft_and_undo_in_the_new_folder() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir_all(dir.join("Work"))?;
    fs::create_dir_all(dir.join("Archive/Letters"))?;
    fs::write(dir.join("Work/Log.md"), "Saved")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Work/Log.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    let mut shell = open(&mut app, vault, state.path());
    let file = fs::File::options()
        .write(true)
        .open(dir.join("Work/Log.md"))?;
    let tick = std::time::Duration::from_secs(2);
    let modified = file.metadata()?.modified()? + tick;
    file.set_modified(modified)?;
    shell.simulate_keystrokes("ctrl-h r");
    assert!(shell.read(|s, _| s.commands.is_some()));
    file.set_modified(modified + tick)?;
    shell.simulate_input("Day 01");
    shell.simulate_keystroke("enter");
    assert_eq!(fs::read_to_string(dir.join("Work/Day 01.md"))?, "Saved");
    shell.simulate_keystrokes("ctrl-h r");
    shell.simulate_input("Renamed");
    shell.simulate_keystroke("enter");
    assert!(dir.join("Renamed/Day 01.md").exists());
    shell.simulate_keystroke("m");
    shell.simulate_input("letters");
    shell.simulate_keystroke("enter");
    let dest = Path::new("Archive/Letters/Renamed/Day 01.md");
    shell.update(|s, w, cx| {
        let vault = s.editor.read(cx).vault();
        assert_eq!(vault.current_path(), Some(dest));
        assert_eq!(vault.text(), Some("Draft"));
        let bar = s.sidebar.as_ref().unwrap();
        assert!(bar.tree_focus.is_focused(w));
        assert_eq!(
            bar.location,
            Location::Folder(dest.parent().unwrap().into())
        );
        assert_eq!(bar.tree_cursor, bar.location);
        assert_eq!(bar.results.len(), 1);
    });
    assert_eq!(fs::read_to_string(dir.join(dest))?, "Saved");
    shell.simulate_keystrokes("ctrl-l ctrl-l u");
    shell.read(|s, cx| assert_eq!(s.editor.read(cx).vault().text(), Some("Saved")));
    shell.simulate_keystrokes("ctrl-r cmd-s");
    assert_eq!(fs::read_to_string(dir.join(dest))?, "Draft");
    assert!(!dir.join("Work").exists());
    Ok(())
}

#[test]
fn sidebar_visual_note_actions_use_list_order_without_opening_the_highlight() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir(dir.join("Archive"))?;
    for name in ["Log", "Plan", "Other"] {
        fs::write(dir.join(format!("{name}.md")), name)?;
    }
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Log.md")?;
    vault.edit("Unrelated draft")?;
    let mut app = TestApp::new();
    let mut shell = open(&mut app, vault, state.path());
    shell.simulate_keystrokes("ctrl-h / ");
    shell.simulate_input("-");
    shell.simulate_keystrokes("backspace escape g g");
    let names = shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        bar.results
            .iter()
            .map(|&i| s.editor.read(cx).vault().summaries()[i].note.path.clone())
            .collect::<Vec<_>>()
    });
    shell.simulate_keystrokes("v j r");
    shell.simulate_input("Batch");
    shell.simulate_keystroke("enter");
    for (i, name) in names.iter().take(2).enumerate() {
        let new = dir.join(format!("Batch-{}.md", i + 1));
        assert_eq!(
            fs::read_to_string(new)?,
            name.file_stem().unwrap().to_str().unwrap()
        );
    }
    shell.simulate_keystrokes("g g v shift-g m escape m");
    shell.simulate_input("archive");
    shell.simulate_keystroke("enter");
    assert_eq!(fs::read_dir(dir.join("Archive"))?.count(), 3);
    shell.update(|s, w, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.location, Location::Folder("Archive".into()));
        assert!(bar.list_focus.is_focused(w));
        assert_eq!(s.editor.read(cx).vault().text(), Some("Unrelated draft"));
    });
    Ok(())
}

#[test]
fn move_picker_rejects_a_replacement_directory_even_after_filtering() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir(dir.join("Archive"))?;
    fs::write(dir.join("Log.md"), "Saved")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Log.md")?;
    let mut app = TestApp::new();
    let mut shell = open(&mut app, vault, state.path());
    shell.simulate_keystrokes("ctrl-h m");
    fs::rename(dir.join("Archive"), dir.join("Original"))?;
    fs::create_dir(dir.join("Archive"))?;
    shell.simulate_input("Archive");
    shell.simulate_keystroke("enter");
    assert!(dir.join("Log.md").is_file());
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().message.is_some()));
    Ok(())
}

#[test]
fn cancelling_move_keeps_visual_folders_and_reports_partial_batch_rename() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir_all(dir.join("A/Child"))?;
    fs::create_dir(dir.join("B"))?;
    fs::create_dir(dir.join("Taken-1"))?;
    fs::write(dir.join("B/Log.md"), "Saved")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("B/Log.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    let mut shell = open(&mut app, vault, state.path());
    shell.simulate_keystrokes("ctrl-h ctrl-h k v j m escape r");
    shell.simulate_input("Taken");
    shell.simulate_keystroke("enter");
    assert!(dir.join("A/Child").is_dir());
    assert_eq!(fs::read_to_string(dir.join("Taken-2/Log.md"))?, "Saved");
    shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert!(!bar.tree_visual());
        assert!(bar.message.as_deref().unwrap().contains("1 of 2 failed"));
        assert_eq!(s.editor.read(cx).vault().text(), Some("Draft"));
    });
    Ok(())
}

#[test]
fn sidebar_rescan_and_cancel_do_not_save_or_act_on_stale_targets() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::write(dir.join("Log.md"), "Original")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Log.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    let mut shell = open(&mut app, vault, state.path());
    shell.simulate_keystrokes("ctrl-h r b a d escape m escape");
    assert_eq!(fs::read_to_string(dir.join("Log.md"))?, "Original");
    fs::create_dir(dir.join("Inbox"))?;
    fs::write(dir.join("External.md"), "External")?;
    shell.simulate_keystroke("shift-r");
    shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.results.len(), 2);
        let vault = s.editor.read(cx).vault();
        assert_eq!(
            vault.summaries()[bar.results[bar.focused_note().unwrap()]]
                .note
                .path,
            Path::new("Log.md")
        );
        assert_eq!(vault.text(), Some("Draft"));
    });
    shell.simulate_keystroke("r");
    fs::rename(dir.join("Log.md"), dir.join("Old.md"))?;
    fs::write(dir.join("Log.md"), "Replacement")?;
    shell.simulate_input("Bad");
    shell.simulate_keystroke("enter");
    assert!(!dir.join("Bad.md").exists());
    assert_eq!(fs::read_to_string(dir.join("Log.md"))?, "Replacement");
    shell.read(|s, cx| {
        assert!(s.sidebar.as_ref().unwrap().message.is_some());
        assert_eq!(s.editor.read(cx).vault().text(), Some("Draft"));
    });
    Ok(())
}
