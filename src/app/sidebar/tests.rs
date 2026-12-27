use super::{LayoutStore, Location, NoteSummary, Query, SavedLayout, Vault, WritingWindow};
use gpui::{App, Focusable, TestApp};
use std::fs;

#[test]
fn tag_colors_use_reusable_case_insensitive_slots_with_readable_contrast() {
    use noiets_editor::theme::{KODA_GLADE, KODA_MOSS};

    let luminance = |color: gpui::Rgba| {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let tags = [
        "exhibition",
        "review",
        "socrates",
        "harbor",
        "programming",
        "plato",
        "recording",
        "philosophy",
    ];
    for palette in [KODA_GLADE, KODA_MOSS] {
        let list_bg = gpui::rgb(palette.bg);
        let focused = list_bg.blend(gpui::rgb(palette.heading).opacity(0.30));
        for (slot, tag) in tags.into_iter().enumerate() {
            let color = super::tag_color(tag, palette);
            assert_eq!(color, gpui::rgb(palette.category[slot]).into(), "{tag}");
            assert_eq!(color, super::tag_color(&tag.to_uppercase(), palette));
            let text = color.to_rgb();
            let fg = luminance(text) + 0.05;
            for background in [list_bg, focused] {
                let bg = luminance(background.blend(text.opacity(0.08))) + 0.05;
                let contrast = fg.max(bg) / fg.min(bg);
                assert!(contrast >= 4.5, "{tag} too faint: {contrast:.2}");
            }
        }
        assert_eq!(
            super::tag_color("exhibition", palette),
            super::tag_color("fieldwork", palette)
        );
    }
}

#[test]
fn tag_overflow_accounts_for_the_plain_label_and_its_gap() {
    let tags = ["one", "two", "three"].map(str::to_owned);
    let measure = |text: &str| gpui::px(text.len() as f32 * 5.);
    for (width, shown, overflow) in [
        (15., 0, None),
        (16., 0, Some("+3")),
        (46., 0, Some("+3")),
        (47., 1, Some("+2")),
        (78., 2, Some("+1")),
        (103., 3, None),
    ] {
        let (count, label) = super::view::note_tags_that_fit(&tags, gpui::px(width), measure);
        assert_eq!((count, label.as_deref()), (shown, overflow), "{width}px");
    }
}

#[test]
fn searchable_palettes_route_tags_layouts_notes_and_explicit_saves() -> std::io::Result<()> {
    use std::path::Path;
    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    let dir = root.path();
    fs::write(dir.join("Home.md"), "Home")?;
    fs::write(dir.join("Other.md"), "---\ntags: [harbor]\n---\nOther")?;
    LayoutStore::new(cache.path()).save(&[SavedLayout {
        name: "Ports".into(),
        query: "tag:harbor".into(),
    }])?;
    let mut vault = Vault::with_cache(dir, cache.path())?;
    vault.open_note("Home.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Home".into(),
            |_| Ok(LayoutStore::new(cache.path())),
            cache.path().join("settings.toml"),
            w,
            cx,
        )
    });
    shell.simulate_keystroke("cmd-p");
    shell.simulate_input("#harb");
    shell.simulate_keystroke("enter");
    shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.location, Location::Search);
        assert_eq!(bar.results.len(), 1);
        assert_eq!(
            s.editor.read(cx).vault().current_path(),
            Some(Path::new("Home.md"))
        );
    });
    for term in ["Ports", "Other", "Home"] {
        shell.simulate_keystroke("cmd-o");
        shell.simulate_input(term);
        shell.simulate_keystroke("enter");
        if term == "Other" {
            assert!(app.has_pending_prompt());
            app.simulate_prompt_answer("Discard");
            app.run_until_parked();
        }
        shell.read(|s, cx| {
            if term == "Ports" {
                assert_eq!(s.sidebar.as_ref().unwrap().location, Location::Layout(0));
            } else {
                assert_eq!(
                    s.editor
                        .read(cx)
                        .vault()
                        .current_path()
                        .unwrap()
                        .file_stem()
                        .unwrap(),
                    term
                );
            }
        });
    }
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "Home");
    shell.simulate_keystrokes("i cmd-a");
    shell.simulate_input("Draft");
    shell.simulate_keystroke("cmd-p");
    shell.simulate_input("save note");
    shell.simulate_keystroke("enter");
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "Draft");
    Ok(())
}

#[test]
fn browsing_and_filtering_leave_open_drafts_alone() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir_all(dir.join("Work/Meetings"))?;
    fs::create_dir_all(dir.join("Empty"))?;
    fs::write(dir.join("Home.md"), "Home")?;
    fs::write(
        dir.join("Work/Plan.md"),
        "---\nname: Launch plan\ntags: [meeting]\n---\n# Launch plan\n\nSet dates\n- [ ] Write\n- [x] Review",
    )?;
    fs::write(dir.join("Work/Meetings/Friday.md"), "Friday")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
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
    let rows = |s: &WritingWindow, cx: &App| {
        let bar = s.sidebar.as_ref().unwrap();
        let vault = s.editor.read(cx).vault();
        bar.results
            .iter()
            .map(|&ix| bar.summary(vault, ix).note.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(shell.read(rows), ["Home"]);
    shell.simulate_input("z");
    shell.update(|s, w, cx| s.browse(Location::Folder("Empty".into()), w, cx));
    assert!(shell.read(rows).is_empty());
    shell.update(|s, w, cx| s.browse(Location::Folder("Work".into()), w, cx));
    assert_eq!(shell.read(rows), ["Launch plan"]);
    assert_eq!(
        shell.read(|s, cx| s.editor.read(cx).vault().text().unwrap().to_owned()),
        "zHome"
    );
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.simulate_input("zHome");
    assert_eq!(shell.read(rows), ["Home"]);
    shell.simulate_keystrokes("cmd-a backspace");
    shell.simulate_input("tag:meeting");
    assert_eq!(shell.read(rows), ["Launch plan"]);
    shell.simulate_keystroke("enter");
    assert_eq!(
        shell.read(|s, cx| s.editor.read(cx).vault().text().unwrap().to_owned()),
        "zHome"
    );
    shell.update(|s, w, cx| s.begin_layout(w, cx));
    shell.simulate_input("Meetings");
    shell.simulate_keystroke("enter");
    let store = LayoutStore::new(state.path());
    assert_eq!(
        store.load()?,
        [SavedLayout {
            name: "Meetings".into(),
            query: "tag:meeting".into()
        }]
    );
    shell.update(|s, w, cx| s.browse(Location::Layout(0), w, cx));
    let filtering =
        |s: &mut WritingWindow, w: &mut gpui::Window, cx: &mut gpui::Context<WritingWindow>| {
            s.sidebar
                .as_ref()
                .unwrap()
                .filter
                .focus_handle(cx)
                .is_focused(w)
        };
    assert!(!shell.update(filtering));
    shell.simulate_keystroke("cmd-f");
    assert!(shell.update(filtering));
    shell.simulate_keystrokes("cmd-p escape");
    assert!(shell.update(filtering));
    shell.simulate_keystrokes("cmd-a backspace");
    assert_eq!(shell.read(rows).len(), 3);
    shell.simulate_input("friday");
    shell.simulate_keystroke("escape");
    assert!(!shell.update(filtering));
    assert_eq!(shell.read(rows), ["Friday"]);
    shell.simulate_keystrokes("cmd-p s i d e enter");
    assert!(shell.read(|s, _| !s.sidebar.as_ref().unwrap().visible));
    shell.simulate_keystrokes("cmd-p s i d e enter");
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().visible));
    assert_eq!(shell.read(rows), ["Friday"]);
    shell.update(|s, w, cx| s.browse(Location::Folder("Work/Meetings".into()), w, cx));
    assert_eq!(shell.read(rows), ["Friday"]);
    shell.update(|s, w, cx| s.browse(Location::Layout(0), w, cx));
    assert_eq!(shell.read(rows), ["Launch plan"]);
    shell.simulate_keystrokes("cmd-f cmd-a backspace");
    shell.simulate_input("write");
    assert_eq!(shell.read(rows), ["Launch plan"]);
    shell.update(|s, w, cx| s.persist_layout(w, cx));
    assert_eq!(store.load()?[0].query, "write");
    assert!(!shell.update(filtering));
    shell.simulate_keystroke("cmd-f");
    shell.simulate_input(" nothing");
    assert!(shell.read(rows).is_empty());
    shell.update(|s, w, cx| s.browse(Location::Layout(0), w, cx));
    assert_eq!(shell.read(rows), ["Launch plan"]);
    assert!(!app.has_pending_prompt());
    shell.update(|s, w, cx| s.pick_template("Work".into(), w, cx));
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().picker.is_some()));
    shell.update(|s, w, cx| s.choose_note("Work/Plan.md".into(), w, cx));
    assert!(app.has_pending_prompt());
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().picker.is_none()));
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    shell.simulate_keystroke("cmd-q");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    shell.update(|s, w, cx| s.choose_note("Home.md".into(), w, cx));
    shell.simulate_keystroke("cmd-z");
    assert_eq!(
        shell.read(|s, cx| s.editor.read(cx).vault().text().unwrap().to_owned()),
        "Home"
    );
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "Home");
    shell.simulate_input("new");
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.simulate_keystroke("cmd-s");
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "newHome");
    Ok(())
}

