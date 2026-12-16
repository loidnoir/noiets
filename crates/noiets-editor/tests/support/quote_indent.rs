use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Result, point, px, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use std::{fs, time::Duration};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "Preface\n\n>Nobody marked\nNobody lazy\nNobody next\n> Nobody spaced\nNobody last\n\nNobody outside";
    let dir = tempdir()?;
    let path = dir.path().join("Quote.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let win = app.open_window(size(px(360.), px(320.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(win.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let words = [
        "Nobody marked",
        "Nobody lazy",
        "Nobody next",
        "Nobody spaced",
        "Nobody last",
        "Nobody outside",
    ]
    .map(|s| source.find(s).unwrap());
    let frame = |app: &mut HeadlessAppContext, ms| -> Result<_> {
        app.advance_clock(Duration::from_millis(ms));
        app.update_window(win.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        let shot = app.capture_screenshot(win.into())?;
        win.update(app, |editor, w, cx| {
            words.map(|i| {
                let b = editor.bounds_for_range(i..i, w.bounds(), w, cx).unwrap();
                let pixel = |v: gpui::Pixels| (f32::from(v) * w.scale_factor()).round() as u32;
                let ink = (pixel(b.left()).saturating_sub(1)..pixel(b.left()) + 12)
                    .find(|&x| {
                        (pixel(b.top())..pixel(b.bottom())).any(|y| {
                            shot[(x, y)].0[0] <= theme::KODA_GLADE.quote.to_be_bytes()[1] + 8
                        })
                    })
                    .expect("visible N at the measured quote text position");
                assert_eq!(
                    editor.character_index_for_point(point(b.left(), b.center().y), w, cx),
                    Some(i)
                );
                (b, ink)
            })
        })
    };
    let preview = frame(app, 0)?;
    for (a, b) in [(0, 1), (0, 2), (3, 4)] {
        assert_eq!(
            preview[a].0.left(),
            preview[b].0.left(),
            "continuation must use the preceding marked text column"
        );
        assert_eq!(preview[a].1, preview[b].1, "the N glyphs should line up");
    }
    let select = |app: &mut HeadlessAppContext, i| {
        win.update(app, |editor, w, cx| {
            editor.set_selected_text_range(i..i, w, cx)
        })
    };
    select(app, words[1] + 4)?;
    let enter = frame(app, 0)?;
    let mid = frame(app, 75)?;
    let raw = frame(app, 250)?;
    select(app, 0)?;
    let exit = frame(app, 0)?;
    let back = frame(app, 75)?;
    let rest = frame(app, 250)?;
    for n in [1, 2, 4] {
        assert_eq!(enter[n], preview[n]);
        assert_eq!(exit[n], raw[n]);
        assert!(raw[n].0.left() < mid[n].0.left() && mid[n].0.left() < preview[n].0.left());
        assert!(raw[n].0.left() < back[n].0.left() && back[n].0.left() < preview[n].0.left());
        assert_eq!(mid[n].0.top(), rest[n].0.top());
    }
    assert_eq!(preview, rest);
    assert_eq!(preview[5], raw[5]);
    assert!(!win.update(app, |editor, _, _| editor.is_dirty())?);
    assert_eq!(fs::read(&path)?, source.as_bytes());
    Ok(())
}
