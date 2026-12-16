use std::{env, fs, path::PathBuf};

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, Result, px, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let intro = "- [ ] Check supplies\r\n\r\nPer-sample summary:\r\n";
    let outro = "\r\n\r\nMore supplies:\r\n| Name | Qty |";
    let source = format!(
        "{intro}{}{outro}",
        concat!(
            "  |Item|Qty|Pier|\r\n",
            "  |:---|---:|:---:| \r\n",
            "  |Wide West|125|北|\r\n",
            "  |iii|3|A|"
        )
    );
    let dir = tempdir()?;
    let path = dir.path().join("Supplies.md");
    fs::write(&path, &source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(480.), px(340.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let select = |app: &mut HeadlessAppContext, range| -> Result<()> {
        handle.update(app, |e, w, cx| e.set_selected_text_range(range, w, cx))?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    let draw = |app: &mut HeadlessAppContext, offset| select(app, offset..offset);
    let caret = |app: &mut HeadlessAppContext, needle: &str| {
        let byte = source.find(needle).unwrap();
        let i = source[..byte].encode_utf16().count();
        handle.update(app, |e, w, cx| {
            e.bounds_for_range(i..i, w.bounds(), w, cx).unwrap()
        })
    };
    let key = |app: &mut HeadlessAppContext, key| {
        app.update_window(handle.into(), |_, w, cx| {
            assert!(
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                "{key}"
            );
        })
    };
    let draft = |app: &mut HeadlessAppContext| {
        handle.update(app, |e, w, cx| {
            let text = e.text_for_range(0..4096, &mut None, w, cx).unwrap();
            let selection = e.selected_text_range(false, w, cx).unwrap().range;
            (text, selection)
        })
    };
    let offset = |needle| {
        source[..source.find(needle).unwrap()]
            .encode_utf16()
            .count()
    };
    let edit = offset("iii") + 3;
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        draw(app, 0)?;
        let preview = app.capture_screenshot(handle.into())?;
        let first = caret(app, "|Qty")?;
        let last = caret(app, "|3|")?;
        assert_eq!(
            first.left(),
            last.left(),
            "short and wide cells must share a divider"
        );
        assert_eq!(first.left(), caret(app, "|125")?.left());
        let cell = caret(app, "iii")?;
        assert_eq!(cell.left(), caret(app, "Wide West")?.left());
        let scale = handle.update(app, |_, w, _| w.scale_factor())?;
        let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
        let bg = preview[(0, 0)].0[0];
        let has_divider = |image: &image::RgbaImage| {
            (pixel(first.left())..pixel(first.left() + px(6.))).any(|x| {
                (pixel(first.top()) + 1..pixel(last.bottom()) - 1)
                    .all(|y| image[(x, y)].0[0].abs_diff(bg) > 10)
            })
        };
        assert!(has_divider(&preview), "missing grid divider");
        let boundary = caret(app, "|:---")?;
        let border_rows = (pixel(first.bottom() - px(3.))..pixel(boundary.bottom()))
            .filter(|&y| {
                (pixel(first.left() + px(8.))..pixel(first.left() + px(50.)))
                    .all(|x| preview[(x, y)].0[0].abs_diff(bg) > 20)
            })
            .count();
        assert_eq!(
            border_rows, scale as usize,
            "the delimiter should paint a single seam"
        );
        select(app, edit..offset("More supplies"))?;
        let selected = app.capture_screenshot(handle.into())?;
        assert!(!has_divider(&selected), "selection should reveal source");
        draw(app, edit)?;
        let raw = app.capture_screenshot(handle.into())?;
        assert_eq!(cell, caret(app, "iii")?);
        assert!(!has_divider(&raw), "caret should reveal source");
        if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir)?;
            preview.save(dir.join(format!("table-grid-{name}.png")))?;
            raw.save(dir.join(format!("table-source-{name}.png")))?;
        }
    }
    app.update(|cx| cx.set_global(theme::KODA_GLADE));
    assert!(!handle.update(app, |e, _, _| e.is_dirty())?);
    assert_eq!(draft(app)?.0, source);
    key(app, "x")?;
    key(app, "y")?;
    let (aligned, selection) = draft(app)?;
    assert!(aligned.contains("  | iiixy"), "{aligned:?}");
    assert_eq!(
        selection.start,
        aligned[..aligned.find("iiixy").unwrap()]
            .encode_utf16()
            .count()
            + 5
    );
    assert!(aligned.strip_prefix(intro).unwrap().starts_with("  | Item"));
    assert!(aligned.ends_with(outro));
    key(app, "cmd-z")?;
    assert_eq!(draft(app)?, (source.to_owned(), edit..edit));
    key(app, "cmd-shift-z")?;
    assert_eq!(draft(app)?.0, aligned);
    key(app, "cmd-z")?;
    draw(app, source.encode_utf16().count())?;
    key(app, "enter")?;
    let created = draft(app)?.0;
    assert!(
        created.starts_with(&format!("{source}\r\n|")),
        "{created:?}"
    );
    key(app, "a")?;
    key(app, "tab")?;
    key(app, "4")?;
    key(app, "shift-tab")?;
    key(app, "enter")?;
    key(app, "b")?;
    key(app, "cmd-enter")?;
    key(app, "z")?;
    let written = draft(app)?.0;
    let mut end = written.lines().rev();
    assert_eq!(end.next(), Some("z"));
    assert_eq!(end.next(), Some(""));
    assert!(end.next().unwrap().starts_with("| b"), "{written:?}");
    let first = end.next().unwrap();
    assert!(first.starts_with("| a") && first.contains("4"));
    assert_eq!(fs::read(&path)?, source.as_bytes());
    key(app, "cmd-s")?;
    assert_eq!(fs::read(&path)?, written.as_bytes());
    let wide = format!(
        "| Name | End |\n| --- | --- |\n| {} | target |",
        "W".repeat(70)
    );
    handle.update(app, |e, w, cx| {
        e.replace_text_in_range(Some(0..written.encode_utf16().count()), &wide, w, cx);
    })?;
    let text = draft(app)?.0;
    let target = text.find("target").unwrap();
    draw(app, target)?;
    handle.update(app, |e, w, cx| {
        let bounds = e
            .bounds_for_range(target..target, w.bounds(), w, cx)
            .unwrap();
        assert!(
            bounds.left() < px(460.),
            "wide tables must keep the active cell visible: {bounds:?}"
        );
        let index = e.character_index_for_point(bounds.center(), w, cx).unwrap();
        assert_eq!(index, target);
    })?;
    Ok(())
}