#[test]
fn switching_notes_prompts_only_for_the_current_draft_and_preserves_it_on_failure()
-> std::io::Result<()> {
    use std::path::Path;
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    let home = Path::new("Home.md");
    let other = Path::new("Other.md");
    let hidden = Path::new("Hidden.md");
    fs::write(dir.join(home), "Home\r\n")?;
    fs::write(dir.join(other), "Other")?;
    fs::write(dir.join(hidden), "Hidden")?;
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note(hidden)?;
    vault.edit("Keep")?;
    vault.open_note(home)?;
    vault.edit("Draft")?;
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
    shell.update(|s, w, cx| s.choose_note(home.into(), w, cx));
    assert!(!app.has_pending_prompt());
    for answer in ["Cancel", "Save", "Discard"] {
        shell.update(|s, w, cx| s.choose_note(other.into(), w, cx));
        assert!(app.has_pending_prompt());
        match answer {
            "Save" => fs::write(dir.join(home), "External")?,
            "Discard" => fs::remove_file(dir.join(other))?,
            _ => (),
        }
        app.simulate_prompt_answer(answer);
        app.run_until_parked();
        if answer != "Cancel" {
            assert!(app.has_pending_prompt());
            app.simulate_prompt_answer("OK");
            app.run_until_parked();
        }
        shell.read(|s, cx| {
            let v = s.editor.read(cx).vault();
            assert_eq!(v.current_path(), Some(home));
            assert_eq!(v.text(), Some("Draft"));
            assert_eq!(v.draft_text(hidden), Some("Keep"));
            assert_eq!(&*s.title, "Home");
        });
    }
    assert_eq!(fs::read_to_string(dir.join(home))?, "External");
    fs::write(dir.join(other), "Other")?;
    shell.update(|s, w, cx| s.choose_note(other.into(), w, cx));
    fs::rename(dir.join(other), dir.join("Moved.md"))?;
    fs::write(dir.join(other), "Replacement")?;
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    app.simulate_prompt_answer("OK");
    app.run_until_parked();
    shell.read(|s, cx| assert_eq!(s.editor.read(cx).vault().text(), Some("Draft")));
    shell.update(|s, w, cx| s.choose_note(other.into(), w, cx));
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    shell.read(|s, cx| {
        let v = s.editor.read(cx).vault();
        assert_eq!(v.current_path(), Some(other));
        assert_eq!(v.dirty_notes().collect::<Vec<_>>(), [hidden]);
    });
    shell.update(|s, w, cx| s.choose_note(home.into(), w, cx));
    assert!(!app.has_pending_prompt());
    shell.simulate_keystroke("cmd-z");
    shell.read(|s, cx| assert_eq!(s.editor.read(cx).vault().text(), Some("External")));
    shell.simulate_input("new ");
    shell.update(|s, w, cx| s.choose_note(other.into(), w, cx));
    app.simulate_prompt_answer("Save");
    app.run_until_parked();
    assert_eq!(fs::read_to_string(dir.join(home))?, "new External");
    assert_eq!(fs::read_to_string(dir.join(hidden))?, "Hidden");
    shell.read(|s, cx| assert_eq!(s.editor.read(cx).vault().current_path(), Some(other)));
    shell.update(|s, w, cx| s.choose_note(home.into(), w, cx));
    shell.simulate_keystroke("cmd-z");
    shell.read(|s, cx| assert_eq!(s.editor.read(cx).vault().text(), Some("External")));
    Ok(())
}

#[test]
fn switch_confirmation_does_not_discard_a_more_recent_ime_replacement() -> std::io::Result<()> {
    use gpui::EntityInputHandler;
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    fs::write(root.path().join("Home.md"), "Home")?;
    fs::write(root.path().join("Other.md"), "Other")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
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
        s.editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(Some(0..1), "雪", None, w, cx)
        });
        s.choose_note("Other.md".into(), w, cx);
        s.editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(Some(0..2), "雪", None, w, cx)
        });
    });
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    shell.update(|s, w, cx| {
        s.editor.update(cx, |e, cx| {
            assert_eq!(e.vault().text(), Some("Home"));
            assert_eq!(e.marked_text_range(w, cx), Some(0..1));
            assert_eq!(
                e.text_for_range(0..3, &mut None, w, cx).as_deref(),
                Some("雪me")
            );
        })
    });
    Ok(())
}

