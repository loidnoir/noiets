use std::{fs, ops::Range};

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, Result, px, size,
};
use noiets_core::Vault;
use noiets_editor::Editor;
use tempfile::tempdir;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let header = "---\r\nname: 🚲\r\n---\r\n";
    let first = "cafe\u{301} ... déjà!";
    let wrapped = "e\u{301}👩‍💻".repeat(45);
    let source = format!("{header}{first}\r\n{wrapped}\r\nกำ fin🙂");
    let root = tempdir()?;
    let cache = tempdir()?;
    fs::write(root.path().join("Navigation.md"), &source)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("Navigation.md")?;
    let handle = app.open_window(size(px(360.), px(620.)), |window, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        window.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, window, _| window.activate_window())?;
    app.run_until_parked();

    let utf16 = |text: &str| text.encode_utf16().count();
    let body = utf16(header);
    let first_end = body + utf16(first);
    let wrap_start = first_end + 2;
    let end = utf16(&source);
    let draw = |app: &mut HeadlessAppContext| {
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
    };
    let caret = |app: &mut HeadlessAppContext, i: usize| {
        handle.update(app, |editor, window, cx| {
            editor
                .bounds_for_range(i..i, window.bounds(), window, cx)
                .unwrap()
        })
    };
    let select = |app: &mut HeadlessAppContext, offset: usize| {
        handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(offset..offset, window, cx);
        })
    };
    let press =
        |app: &mut HeadlessAppContext, keys: &[&'static str], range: Range<usize>, reversed| {
            app.update_window(handle.into(), |_, window, cx| {
                for &key in keys {
                    assert!(
                        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                        "unhandled key: {key}"
                    );
                }
            })?;
            handle.update(app, |editor, window, cx| {
                let actual = editor.selected_text_range(false, window, cx).unwrap();
                assert_eq!(
                    (actual.range, actual.reversed),
                    (range, reversed),
                    "{keys:?}"
                );
            })
        };

    draw(app)?;
    select(app, body + 3)?;
    press(app, &["cmd-shift-right"], body + 3..first_end, false)?;
    press(app, &["cmd-shift-left"], body..body + 3, true)?;
    press(app, &["cmd-right"], first_end..first_end, false)?;
    press(app, &["cmd-left"], body..body, false)?;
    press(app, &["cmd-down"], end..end, false)?;
    press(app, &["cmd-shift-up"], body..end, true)?;
    press(app, &["cmd-shift-down"], end..end, false)?;
    press(app, &["cmd-up"], body..body, false)?;

    let cafe_end = body + utf16("cafe\u{301}");
    let deja_start = body + utf16("cafe\u{301} ... ");
    let deja_end = first_end - 1;
    press(app, &["alt-right"], cafe_end..cafe_end, false)?;
    press(app, &["alt-shift-right"], cafe_end..deja_end, false)?;
    press(app, &["alt-shift-left"], cafe_end..deja_start, false)?;
    press(app, &["alt-shift-left"], body..cafe_end, true)?;
    select(app, cafe_end - 1)?;
    press(app, &["alt-right"], cafe_end..cafe_end, false)?;
    press(
        app,
        &["cmd-right", "alt-left"],
        deja_start..deja_start,
        false,
    )?;
    press(app, &["cmd-up", "alt-left"], body..body, false)?;
    select(app, wrap_start)?;
    press(app, &["alt-left"], deja_start..deja_start, false)?;
    let thai_start = wrap_start + utf16(&wrapped) + 2;
    select(app, thai_start)?;
    press(
        app,
        &["alt-shift-right"],
        thai_start..thai_start + utf16("กำ"),
        false,
    )?;
    press(app, &["cmd-z"], thai_start..thai_start + utf16("กำ"), false)?;
    handle.update(app, |editor, _, _| assert!(!editor.is_dirty()))?;

    let top = caret(app, wrap_start)?.top();
    let mut positions = wrapped
        .grapheme_indices(true)
        .map(|(i, _)| wrap_start + utf16(&wrapped[..i]));
    let mut before = positions.next().unwrap();
    let (boundary, downstream) = loop {
        let next = positions.next().expect("fixture must soft wrap");
        let bounds = caret(app, next)?;
        if bounds.top() != top {
            break (next, bounds);
        }
        before = next;
    };
    let before_bounds = caret(app, before)?;
    select(app, before)?;
    press(app, &["cmd-shift-right"], before..boundary, false)?;
    draw(app)?;
    let upstream = caret(app, boundary)?;
    assert_eq!(upstream.top(), top);
    assert!(upstream.left() > before_bounds.left());
    press(app, &["cmd-shift-left"], wrap_start..before, true)?;

    select(app, before)?;
    press(
        app,
        &["cmd-shift-right", "right"],
        boundary..boundary,
        false,
    )?;
    draw(app)?;
    assert_eq!(
        caret(app, boundary)?,
        upstream,
        "collapse lost wrap affinity"
    );

    select(app, before)?;
    press(app, &["cmd-right", "cmd-right"], boundary..boundary, false)?;
    draw(app)?;
    assert_eq!(caret(app, boundary)?, upstream);
    press(app, &["cmd-left"], wrap_start..wrap_start, false)?;

    select(app, positions.next().unwrap())?;
    press(app, &["cmd-left"], boundary..boundary, false)?;
    draw(app)?;
    assert_eq!(caret(app, boundary)?, downstream);

    let expect_removed = |app: &mut HeadlessAppContext, removed: Range<usize>| {
        let mut expected: Vec<_> = source.encode_utf16().collect();
        expected.drain(removed);
        handle.update(app, |editor, window, cx| {
            assert_eq!(
                editor
                    .text_for_range(0..end, &mut None, window, cx)
                    .unwrap(),
                String::from_utf16(&expected).unwrap(),
            );
        })
    };
    select(app, body)?;
    press(app, &["cmd-backspace", "alt-backspace"], body..body, false)?;
    expect_removed(app, body..body)?;
    for (key, at, removed) in [
        ("cmd-backspace", before, wrap_start..before),
        ("cmd-delete", before, before..boundary),
        ("alt-backspace", cafe_end, body..cafe_end),
        ("alt-delete", cafe_end, cafe_end..deja_end),
        ("cmd-delete", first_end, first_end..wrap_start),
    ] {
        select(app, at)?;
        press(app, &[key], removed.start..removed.start, false)?;
        expect_removed(app, removed)?;
        press(app, &["cmd-z"], at..at, false)?;
        expect_removed(app, 0..0)?;
    }
    select(app, before)?;
    press(app, &["cmd-right", "cmd-delete"], boundary..boundary, false)?;
    expect_removed(app, 0..0)?;
    press(app, &["cmd-backspace"], wrap_start..wrap_start, false)?;
    expect_removed(app, wrap_start..boundary)?;
    press(app, &["cmd-z"], boundary..boundary, false)?;
    select(app, body + 3)?;
    press(app, &["shift-left"], body + 2..body + 3, true)?;
    press(app, &["cmd-backspace"], body + 2..body + 2, false)?;
    expect_removed(app, body + 2..body + 3)?;
    press(app, &["cmd-z"], body + 2..body + 3, true)?;
    assert_eq!(
        fs::read(root.path().join("Navigation.md"))?,
        source.as_bytes()
    );

    let original_caret = body + 3;
    select(app, original_caret)?;
    handle.update(app, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
        assert_eq!(
            editor.marked_text_range(window, cx),
            Some(original_caret..original_caret + 1)
        );
    })?;
    press(app, &["cmd-right"], first_end + 1..first_end + 1, false)?;
    handle.update(app, |editor, window, cx| {
        assert_eq!(editor.marked_text_range(window, cx), None);
        assert!(editor.is_dirty());
    })?;
    press(app, &["cmd-z"], original_caret..original_caret, false)?;
    handle.update(app, |editor, _, _| assert!(!editor.is_dirty()))?;

    draw(app)?;
    select(app, before)?;
    press(app, &["cmd-right", "down", "up"], boundary..boundary, false)?;
    draw(app)?;
    assert_eq!(
        caret(app, boundary)?,
        upstream,
        "vertical move lost wrap affinity"
    );
    press(app, &["backspace"], before..before, false)?;
    let mut expected: Vec<_> = source.encode_utf16().collect();
    expected.drain(before..boundary);
    handle.update(app, |editor, window, cx| {
        assert_eq!(
            editor
                .text_for_range(0..end, &mut None, window, cx)
                .unwrap(),
            String::from_utf16(&expected).unwrap(),
        );
    })?;
    Ok(())
}
