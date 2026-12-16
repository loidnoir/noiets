use std::fs;

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, Result, px, size,
};
use noiets_core::Vault;
use noiets_editor::Editor;
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "---\r\ntags: [trip]\r\n---\r\n- Route 🚲\r\n\r\n\t3) Load cargo\r\n\t   + [x] Inspect\r\n\t4) Sail\r\n\t5) Dock\r\n\t9) Leave unchanged\r\n\r\n- [ ] Pack the sound kit\r\n  - [ ] Wind cover for the microphone before we go up on deck and record from the starboard side\r\nA plain line below the tasks\r\n\r\n```md\r\n\t3) literal\r\n```\r\n\r\n- Solo";
    let dir = tempdir()?;
    let path = dir.path().join("Route.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(420.), px(460.)), |window, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        window.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let select = |app: &mut HeadlessAppContext, byte: usize| {
        let i = source[..byte].encode_utf16().count();
        handle.update(app, |e, w, cx| e.set_selected_text_range(i..i, w, cx))
    };
    let key = |app: &mut HeadlessAppContext, key: &'static str| {
        app.update_window(handle.into(), |_, w, cx| {
            assert!(
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                "unhandled {key}"
            );
        })
    };
    let check = |app: &mut HeadlessAppContext, expected: &str, byte: usize| {
        handle.update(app, |e, w, cx| {
            let text = e
                .text_for_range(0..expected.encode_utf16().count() + 100, &mut None, w, cx)
                .unwrap();
            assert_eq!(text, expected);
            let i = expected[..byte].encode_utf16().count();
            assert_eq!(e.selected_text_range(false, w, cx).unwrap().range, i..i);
        })
    };
    let solo = source.find("- Solo").unwrap();
    select(app, solo)?;
    for _ in 0..3 {
        key(app, "tab")?;
    }
    key(app, "cmd-right")?;
    let indented = source.replace("- Solo", "\t\t\t- Solo");
    check(app, &indented, indented.len())?;
    key(app, "enter")?;
    let continued = format!("{indented}\r\n\t\t\t- ");
    check(app, &continued, continued.len())?;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    app.advance_clock(std::time::Duration::from_millis(200));
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    handle.update(app, |e, w, cx| {
        let marker = source[..solo].encode_utf16().count() + 3;
        let mut x = |i| e.bounds_for_range(i..i, w.bounds(), w, cx).unwrap().left();
        assert_eq!(x(marker + 2) - x(marker), px(16.));
    })?;
    for _ in 0..4 {
        key(app, "cmd-z")?;
    }
    check(app, source, solo)?;
    let at = source.find("cargo").unwrap();
    let inserted = source
        .replacen("cargo", "\r\n\t4) cargo", 1)
        .replace("4) Sail", "5) Sail")
        .replace("5) Dock", "6) Dock");
    select(app, at)?;
    key(app, "enter")?;
    check(app, &inserted, inserted.find("cargo").unwrap())?;
    key(app, "cmd-z")?;
    check(app, source, at)?;
    key(app, "cmd-shift-z")?;
    check(app, &inserted, inserted.find("cargo").unwrap())?;
    key(app, "cmd-z")?;
    let at = source.find("Inspect").unwrap() + "Inspect".len();
    select(app, at)?;
    let prefix = "\r\n\t   + [ ] ";
    let mut tasks = source.to_string();
    for n in 1..=2 {
        tasks.insert_str(at + (n - 1) * prefix.len(), prefix);
        key(app, "enter")?;
        check(app, &tasks, at + n * prefix.len())?;
    }
    key(app, "cmd-z")?;
    key(app, "cmd-z")?;
    let at = source.find("tasks\r\n").unwrap() + "tasks".len();
    select(app, at)?;
    key(app, "enter")?;
    let mut plain = source.to_string();
    plain.insert_str(at, "\r\n");
    check(app, &plain, at + 2)?;
    key(app, "cmd-z")?;
    check(app, source, at)?;
    let at = source.find("side\r\n").unwrap();
    select(app, at)?;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    handle.update(app, |e, w, cx| {
        let mut y = |byte| {
            let i = source[..byte].encode_utf16().count();
            e.bounds_for_range(i..i, w.bounds(), w, cx).unwrap().top()
        };
        assert!(
            y(at) > y(source.find("Wind cover").unwrap()),
            "the caret must be on a soft wrap"
        );
    })?;
    key(app, "enter")?;
    let mut wrapped = source.to_string();
    let prefix = "\r\n  - [ ] ";
    wrapped.insert_str(at, prefix);
    check(app, &wrapped, at + prefix.len())?;
    key(app, "cmd-z")?;
    let at = source.find("literal").unwrap() + "literal".len();
    select(app, at)?;
    key(app, "enter")?;
    let mut literal = source.to_string();
    literal.insert_str(at, "\r\n\t");
    check(app, &literal, at + 3)?;
    assert_eq!(fs::read(&path)?, source.as_bytes());
    Ok(())
}