#[test]
fn vim_list_ranges_target_visible_notes_without_opening_them() -> std::io::Result<()> {
    use std::path::Path;
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir(dir.join("More"))?;
    fs::write(dir.join("Home.md"), "Original")?;
    for name in [
        "One.md",
        "Two.md",
        "More/Three.md",
        "More/Four.md",
        "More/Five.md",
    ] {
        fs::write(dir.join(name), "matching")?;
    }
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("Home.md")?;
    vault.edit("Unsaved")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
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
    shell.simulate_keystrokes("ctrl-h g g d escape d k");
    assert!(!app.has_pending_prompt());
    shell.simulate_keystrokes("j d d");
    assert!(
        app.has_pending_prompt(),
        "dd should ask before moving the highlighted note"
    );
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.simulate_input("matching");
    shell.simulate_keystroke("escape");
    let rows = shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        let vault = s.editor.read(cx).vault();
        bar.results
            .iter()
            .map(|&ix| vault.summaries()[ix].note.path.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(rows.len(), 5);
    let status =
        |s: &mut WritingWindow, w: &mut gpui::Window, cx: &mut gpui::Context<WritingWindow>| {
            s.vim_status(w, cx).unwrap()
        };
    shell.simulate_keystrokes("shift-g v 2 k");
    assert_eq!(shell.update(status), "VISUAL · 3");
    shell.simulate_keystrokes("j escape d ctrl-l ctrl-h j");
    assert!(!app.has_pending_prompt(), "operator leaked across panes");
    shell.simulate_keystrokes("g g j shift-v j d");
    assert!(app.has_pending_prompt());
    assert!(rows.iter().all(|p| dir.join(p).is_file()));
    app.simulate_prompt_answer("Move to Trash");
    app.run_until_parked();
    for (i, path) in rows.iter().enumerate() {
        assert_eq!(dir.join(path).exists(), !(1..=2).contains(&i));
    }
    shell.simulate_keystrokes("shift-g d k");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Move to Trash");
    app.run_until_parked();
    assert!(dir.join(&rows[0]).exists());
    assert!(rows.iter().skip(1).all(|p| !dir.join(p).exists()));
    shell.read(|s, cx| {
        let vault = s.editor.read(cx).vault();
        assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
        assert_eq!(vault.text().unwrap(), "Unsaved");
        assert_eq!(vault.trash_entries().unwrap().len(), 4);
    });
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "Original");
    let remaining = dir.join(&rows[0]);
    fs::rename(&remaining, dir.join("Previous.md"))?;
    fs::write(&remaining, "Replacement")?;
    shell.simulate_keystrokes("d d");
    assert!(
        !app.has_pending_prompt(),
        "a stale row must not request the replacement"
    );
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().message.is_some()));
    assert_eq!(fs::read_to_string(remaining)?, "Replacement");
    Ok(())
}

#[test]
fn vim_delete_motions_in_a_layout_use_exact_visible_ranges() -> std::io::Result<()> {
    for (keys, expected) in [
        ("3 d d", 1..4),
        ("d 2 j", 1..4),
        ("d g g", 0..2),
        ("d shift-g", 1..5),
        ("v shift-g delete", 1..5),
        ("v g g d", 0..2),
    ] {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::write(dir.join("Home.md"), "Original")?;
        for i in 0..5 {
            fs::write(dir.join(format!("{i}.md")), "matching")?;
        }
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note("Home.md")?;
        let layouts = LayoutStore::new(state.path());
        layouts.save(&[SavedLayout {
            name: "Subset".into(),
            query: "matching".into(),
        }])?;
        let mut app = TestApp::new();
        app.update(super::super::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Home".into(),
                |_| Ok(layouts),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.simulate_keystrokes("cmd-o enter g g j cmd-s");
        shell.update(|s, w, _| {
            let bar = s.sidebar.as_ref().unwrap();
            assert!(bar.list_focus.is_focused(w));
            assert_eq!(bar.focused_note(), Some(1));
        });
        let rows = shell.read(|s, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert_eq!(bar.location, Location::Layout(0));
            let vault = s.editor.read(cx).vault();
            bar.results
                .iter()
                .map(|&ix| vault.summaries()[ix].note.path.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(rows.len(), 5);
        shell.simulate_keystrokes(keys);
        assert!(app.has_pending_prompt(), "{keys}");
        app.simulate_prompt_answer("Move to Trash");
        app.run_until_parked();
        for (i, path) in rows.iter().enumerate() {
            assert_eq!(
                dir.join(path).exists(),
                !expected.contains(&i),
                "{keys}: {i}"
            );
        }
        shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert!(bar.list_focus.is_focused(w));
            assert_eq!(
                bar.focused_note(),
                Some(expected.start.min(bar.results.len() - 1))
            );
            assert_eq!(s.editor.read(cx).vault().text(), Some("Original"));
        });
    }
    Ok(())
}

#[test]
fn vim_notes_cursor_tracks_the_same_note_across_editor_sync() -> std::io::Result<()> {
    use gpui::Focusable;
    use std::{
        path::Path,
        time::{Duration, UNIX_EPOCH},
    };

    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    for (seconds, path, text) in [
        (1, "Home.md", "Home"),
        (2, "Last.md", "match"),
        (3, "Other.md", "match"),
    ] {
        let path = root.path().join(path);
        fs::write(&path, text)?;
        fs::File::open(path)?.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))?;
    }
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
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
    let check_cursor = |s: &mut WritingWindow,
                        w: &mut gpui::Window,
                        cx: &mut gpui::Context<WritingWindow>,
                        row,
                        count| {
        let bar = s.sidebar.as_ref().unwrap();
        let vault = s.editor.read(cx).vault();
        assert!(bar.list_focus.is_focused(w));
        assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
        assert_eq!(bar.results.len(), count);
        let focused = bar.focused_note().unwrap();
        assert_eq!(
            vault.summaries()[bar.results[focused]].note.path,
            Path::new("Other.md")
        );
        assert_eq!(focused, row);
    };
    shell.simulate_keystrokes("ctrl-h k k");
    shell.update(|s, w, cx| check_cursor(s, w, cx, 0, 3));
    shell.simulate_keystrokes("ctrl-l i");
    assert!(shell.update(|s, w, cx| s.editor.focus_handle(cx).is_focused(w)));
    shell.simulate_input("x");
    shell.simulate_keystrokes("escape cmd-s ctrl-h");
    assert_eq!(fs::read_to_string(root.path().join("Home.md"))?, "xHome");
    shell.update(|s, w, cx| check_cursor(s, w, cx, 1, 3));

    shell.simulate_keystroke("/");
    shell.simulate_input("match");
    shell.simulate_keystrokes("escape g g");
    shell.update(|s, w, cx| check_cursor(s, w, cx, 0, 2));
    shell.simulate_keystrokes("ctrl-l shift-a");
    shell.simulate_input(" match");
    shell.simulate_keystrokes("escape ctrl-h");
    shell.update(|s, w, cx| check_cursor(s, w, cx, 1, 3));
    shell.simulate_keystrokes("ctrl-l 0 w d w ctrl-h");
    shell.update(|s, w, cx| check_cursor(s, w, cx, 0, 2));
    Ok(())
}

#[test]
fn vim_filter_pane_transfer_preserves_native_input_and_the_open_draft() -> std::io::Result<()> {
    use gpui::Focusable;
    use std::path::Path;

    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    fs::write(root.path().join("Home.md"), "Home")?;
    fs::write(root.path().join("Other.md"), "jkgg/hll")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Home.md")?;
    vault.edit("Draft")?;
    let mut app = TestApp::new();
    app.update(crate::app::bind_keys);
    let settings = state.path().join("settings.toml");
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
    shell.simulate_keystrokes("ctrl-h ctrl-h g g j enter ctrl-l / j k g g / h l l enter");
    shell.update(|s, w, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert!(bar.filter.focus_handle(cx).is_focused(w));
        assert_eq!(bar.filter.read(cx).text(), "jkgg/hll");
        assert_eq!(bar.results.len(), 1);
    });
    shell.simulate_keystrokes("cmd-enter h j k l enter");
    shell.read(|s, _| {
        let bar = s.sidebar.as_ref().unwrap();
        assert!(matches!(bar.location, Location::Layout(0)));
        assert_eq!(bar.layouts[0].name, "hjkl");
        assert_eq!(bar.layouts[0].query, "jkgg/hll");
    });
    shell.simulate_keystroke("ctrl-h");
    assert!(shell.update(|s, w, _| s.sidebar.as_ref().unwrap().tree_focus.is_focused(w)));
    shell.simulate_keystrokes("ctrl-l / ctrl-l");
    shell.update(|s, w, cx| {
        assert!(s.editor.focus_handle(cx).is_focused(w));
        assert_eq!(
            s.sidebar.as_ref().unwrap().filter.read(cx).text(),
            "jkgg/hll"
        );
        let vault = s.editor.read(cx).vault();
        assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
        assert_eq!(vault.text(), Some("Draft"));
    });
    assert_eq!(fs::read(root.path().join("Home.md"))?, b"Home");
    assert!(!settings.exists());
    Ok(())
}

