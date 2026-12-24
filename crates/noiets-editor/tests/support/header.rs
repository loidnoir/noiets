use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, Result, point, px, size,
};
use noiets_core::Vault;
use noiets_editor::Editor;
use std::{env, fs, path::PathBuf, time::Duration};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    complete_tags(app)?;
    run_note(
        app,
        "---\r\nname: Ferry\r\n# preserve me\r\ntags: [harbor]\r\ncustom: '01'\r\n---\r\nCrossing log\r\nEnd",
        6,
    )?;
    run_note(app, "---\ntags: []\n---\nCrossing log\nEnd", 3)
}

fn complete_tags(app: &mut HeadlessAppContext) -> Result<()> {
    let dir = tempdir()?;
    let cache = tempdir()?;
    let source = &format!(
        "---\r\ntags: [perceptron, unreal_sdg, ] # keep\r\n---\r\n{}",
        "Body\r\n".repeat(32)
    );
    let path = dir.path().join("Header.md");
    fs::write(&path, source)?;
    fs::write(
        dir.path().join("Other.md"),
        "---\ntags: [datasets, database]\n---\n",
    )?;
    let mut vault = Vault::with_cache(dir.path(), cache.path())?;
    vault.open_note("Header.md")?;
    let handle = app.open_window(size(px(640.), px(360.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let draw = |app: &mut HeadlessAppContext| {
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    let key = |app: &mut HeadlessAppContext, key| {
        app.update_window(handle.into(), |_, w, cx| {
            assert!(w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
            w.draw(cx).clear(cx);
        })
    };
    let input = |app: &mut HeadlessAppContext, text: &str| {
        handle.update(app, |e, w, cx| e.replace_text_in_range(None, text, w, cx))
    };
    let check = |app: &mut HeadlessAppContext, tag: &str| {
        handle.update(app, |e, _, _| {
            assert_eq!(
                e.vault().text().unwrap(),
                source.replace(']', &format!("{tag}]"))
            );
        })
    };
    let start = source.find(']').unwrap();
    handle.update(app, |e, w, cx| {
        e.set_selected_text_range(start..start, w, cx)
    })?;
    draw(app)?;
    app.advance_clock(Duration::from_millis(250));
    input(app, "data")?;
    draw(app)?;
    check(app, "data")?;
    if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
        fs::create_dir_all(&dir)?;
        app.capture_screenshot(handle.into())?
            .save(dir.join("header-tag-suggestions.png"))?;
    }
    key(app, "down")?;
    key(app, "tab")?;
    check(app, "datasets")?;
    key(app, "cmd-z")?;
    check(app, "data")?;
    input(app, "s")?;
    draw(app)?;
    key(app, "escape")?;
    input(app, "ource")?;
    check(app, "datasource")?;
    handle.update(app, |e, w, cx| {
        e.set_vim(true, cx);
        e.set_selected_text_range(start..start, w, cx);
    })?;
    draw(app)?;
    key(app, "i")?;
    handle.update(app, |e, w, cx| {
        e.set_selected_text_range(start..start + 10, w, cx)
    })?;
    input(app, "datase")?;
    check(app, "datase")?;
    draw(app)?;
    key(app, "enter")?;
    check(app, "datasets")?;
    key(app, "cmd-z")?;
    check(app, "datase")?;
    input(app, "t")?;
    draw(app)?;
    let pos = handle.update(app, |e, w, cx| {
        let at = start + 7;
        let caret = e.bounds_for_range(at..at, w.bounds(), w, cx).unwrap();
        point(caret.left() + px(16.), caret.bottom() + px(18.))
    })?;
    app.update_window(handle.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    check(app, "datasets")?;
    handle.update(app, |e, w, cx| {
        e.set_selected_text_range(start..start + 8, w, cx);
        e.replace_and_mark_text_in_range(None, "data", Some(0..4), w, cx);
        e.unmark_text(w, cx);
        assert_eq!(
            e.selected_text_range(false, w, cx).unwrap().range,
            start..start + 4
        );
    })?;
    draw(app)?;
    key(app, "up")?;
    handle.update(app, |e, w, cx| {
        assert!(e.selected_text_range(false, w, cx).unwrap().range.end < start);
    })?;
    check(app, "data")?;
    handle.update(app, |e, w, cx| {
        e.set_selected_text_range(start + 4..start + 4, w, cx)
    })?;
    input(app, "s")?;
    draw(app)?;
    app.update_window(handle.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::Scroll(gpui::ScrollEvent {
                position: point(px(80.), px(250.)),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-280.))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    draw(app)?;
    key(app, "tab")?;
    check(app, "datas\t")?;
    assert_eq!(&fs::read_to_string(&path)?, source);
    app.update_window(handle.into(), |_, w, _| w.remove_window())
}

fn run_note(app: &mut HeadlessAppContext, source: &str, header_rows: usize) -> Result<()> {
    let start = source.find("Crossing").unwrap();
    let dir = tempdir()?;
    let path = dir.path().join("Header.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(460.), px(410.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let draw = |app: &mut HeadlessAppContext, ms| -> Result<_> {
        app.advance_clock(Duration::from_millis(ms));
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        handle.update(app, |e, w, cx| {
            e.bounds_for_range(start..start, w.bounds(), w, cx).unwrap()
        })
    };
    let key = |app: &mut HeadlessAppContext, key| {
        app.update_window(handle.into(), |_, w, cx| {
            assert!(w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        })
    };
    let selection = |app: &mut HeadlessAppContext| {
        handle.update(app, |e, w, cx| {
            e.selected_text_range(false, w, cx).unwrap().range
        })
    };
    let select = |app: &mut HeadlessAppContext, range| {
        handle.update(app, |e, w, cx| e.set_selected_text_range(range, w, cx))
    };
    let capture = |app: &mut HeadlessAppContext, name: &str| -> Result<()> {
        if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir)?;
            app.capture_screenshot(handle.into())?
                .save(dir.join(name))?;
        }
        Ok(())
    };
    let folded = draw(app, 250)?;
    let scale = handle.update(app, |_, w, _| w.scale_factor())?;
    let image = app.capture_screenshot(handle.into())?;
    let background = image[(0, 0)].0[0];
    let label = folded.top() - px(6.) - folded.size.height;
    let device = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
    let ink: Vec<(i32, u8)> = (0..image.width())
        .filter_map(|x| {
            let strongest = (device(label)..device(label + folded.size.height))
                .map(|y| image[(x, y)].0[0])
                .max_by_key(|value| value.abs_diff(background))?;
            (strongest.abs_diff(background) > 20).then(|| {
                let offset = (x as f32 / scale - f32::from(folded.left())).floor() as i32;
                (offset, strongest)
            })
        })
        .collect();
    let strongest = |columns: std::ops::Range<i32>| {
        ink.iter()
            .filter(|(x, _)| columns.contains(x))
            .map(|&(_, value)| value)
            .max_by_key(|value| value.abs_diff(background))
    };
    let icon = strongest(0..12);
    let text = strongest(18..110);
    assert!(icon.is_some(), "the folded header must start with its icon");
    assert!(
        strongest(12..17).is_none(),
        "the icon must stand apart from the label"
    );
    assert!(
        text.is_some() && ink.iter().all(|&(x, _)| x < 110),
        "the folded label must be the short Header... text"
    );
    assert!(
        icon.unwrap().abs_diff(text.unwrap()) <= 24,
        "the icon must share the label's ink"
    );
    if header_rows == 6 {
        capture(app, "header-closed.png")?;
    }
    key(app, "up")?;
    assert!(
        selection(app)?.start < start,
        "Up from the first body line must enter the YAML"
    );
    let enter = draw(app, 0)?;
    let mid = draw(app, 75)?;
    let raw = draw(app, 300)?;
    let closing = handle.update(app, |e, w, cx| {
        let byte = start - 3;
        e.bounds_for_range(byte..byte, w.bounds(), w, cx).unwrap()
    })?;
    assert_eq!(raw.top() - closing.bottom(), px(6.));
    assert_eq!(enter.top(), folded.top());
    assert!(
        folded.top() < mid.top() && mid.top() < raw.top(),
        "opening should animate body position, {folded:?} -> {mid:?} -> {raw:?}"
    );
    assert_eq!(
        raw.top() - folded.top(),
        folded.size.height * (header_rows - 1) as f32,
        "the folded label must occupy exactly one row"
    );
    if header_rows == 6 {
        capture(app, "header-open.png")?;
    }
    select(app, start..start)?;
    draw(app, 0)?;
    let mid = draw(app, 75)?;
    assert!(folded.top() < mid.top() && mid.top() < raw.top());
    assert_eq!(draw(app, 300)?, folded);
    handle.update(app, |e, _, cx| e.set_vim(true, cx))?;
    draw(app, 0)?;
    key(app, "k")?;
    let delimiter = source.rfind("---").unwrap();
    assert_eq!(selection(app)?, delimiter..delimiter);
    draw(app, 0)?;
    draw(app, 60)?;
    key(app, "k")?;
    assert_eq!(draw(app, 300)?, raw);
    let field = source
        .find(if header_rows == 6 { "custom:" } else { "tags:" })
        .unwrap();
    assert_eq!(selection(app)?, field..field);
    key(app, "l")?;
    assert_eq!(selection(app)?, field + 1..field + 1);
    key(app, "h")?;
    assert_eq!(selection(app)?, field..field);
    key(app, "j")?;
    assert_eq!(selection(app)?, delimiter..delimiter);
    assert_eq!(draw(app, 300)?, raw);
    for k in [":", "2", "enter"] {
        key(app, k)?;
    }
    let first_field = source.find('\n').unwrap() + 1;
    assert_eq!(selection(app)?, first_field..first_field);
    for _ in 1..header_rows {
        key(app, "j")?;
    }
    assert_eq!(selection(app)?, start..start);
    draw(app, 0)?;
    assert_eq!(draw(app, 300)?, folded);
    handle.update(app, |e, _, cx| {
        assert_eq!(e.vault().text().unwrap(), source);
        assert!(!e.is_dirty());
        e.set_vim(false, cx);
    })?;
    draw(app, 0)?;
    let pos = point(
        folded.left() + px(30.),
        folded.center().y - folded.size.height,
    );
    app.update_window(handle.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: pos,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: pos,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    assert!(
        selection(app)?.start < start,
        "clicking the folded Header... row must enter the real header"
    );
    draw(app, 0)?;
    assert_eq!(draw(app, 300)?.top(), raw.top());
    let value = source
        .find(if header_rows == 6 { "Ferry" } else { "tags:" })
        .unwrap();
    select(app, value..value + 5)?;
    handle.update(app, |e, w, cx| e.replace_text_in_range(None, "Boat", w, cx))?;
    key(app, "cmd-z")?;
    handle.update(app, |e, w, cx| {
        assert_eq!(
            e.text_for_range(0..source.len(), &mut None, w, cx).unwrap(),
            source
        );
        assert!(!e.is_dirty());
    })?;
    assert_eq!(fs::read(&path)?, source.as_bytes());
    Ok(())
}
