use std::{cell::RefCell, env, fs, path::PathBuf, rc::Rc};

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Result, px, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

use super::macos::near_color;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = concat!(
        "**0:54 · Inez:** The water gets the last word, but it takes its time.\r\n\r\n",
        "Inez chose [the listening route](<../../../../Listening Route.md>), not [the pier](https://example.org/pier).\r\n",
        "Inez chose the listening route, not the pier.\r\n\r\n",
        "From 京都 🎧: [a long label that continues across several words and wraps around onto another row in the note](<another note.md>) after.\r\n\r\n",
        "> See [the bell](bell.md) and $x^2$.\r\n\r\n",
        "`[literal](url)`\r\n",
        "A [mixed](note.md) line with עברית across a long phrase which spans multiple rows to stress bidirectional wrapping.\r\n\r\n",
        "|A wide column for the note|[Other](title.md)|\r\n|---|---|\r\n|[Go](note.md)|ok|\r\n"
    );
    let dir = tempdir()?;
    let path = dir.path().join("At the Net Rack.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let handle = app.open_window(size(px(520.), px(500.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        cx.subscribe(&editor, move |_, link: &noiets_editor::LinkClicked, _| {
            received.borrow_mut().push(link.0.clone());
        })
        .detach();
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let index = |needle: &str| {
        source[..source.find(needle).unwrap()]
            .encode_utf16()
            .count()
    };
    let draw = |app: &mut HeadlessAppContext, byte| -> Result<()> {
        handle.update(app, |e, w, cx| e.set_selected_text_range(byte..byte, w, cx))?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    let caret = |app: &mut HeadlessAppContext, byte| {
        handle.update(app, |e, w, cx| {
            e.bounds_for_range(byte..byte, w.bounds(), w, cx).unwrap()
        })
    };
    let start = index("[the listening");
    let end = index("), not") + 1;
    let label = index("listening");
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        draw(app, 0)?;
        let preview = app.capture_screenshot(handle.into())?;
        let left = caret(app, start)?;
        let right = caret(app, end)?;
        assert_eq!(
            left,
            caret(app, start + 1)?,
            "opening bracket still visible"
        );
        assert_eq!(right, caret(app, index("](<.."))?);
        assert!((right.left() - caret(app, index(", not the pier"))?.left()).abs() < px(2.));
        let scale = handle.update(app, |_, w, _| w.scale_factor())?;
        let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
        let underlined = |image: &image::RgbaImage,
                          a: gpui::Bounds<gpui::Pixels>,
                          b: gpui::Bounds<gpui::Pixels>| {
            let span = pixel(a.left())..pixel(b.left());
            let width = span.end - span.start;
            (pixel(a.center().y)..pixel(a.bottom())).any(|y| {
                let accent = span
                    .clone()
                    .filter(|&x| near_color(image[(x, y)].0, palette.heading))
                    .count() as u32;
                accent * 4 > width * 3
            })
        };
        assert!(
            underlined(&preview, left, right),
            "missing primary underline"
        );
        assert!(caret(app, index("another row"))?.top() > caret(app, index("a long"))?.top());
        let mixed = index("[mixed");
        assert_ne!(
            caret(app, mixed)?,
            caret(app, mixed + 1)?,
            "unordered wrapped glyphs should stay in source"
        );
        let after = index("after.") + 2;
        let point = caret(app, after)?.center();
        assert_eq!(
            handle.update(app, |e, w, cx| e.character_index_for_point(point, w, cx))?,
            Some(after)
        );
        draw(app, label)?;
        let raw = app.capture_screenshot(handle.into())?;
        assert!(caret(app, end)?.left() > right.left() + px(100.));
        assert!(!underlined(
            &raw,
            caret(app, start + 1)?,
            caret(app, index("](<.."))?
        ));
        assert_eq!(
            caret(app, index("[the pier"))?,
            caret(app, index("[the pier") + 1)?
        );
        if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir)?;
            preview.save(dir.join(format!("links-{name}.png")))?;
            raw.save(dir.join(format!("links-source-{name}.png")))?;
        }
    }
    let dispatch = |app: &mut HeadlessAppContext, position, alt, drag, first_mouse| -> Result<()> {
        let modifiers = Modifiers {
            alt,
            ..Default::default()
        };
        app.update_window(handle.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers,
                    click_count: 1,
                    first_mouse,
                }),
                cx,
            );
            if drag {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: position + gpui::point(px(24.), px(0.)),
                        pressed_button: Some(MouseButton::Left),
                        modifiers,
                    }),
                    cx,
                );
            }
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers,
                    click_count: 1,
                }),
                cx,
            );
        })
    };
    let click = |app: &mut HeadlessAppContext, byte, alt, drag| {
        let position = caret(app, byte)?.center();
        dispatch(app, position, alt, drag, false)
    };
    click(app, label, false, false)?;
    assert!(events.borrow().is_empty(), "editing link followed");
    draw(app, 0)?;
    click(app, label, false, false)?;
    click(app, index("pier]"), false, false)?;
    click(app, index("another row"), false, false)?;
    click(app, index("bell]"), false, false)?;
    assert_eq!(
        *events.borrow(),
        [
            "../../../../Listening Route.md",
            "https://example.org/pier",
            "another note.md",
            "bell.md"
        ]
    );
    events.borrow_mut().clear();
    let label_point = caret(app, label)?.center();
    dispatch(app, label_point, false, false, true)?;
    assert!(
        events.borrow().is_empty(),
        "window activation followed a link"
    );
    draw(app, 0)?;
    let header = caret(app, index("ther]"))?;
    let lower = gpui::point(header.center().x, caret(app, index("Go]"))?.top() - px(4.));
    dispatch(app, lower, false, false, false)?;
    click(app, index("Go]"), false, false)?;
    assert_eq!(*events.borrow(), ["title.md", "note.md"]);
    events.borrow_mut().clear();
    let padding = caret(app, index("Go]"))?.center() + gpui::point(px(80.), px(0.));
    dispatch(app, padding, false, false, false)?;
    assert!(events.borrow().is_empty(), "table padding followed a link");
    draw(app, 0)?;
    click(app, label, false, true)?;
    let selection = handle.update(app, |e, w, cx| e.selected_text_range(false, w, cx).unwrap())?;
    assert!(!selection.range.is_empty());
    draw(app, 0)?;
    click(app, label, true, false)?;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    assert_ne!(caret(app, start)?, caret(app, start + 1)?);
    assert!(events.borrow().is_empty());
    assert!(!handle.update(app, |editor, _, _| editor.is_dirty())?);
    assert_eq!(fs::read(&path)?, source.as_bytes());
    Ok(())
}