#[test]
fn note_time_keeps_age_thresholds_and_pluralizes_each_unit() {
    use jiff::Timestamp;

    let note = noiets_core::Note {
        path: "Note.md".into(),
        name: "Note".into(),
        tags: Vec::new(),
        description: None,
        date: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    for (seconds, long, compact) in [
        (59, "now", "now"),
        (60, "1 minute ago", "1m"),
        (3599, "59 minutes ago", "59m"),
        (3600, "1 hour ago", "1h"),
        (86399, "23 hours ago", "23h"),
        (86400, "1 day ago", "1d"),
        (604799, "6 days ago", "6d"),
        (604800, "1 week ago", "1w"),
        (2591999, "4 weeks ago", "4w"),
        (2592000, "1 month ago", "1mo"),
        (31535999, "12 months ago", "12mo"),
        (31536000, "1 year ago", "1y"),
        (63072000, "2 years ago", "2y"),
    ] {
        let now = Timestamp::from_second(seconds).unwrap();
        assert_eq!(
            super::view::note_time(&note, now, |_| true),
            long,
            "{seconds}s"
        );
        assert_eq!(
            super::view::note_time(&note, now, |_| false),
            compact,
            "{seconds}s"
        );
    }
}

#[test]
fn draft_changes_update_only_matching_rows_and_save_all_covers_inactive_notes()
-> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let a = root.path().join("A.md");
    let b = root.path().join("B.md");
    fs::write(&a, "Alpha")?;
    fs::write(&b, "Beta")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("A.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "A".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.simulate_input("tag:work");
    shell.simulate_keystroke("escape");
    let initial = shell.read(|s, cx| s.editor.read(cx).vault().summaries()[0].note.updated_at);
    let draft = "---\nname: My plan\ndate: 20.10.26\ntags: [work]\n---\n- [X] Draft\n";
    app.write_to_clipboard(gpui::ClipboardItem::new_string(draft.into()));
    shell.simulate_keystroke("cmd-v");
    let check = |s: &WritingWindow, cx: &App| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.results.len(), 1);
        let summary = bar.summary(s.editor.read(cx).vault(), bar.results[0]);
        assert_eq!(summary.note.name, "My plan");
        assert_eq!(
            super::view::note_time(&summary.note, initial, |_| false),
            "20.10.2026"
        );
        assert_eq!(summary.note.updated_at, initial);
        assert_eq!((summary.done, summary.total), (1, 1));
        assert_eq!(summary.excerpt, "Draft Alpha");
    };
    shell.read(check);
    shell.simulate_keystroke("cmd-z");
    shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert!(bar.results.is_empty());
        let reverted = bar.summary(s.editor.read(cx).vault(), 0);
        assert_eq!(
            super::view::note_time(&reverted.note, initial, |_| true),
            "now"
        );
    });
    shell.simulate_keystroke("cmd-shift-z");
    shell.update(|s, w, cx| {
        s.editor.update(cx, |e, cx| {
            assert!(e.open_note(std::path::Path::new("B.md"), cx))
        });
        w.focus(&s.editor.focus_handle(cx), cx);
    });
    shell.simulate_input("New ");
    shell.read(check);
    assert_eq!(fs::read(&a)?, b"Alpha");
    assert_eq!(fs::read(&b)?, b"Beta");
    shell.simulate_keystroke("cmd-w");
    app.simulate_prompt_answer("Save");
    app.run_until_parked();
    assert_eq!(fs::read_to_string(&a)?, format!("{draft}Alpha"));
    assert_eq!(fs::read(&b)?, b"New Beta");
    assert_eq!(
        Vault::with_cache(root.path(), state.path())?.current_path(),
        Some(std::path::Path::new("B.md"))
    );
    Ok(())
}

#[test]
fn a_stale_window_cannot_overwrite_another_windows_layouts() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let vault = Vault::with_cache(root.path(), state.path())?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Empty".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.update(|s, w, cx| s.begin_layout(w, cx));
    let latest = [SavedLayout {
        name: "Latest".into(),
        query: "title:notes".into(),
    }];
    let store = LayoutStore::new(state.path());
    store.save(&latest)?;
    shell.simulate_input("Other");
    shell.simulate_keystroke("enter");
    assert_eq!(store.load()?, latest);
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().message.is_some()));
    assert!(fs::read_dir(root.path())?.next().is_none());
    Ok(())
}

fn disclosure_x(window_width: gpui::Pixels) -> gpui::Pixels {
    use gpui::px;
    let width = window_width * super::view::NAVIGATION_WIDTH;
    width - (width * 0.04).min(px(9.)) - (width * 0.025).min(px(5.)) - px(9.)
}

#[test]
fn clicking_folder_rows_selects_and_toggles_them() -> std::io::Result<()> {
    use gpui::{MouseButton, point, px};
    use std::path::Path;

    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path().join("Vault");
    fs::create_dir_all(dir.join("Work/Team"))?;
    for path in ["Home.md", "Work/Plan.md", "Work/Team/Details.md"] {
        fs::write(dir.join(path), "text")?;
    }
    let mut vault = Vault::with_cache(&dir, state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Home".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    let check_folder = |s: &WritingWindow, cx: &App, folder, note| {
        let bar = s.sidebar.as_ref().unwrap();
        let vault = s.editor.read(cx).vault();
        assert!(matches!(&bar.location, Location::Folder(path) if path == Path::new(folder)));
        assert_eq!(bar.results.len(), 1);
        assert_eq!(
            bar.summary(vault, bar.results[0]).note.path,
            Path::new(note)
        );
        assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
    };
    shell.simulate_click(point(px(40.), px(188.)), MouseButton::Left);
    shell.read(|s, cx| check_folder(s, cx, "Work", "Work/Plan.md"));
    assert!(shell.read(|s, _| {
        s.sidebar
            .as_ref()
            .unwrap()
            .expanded
            .contains(Path::new("Work"))
    }));
    app.advance_clock(std::time::Duration::from_millis(180));
    shell.draw();
    shell.simulate_click(point(px(56.), px(188.)), MouseButton::Left);
    shell.read(|s, cx| {
        check_folder(s, cx, "Work", "Work/Plan.md");
        assert!(
            !s.sidebar
                .as_ref()
                .unwrap()
                .expanded
                .contains(Path::new("Work"))
        );
    });
    app.advance_clock(std::time::Duration::from_millis(180));
    shell.draw();
    shell.simulate_click(point(px(40.), px(188.)), MouseButton::Left);
    app.advance_clock(std::time::Duration::from_millis(180));
    shell.draw();
    shell.simulate_click(point(px(55.), px(216.)), MouseButton::Left);
    shell.read(|s, cx| check_folder(s, cx, "Work/Team", "Work/Team/Details.md"));

    let width = shell.update(|_, window, _| window.viewport_size().width);
    let disclosure = point(disclosure_x(width), px(160.));
    shell.simulate_click(disclosure, MouseButton::Left);
    shell.read(|s, cx| check_folder(s, cx, "Work/Team", "Work/Team/Details.md"));
    assert!(!shell.read(|s, _| s.sidebar.as_ref().unwrap().expanded.contains(Path::new(""))));
    shell.simulate_click(point(px(50.), px(160.)), MouseButton::Left);
    shell.read(|s, cx| check_folder(s, cx, "", "Home.md"));
    shell.simulate_click(point(px(40.), px(188.)), MouseButton::Left);
    shell.read(|s, cx| check_folder(s, cx, "Work", "Work/Plan.md"));
    Ok(())
}

#[test]
fn enter_toggles_the_highlighted_folder_while_l_only_opens() -> std::io::Result<()> {
    use std::path::Path;
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    fs::create_dir_all(root.path().join("Work/Team"))?;
    fs::write(root.path().join("Home.md"), "Home")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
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
    shell.simulate_keystrokes("ctrl-h ctrl-h j");
    for (keys, folder, open) in [
        ("enter", "Work", true),
        ("enter", "Work", false),
        ("enter", "Work", true),
        ("l", "Work", true),
        ("h", "Work", false),
        ("l", "Work", true),
        ("k enter", "", false),
        ("enter", "", true),
    ] {
        shell.simulate_keystrokes(keys);
        shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert!(bar.tree_focus.is_focused(w));
            assert_eq!(bar.location, Location::Folder(folder.into()));
            assert_eq!(bar.tree_cursor, bar.location);
            assert_eq!(
                bar.expanded.contains(Path::new(folder)),
                open,
                "{keys} on {folder}"
            );
            assert_eq!(
                s.editor.read(cx).vault().current_path(),
                Some(Path::new("Home.md"))
            );
        });
    }
    shell.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().expanded.contains(Path::new(""))));
    shell.simulate_keystrokes("ctrl-l /");
    assert!(shell.update(|s, w, cx| {
        s.sidebar
            .as_ref()
            .unwrap()
            .filter
            .focus_handle(cx)
            .is_focused(w)
    }));
    shell.simulate_input("sort:date:asc");
    shell.simulate_keystrokes("ctrl-h l");
    shell.read(|s, cx| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.filter.read(cx).text(), "sort:date:asc");
    });
    Ok(())
}

#[test]
fn tree_search_previews_disclosure_and_repeats_accepted_queries() -> std::io::Result<()> {
    use std::path::Path;

    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path().join("Vault");
    fs::create_dir_all(dir.join("Archive/Inner/Trail"))?;
    fs::create_dir_all(dir.join("Projects/Track"))?;
    fs::create_dir_all(dir.join("Zoo/Trainer"))?;
    for n in 0..40 {
        fs::create_dir(dir.join(format!("Folder {n}")))?;
    }
    fs::write(dir.join("Home.md"), "Home")?;
    let mut vault = Vault::with_cache(&dir, state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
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
    let check = |s: &mut WritingWindow,
                 w: &mut gpui::Window,
                 cx: &mut gpui::Context<WritingWindow>,
                 status,
                 cursor: &str,
                 archive,
                 projects| {
        assert_eq!(s.vim_status(w, cx).as_deref(), Some(status));
        let bar = s.sidebar.as_ref().unwrap();
        assert!(bar.tree_focus.is_focused(w));
        assert!(bar.folder_is_visible(Path::new(cursor)));
        assert_eq!(bar.tree_cursor, Location::Folder(cursor.into()));
        assert_eq!(bar.location, Location::Folder("".into()));
        assert!(bar.expanded.contains(Path::new("")));
        assert_eq!(bar.expanded.contains(Path::new("Archive")), archive);
        assert_eq!(bar.expanded.contains(Path::new("Archive/Inner")), archive);
        assert_eq!(bar.expanded.contains(Path::new("Projects")), projects);
    };
    let trail = "Archive/Inner/Trail";
    let track = "Projects/Track";
    let trainer = "Zoo/Trainer";
    let normal = "TREE · NORMAL";
    let visual = "TREE · VISUAL";
    let offset = |s: &WritingWindow, _: &App| s.sidebar.as_ref().unwrap().folders.offset().y;
    shell.simulate_keystrokes("ctrl-h ctrl-h v 2");
    for (keys, status, cursor, archive, projects) in [
        ("/", "TREE · NORMAL  /", "", false, false),
        ("shift-t", "TREE · NORMAL  /T", trail, true, false),
        ("r", "TREE · NORMAL  /Tr", trail, true, false),
        ("a c", "TREE · NORMAL  /Trac", track, false, true),
        ("z", "TREE · NORMAL  /Tracz", "", false, false),
        ("backspace", "TREE · NORMAL  /Trac", track, false, true),
        (
            "backspace backspace backspace backspace",
            "TREE · NORMAL  /",
            "",
            false,
            false,
        ),
        ("t r a c", "TREE · NORMAL  /trac", track, false, true),
        ("escape", normal, "", false, false),
        ("/ t r a enter", normal, trail, true, false),
        ("v 2 n", visual, track, true, true),
        ("n", visual, trainer, true, true),
        ("n", visual, trail, true, true),
        ("shift-n", visual, trainer, true, true),
        ("shift-n", visual, track, true, true),
        ("shift-n", visual, trail, true, true),
        ("escape", normal, trail, true, true),
    ] {
        shell.simulate_keystrokes(keys);
        shell.update(|s, w, cx| check(s, w, cx, status, cursor, archive, projects));
        if keys == "a c" {
            app.advance_clock(std::time::Duration::from_millis(180));
            shell.draw();
            assert!(shell.read(offset) < gpui::px(0.));
        }
    }
    shell.simulate_keystroke("l");
    shell.read(|s, _| {
        assert_eq!(
            s.sidebar.as_ref().unwrap().location,
            Location::Folder("Archive/Inner/Trail".into())
        )
    });
    Ok(())
}

#[test]
fn tree_search_takes_command_keys_as_text_and_cancels_on_blur() -> std::io::Result<()> {
    use gpui::{MouseButton, point, px};
    use std::path::Path;

    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path().join("Vault");
    fs::create_dir_all(dir.join("Work/Team"))?;
    fs::create_dir(dir.join("Zed"))?;
    fs::write(dir.join("Home.md"), "Home")?;
    let mut vault = Vault::with_cache(&dir, state.path())?;
    vault.open_note("Home.md")?;
    vault.edit("Draft")?;
    let store = LayoutStore::new(state.path());
    store.save(&[SavedLayout {
        name: "Daily Review".into(),
        query: "tag:review".into(),
    }])?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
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
    let width = shell.update(|_, w, cx| {
        w.activate_window();
        cx.set_reduce_motion(true);
        w.viewport_size().width
    });
    shell.simulate_keystrokes("ctrl-h ctrl-h j d n d");
    assert!(
        !app.has_pending_prompt(),
        "n must clear pending d without a match"
    );
    shell.simulate_keystrokes("escape k 3 shift-n j g n");
    shell.read(|s, _| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.tree_cursor, Location::Folder("Work".into()));
        assert!(!bar.tree_g);
    });
    shell.simulate_keystrokes("d /");
    shell.simulate_keystrokes("j k h l g g shift-g d x v n 2 a r m space / shift-n");
    assert!(!app.has_pending_prompt());
    shell.update(|s, w, cx| {
        assert_eq!(
            s.vim_status(w, cx).as_deref(),
            Some("TREE · NORMAL  /jkhlggGdxvn2arm /N")
        );
        let bar = s.sidebar.as_ref().unwrap();
        assert!(!bar.tree_visual());
        assert!(bar.tree_delete.is_none());
        assert_eq!(bar.tree_cursor, Location::Folder("Work".into()));
        assert!(bar.filter.read(cx).text().is_empty());
    });
    shell.simulate_keystrokes("escape / d a i l y");
    shell.read(|s, _| assert_eq!(s.sidebar.as_ref().unwrap().tree_cursor, Location::Layout(0)));
    shell.simulate_keystrokes("escape / v a u l t");
    shell.read(|s, _| {
        assert_eq!(
            s.sidebar.as_ref().unwrap().tree_cursor,
            Location::Folder("".into())
        )
    });
    shell.simulate_keystrokes("escape / t r a s h");
    shell.read(|s, _| {
        assert_eq!(
            s.sidebar.as_ref().unwrap().tree_cursor,
            Location::Folder("Work".into())
        )
    });
    shell.simulate_keystrokes("escape / t");
    shell.read(|s, _| {
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.tree_cursor, Location::Folder("Work/Team".into()));
        assert!(bar.expanded.contains(Path::new("Work")));
    });
    let chevron = point(disclosure_x(width), px(232.));
    let work_expanded = |s: &WritingWindow, _: &App| {
        s.sidebar
            .as_ref()
            .unwrap()
            .expanded
            .contains(Path::new("Work"))
    };
    for expanded in [false, true] {
        shell.simulate_click(chevron, MouseButton::Left);
        assert_eq!(shell.read(work_expanded), expanded);
        shell.update(|s, w, cx| {
            assert_eq!(s.vim_status(w, cx).as_deref(), Some("TREE · NORMAL  /t"))
        });
    }
    shell.simulate_keystroke("escape");
    assert!(
        shell.read(work_expanded),
        "manual expansion must survive Escape"
    );
    shell.simulate_click(chevron, MouseButton::Left);
    shell.simulate_keystrokes("/ alt-o->ø alt-backspace");
    shell.update(|s, w, cx| assert_eq!(s.vim_status(w, cx).as_deref(), Some("TREE · NORMAL  /ø")));
    shell.simulate_keystrokes("backspace t cmd-s ctrl-l");
    shell.draw();
    let list_focused = shell.update(|s, w, _| s.sidebar.as_ref().unwrap().list_focus.is_focused(w));
    assert_eq!(
        (
            fs::read_to_string(dir.join("Home.md"))?.as_str(),
            list_focused
        ),
        ("Draft", true)
    );
    shell.simulate_keystroke("ctrl-h");
    shell.update(|s, w, cx| {
        assert_eq!(s.vim_status(w, cx).as_deref(), Some("TREE · NORMAL"));
        let bar = s.sidebar.as_ref().unwrap();
        assert_eq!(bar.tree_cursor, Location::Folder("Work".into()));
        assert!(!bar.expanded.contains(Path::new("Work")));
    });
    shell.simulate_keystrokes("/ z backspace backspace");
    shell.update(|s, w, cx| assert_eq!(s.vim_status(w, cx).as_deref(), Some("TREE · NORMAL")));
    Ok(())
}

#[test]
fn independent_scrolling_and_disclosure_survive_toggle() -> std::io::Result<()> {
    use gpui::{MouseButton, point, px};
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    for n in 0..55 {
        fs::create_dir(root.path().join(format!("Folder {n}")))?;
        fs::write(root.path().join(format!("{n}.md")), "text")?;
    }
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("0.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "0".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    let width = shell.update(|_, window, _| window.viewport_size().width);
    let offsets = |s: &WritingWindow, _: &App| {
        let bar = s.sidebar.as_ref().unwrap();
        (
            bar.folders.offset().y,
            bar.notes.0.borrow().base_handle.offset().y,
        )
    };
    let disclosure = point(disclosure_x(width), px(160.));
    shell.simulate_click(disclosure, MouseButton::Left);
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().expanded.is_empty()));
    assert_eq!(
        shell.read(|s, _| s.sidebar.as_ref().unwrap().results.len()),
        55
    );
    shell.simulate_click(disclosure, MouseButton::Left);
    app.advance_clock(std::time::Duration::from_millis(180));
    shell.draw();
    let before = shell.read(offsets);
    shell.simulate_scroll(point(px(50.), px(220.)), point(px(0.), px(-130.)));
    let left = shell.read(offsets);
    assert!(left.0 < before.0);
    assert_eq!(left.1, before.1);
    let notes_x = width * (super::view::NAVIGATION_WIDTH + super::view::NOTES_WIDTH / 2.);
    shell.simulate_scroll(point(notes_x, px(220.)), point(px(0.), px(140.)));
    let both = shell.read(offsets);
    assert_eq!(left.0, both.0);
    assert_ne!(left.1, both.1);
    shell.simulate_keystrokes("cmd-p s i d e enter cmd-p s i d e enter");
    assert_eq!(shell.read(offsets), both);
    shell.update(|s, _, cx| s.editor.update(cx, |editor, cx| editor.set_vim(true, cx)));
    shell.simulate_keystrokes("ctrl-h shift-g");
    let last_note = shell.read(offsets);
    assert!(last_note.1 < both.1);
    assert_eq!(last_note.0, both.0);
    shell.simulate_keystrokes("ctrl-h shift-g");
    assert!(shell.read(offsets).0 < last_note.0);
    shell.simulate_keystrokes("g g");
    assert_eq!(shell.read(offsets).0, px(0.));
    assert_eq!(fs::read(root.path().join("0.md"))?, b"text");
    assert_eq!(
        Vault::with_cache(root.path(), state.path())?.current_path(),
        Some(std::path::Path::new("0.md"))
    );
    Ok(())
}

#[test]
fn sidebar_create_actions_use_the_highlight_or_the_right_clicked_folder() -> std::io::Result<()> {
    use gpui::{MouseButton, point, px};
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir(dir.join("Art"))?;
    fs::create_dir(dir.join("Work"))?;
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
            state.path().join("settings.toml"),
            w,
            cx,
        )
    });
    let art = point(px(40.), px(188.));
    shell.simulate_click(art, MouseButton::Right);
    assert!(!app.has_pending_prompt());
    shell.simulate_keystrokes("ctrl-l escape");
    assert!(!dir.join("Art/Untitled.md").exists());
    shell.simulate_click(art, MouseButton::Right);
    shell.simulate_click(art + point(px(50.), px(46.)), MouseButton::Left);
    assert!(dir.join("Art/Untitled Folder").is_dir());
    shell.simulate_keystrokes("shift-g d shift-a");
    assert!(dir.join("Work/Untitled Folder").is_dir());
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().tree_delete.is_none()));
    shell.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("shift-a").unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    assert!(!dir.join("Work/Untitled Folder/Untitled Folder").exists());
    shell.simulate_keystroke("a");
    let path = "Work/Untitled Folder/Untitled.md";
    assert!(app.has_pending_prompt());
    assert!(!dir.join(path).exists());
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    assert!(dir.join(path).is_file());
    assert!(shell.read(|s, _| s.commands.is_some()));
    shell.simulate_keystrokes("escape ctrl-h a");
    assert!(dir.join("Work/Untitled Folder/Untitled 2.md").is_file());
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, "Saved");
    assert!(!app.has_pending_prompt());
    Ok(())
}

#[test]
fn templates_are_flat_searchable_and_copy_saved_markdown_into_the_cursor_folder()
-> std::io::Result<()> {
    use std::path::Path;
    let dir = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("Work"))?;
    fs::write(dir.path().join("Home.md"), "Home")?;
    let mut vault = Vault::with_cache(dir.path(), state.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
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
    shell.simulate_keystrokes("ctrl-h ctrl-h g g enter shift-a cmd-shift-n a");
    assert!(shell.read(|s, _| s.commands.is_some()));
    shell.simulate_input("Brief");
    shell.simulate_keystroke("enter");
    let template = dir.path().join(".templates/Brief.md");
    assert_eq!(fs::read_to_string(&template)?, "---\ntags: []\n---\n");
    assert_eq!(fs::read_dir(dir.path().join(".templates"))?.count(), 1);
    assert!(!dir.path().join("Untitled Folder").exists());
    shell.simulate_keystroke("i");
    shell.simulate_input("Hello 雪");
    shell.simulate_keystrokes("escape cmd-s ctrl-h / b r i e f escape");
    assert_eq!(
        shell.read(|s, _| s.sidebar.as_ref().unwrap().results.len()),
        1
    );
    let original = fs::read_to_string(&template)?;
    assert!(original.contains("Hello 雪"));
    shell.simulate_keystrokes("ctrl-h g g j enter ctrl-l / b r i e f escape");
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().results.is_empty()));
    shell.simulate_keystrokes("ctrl-h shift-g t b r i enter");
    assert!(shell.read(|s, _| s.commands.is_some()));
    shell.simulate_input("Meeting");
    shell.simulate_keystroke("enter");
    let path = Path::new("Work/Meeting.md");
    shell.read(|s, cx| {
        let vault = s.editor.read(cx).vault();
        assert_eq!(vault.current_path(), Some(path));
        assert_eq!(vault.text(), Some(original.as_str()));
        assert_eq!(s.sidebar.as_ref().unwrap().selected_folder(), path.parent());
    });
    assert_eq!(fs::read_to_string(dir.path().join(path))?, original);
    shell.simulate_keystrokes("shift-a x escape cmd-s");
    assert_ne!(fs::read_to_string(dir.path().join(path))?, original);
    assert_eq!(fs::read_to_string(template)?, original);
    Ok(())
}

#[test]
fn folder_menu_never_moves_a_replacement_at_the_same_path() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    let folder = dir.join("Art");
    fs::create_dir(&folder)?;
    let vault = Vault::with_cache(dir, state.path())?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Art".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    shell.simulate_click(
        gpui::point(gpui::px(40.), gpui::px(188.)),
        gpui::MouseButton::Right,
    );
    assert!(shell.read(|s, _| s.context_menu.is_some()));
    fs::rename(&folder, dir.join("Original"))?;
    fs::create_dir(&folder)?;
    fs::write(folder.join("New.md"), "Keep")?;
    shell.simulate_keystrokes("down down down enter");
    if app.has_pending_prompt() {
        app.simulate_prompt_answer("Move to Trash");
        app.run_until_parked();
    }
    assert!(dir.join("Original").is_dir());
    assert_eq!(fs::read_to_string(folder.join("New.md"))?, "Keep");
    assert!(!dir.join(".trash").exists());
    Ok(())
}

#[test]
fn trash_controls_target_the_clicked_note_and_keep_previews_read_only() -> std::io::Result<()> {
    use gpui::{MouseButton, point, px};
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let note = root.path().join("Log.md");
    fs::write(&note, "# One\n\nOriginal")?;
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note("Log.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Log".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    let width = shell.update(|_, window, _| window.viewport_size().width);
    let center = width * (super::view::NAVIGATION_WIDTH + super::view::NOTES_WIDTH / 2.);
    let row = point(center, px(120.));
    let backup = root.path().join("Original.md");
    for folder in [true, false] {
        shell.simulate_click(row, MouseButton::Right);
        assert!(!app.has_pending_prompt());
        shell.simulate_keystrokes("down down down enter");
        assert!(app.has_pending_prompt());
        fs::rename(&note, &backup)?;
        if folder {
            fs::create_dir(&note)?;
        } else {
            fs::write(&note, "Replacement")?;
        }
        app.simulate_prompt_answer("Move to Trash");
        app.run_until_parked();
        assert!(note.exists());
        assert!(!root.path().join(".trash").exists());
        if folder {
            fs::remove_dir(&note)?;
        } else {
            fs::remove_file(&note)?;
        }
        fs::rename(&backup, &note)?;
        shell.update(|s, w, cx| s.browse(Location::Folder(Default::default()), w, cx));
    }
    shell.simulate_click(row, MouseButton::Right);
    assert!(!app.has_pending_prompt());
    shell.simulate_keystrokes("down down down enter");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Move to Trash");
    app.run_until_parked();
    assert!(!note.exists());
    shell.simulate_click(point(px(25.), px(118.)), MouseButton::Left);
    shell.simulate_click(row, MouseButton::Left);
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().previewing()));
    shell.simulate_keystrokes("cmd-a backspace cmd-s");
    assert!(!shell.read(|s, cx| s.editor.read(cx).has_unsaved_changes()));
    shell.simulate_click(point(width - px(94.), px(57.)), MouseButton::Left);
    assert_eq!(fs::read(note)?, b"# One\n\nOriginal");
    assert!(!shell.read(|s, _| s.sidebar.as_ref().unwrap().previewing()));
    Ok(())
}

#[test]
fn trash_move_preview_filter_and_restore_preserve_other_drafts() -> std::io::Result<()> {
    use gpui::Focusable;
    use std::path::Path;
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir_all(dir.join("Archive/Tape"))?;
    let log = dir.join("Archive/Tape/Log.md");
    let home = dir.join("Home.md");
    fs::write(&log, "Log\r\n")?;
    fs::write(&home, "Home")?;
    fs::write(dir.join("Archive/Tape/cover.png"), [0, 1, 2])?;
    let mut vault = Vault::with_cache(dir, state.path())?;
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
    shell.simulate_input("draft ");
    shell.update(|s, w, cx| {
        s.editor.update(cx, |e, cx| {
            assert!(e.open_note(Path::new("Archive/Tape/Log.md"), cx))
        });
        w.focus(&s.editor.focus_handle(cx), cx);
    });
    shell.simulate_input("ferry ");
    shell.update(|s, w, cx| s.request_trash("Archive/Tape".into(), w, cx));
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(fs::read(&log)?, b"Log\r\n");
    assert!(!dir.join(".trash").exists());
    shell.update(|s, w, cx| s.request_trash("Archive/Tape".into(), w, cx));
    app.simulate_prompt_answer("Save and Move to Trash");
    app.run_until_parked();
    assert!(!log.exists());
    assert_eq!(fs::read(&home)?, b"Home");
    shell.read(|s, cx| {
        let vault = s.editor.read(cx).vault();
        assert!(vault.current_path().is_none());
        assert_eq!(vault.draft_text(Path::new("Home.md")), Some("draft Home"));
    });
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.simulate_input("ferry");
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().results.is_empty()));
    shell.update(|s, w, cx| s.choose_note("Home.md".into(), w, cx));
    shell.update(|s, w, cx| s.browse(Location::Trash, w, cx));
    shell.simulate_keystroke("cmd-f");
    shell.simulate_input("absent");
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().results.is_empty()));
    shell.simulate_keystrokes("cmd-a backspace");
    shell.simulate_input("ferry");
    assert_eq!(
        shell.read(|s, _| s.sidebar.as_ref().unwrap().results.len()),
        1
    );
    shell.update(|s, w, cx| s.preview_trash(0, None, w, cx));
    shell.update(|s, w, cx| s.preview_trash(0, Some(0), w, cx));
    shell.simulate_keystroke("cmd-f");
    shell.simulate_input("NOTFOUND");
    assert!(!shell.read(|s, _| s.sidebar.as_ref().unwrap().previewing()));
    shell.simulate_keystrokes("cmd-a backspace");
    shell.update(|s, w, cx| s.preview_trash(0, Some(0), w, cx));
    shell.simulate_keystrokes("cmd-s cmd-p s i d e enter cmd-p s i d e enter");
    assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().trash.preview.is_some()));
    assert_eq!(fs::read(&home)?, b"Home");
    fs::remove_dir(dir.join("Archive"))?;
    shell.update(|s, w, cx| s.restore_trash(w, cx));
    assert_eq!(fs::read(&log)?, b"ferry Log\r\n");
    assert_eq!(fs::read(dir.join("Archive/Tape/cover.png"))?, [0, 1, 2]);
    shell.read(|s, cx| {
        let vault = s.editor.read(cx).vault();
        assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
        assert_eq!(vault.text(), Some("draft Home"));
        assert!(s.sidebar.as_ref().unwrap().results.is_empty());
    });
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    assert_eq!(
        shell.read(|s, _| s.sidebar.as_ref().unwrap().results.len()),
        2
    );
    shell.simulate_keystrokes("escape cmd-z");
    assert_eq!(
        shell.read(|s, cx| s.editor.read(cx).vault().text().unwrap().to_owned()),
        "Home"
    );
    Ok(())
}

#[test]
fn tags_with_quotes_spaces_and_backslashes_round_trip_through_search() {
    for tag in [
        "ops\"blue",
        "ops \"red\" folder",
        r"ops\64",
        "ops\\\"red",
        "ops \"blue\"",
    ] {
        assert_eq!(
            Query::parse(&Query::value("tag", tag)).terms,
            vec![format!("tag:{tag}")]
        );
    }
}

#[test]
fn search_sorts_by_calendar_date_including_drafts_and_saved_layouts() -> std::io::Result<()> {
    use std::time::{Duration, UNIX_EPOCH};
    let root = tempfile::tempdir()?;
    let state = tempfile::tempdir()?;
    let dir = root.path();
    for (path, text, year) in [
        (
            "A.md",
            "---\ndate: 31.12.1999\ntags: [work]\n---\nOne",
            2024,
        ),
        (
            "B.md",
            "---\ndate: 2028-01-02\ntags: [work]\n---\nTwo",
            2020,
        ),
        ("C.md", "---\ntags: [work]\n---\nThree", 2022),
        ("D.md", "---\ndate: 02.01.28\n---\nsort:date:desc", 2021),
    ] {
        let path = dir.join(path);
        fs::write(&path, text)?;
        fs::File::open(path)?
            .set_modified(UNIX_EPOCH + Duration::from_secs((year - 1970) * 31_557_600))?;
    }
    let mut vault = Vault::with_cache(dir, state.path())?;
    vault.open_note("C.md")?;
    let mut app = TestApp::new();
    app.update(super::super::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "C".into(),
            |_| Ok(LayoutStore::new(state.path())),
            w,
            cx,
        )
    });
    let order = |s: &WritingWindow, cx: &App| {
        let bar = s.sidebar.as_ref().unwrap();
        let vault = s.editor.read(cx).vault();
        bar.results
            .iter()
            .map(|&ix| bar.summary(vault, ix).note.name.clone())
            .collect::<String>()
    };
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    assert_eq!(shell.read(order), "ACDB");
    for (query, expected) in [
        ("sort:date:desc", "BDCA"),
        ("SORT:DATE:ASC", "ACBD"),
        ("sort:modified:asc", "BDCA"),
        ("sort:modified:desc", "ACDB"),
        ("\"sort:date:desc\"", "D"),
        ("tag:work sort:date:desc", "BCA"),
    ] {
        shell.simulate_keystrokes("cmd-a backspace");
        assert_eq!(shell.read(order), "ACDB");
        shell.simulate_input(query);
        assert_eq!(shell.read(order), expected, "{query}");
    }
    shell.update(|s, w, cx| s.begin_layout(w, cx));
    shell.simulate_input("Meetings");
    shell.simulate_keystroke("enter");
    shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
    shell.update(|s, w, cx| s.browse(Location::Layout(0), w, cx));
    assert_eq!(shell.read(order), "BCA");
    shell.simulate_keystrokes("escape left");
    shell.update(|s, w, cx| {
        s.sidebar.as_mut().unwrap().note_cursor = Some(0);
        s.editor.update(cx, |editor, cx| {
            use gpui::EntityInputHandler;
            editor.replace_text_in_range(Some(4..4), "date: 01.01.2030\n", w, cx);
        });
    });
    shell.draw();
    shell.read(|s, cx| {
        assert_eq!(
            s.editor.read(cx).vault().text(),
            Some("---\ndate: 01.01.2030\ntags: [work]\n---\nThree")
        )
    });
    assert_eq!(shell.read(order), "CBA");
    assert_eq!(
        shell.read(|s, _| s.sidebar.as_ref().unwrap().note_cursor),
        Some(1)
    );
    shell.simulate_keystroke("cmd-z");
    assert_eq!(shell.read(order), "BCA");
    assert_eq!(
        shell.read(|s, _| s.sidebar.as_ref().unwrap().note_cursor),
        Some(0)
    );
    assert_eq!(
        fs::read_to_string(dir.join("C.md"))?,
        "---\ntags: [work]\n---\nThree"
    );
    assert!(!app.has_pending_prompt());
    Ok(())
}

#[test]
fn query_combines_body_terms_with_exact_tags_and_scoped_folders() {
    let item = NoteSummary {
        note: noiets_core::Note {
            path: "Work/Team A/Plan.md".into(),
            name: "Équipe".into(),
            tags: vec!["team work".into()],
            description: None,
            date: None,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            updated_at: jiff::Timestamp::UNIX_EPOCH,
        },
        body: "Let’s bring the camera".into(),
        excerpt: String::new(),
        total: 0,
        done: 0,
    };
    let body = std::cell::OnceCell::new();
    for filter in [
        "title:ÉQ camera",
        "tag:\"team work\" folder:\"Work/Team A\"",
        "folder:work BRING",
        "folder:wor",
        "folder:team",
    ] {
        assert!(Query::parse(filter).matches(&item, &body), "{filter}");
    }
    for filter in [
        "tag:team",
        "title:camera",
        "folder:plan",
        "folder:work/team",
        "camera fish",
    ] {
        assert!(!Query::parse(filter).matches(&item, &body), "{filter}");
    }
}
