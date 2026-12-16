use std::{env, fs, path::PathBuf};

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, Result, point, px, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = concat!(
        "# The quadratic formula\r\n\r\n",
        "For $ax^2 + bx + c = 0$ with $a \\ne 0$, the roots are\r\n",
        "$$\r\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\r\n$$\r\n",
        "The discriminant is $\\Delta = b^2 - 4ac$.\r\n\r\n",
        "$$\\int_0^1 t^2\\,dt = \\frac{1}{3}$$\r\n",
        "Literal: `$a^2$`. Prices: $5 and $10.\r\n",
        "Unfinished: $\\frac{1}{$."
    );
    let dir = tempdir()?;
    let path = dir.path().join("Equations.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(520.), px(410.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let draw = |app: &mut HeadlessAppContext, range| -> Result<()> {
        handle.update(app, |e, w, cx| e.set_selected_text_range(range, w, cx))?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    let bounds = |app: &mut HeadlessAppContext, range| {
        handle.update(app, |e, w, cx| {
            e.bounds_for_range(range, w.bounds(), w, cx).unwrap()
        })
    };
    let inline = source.find("$ax").unwrap()..source.find(" with").unwrap();
    let block = source.find("$$").unwrap()..source.find("\r\nThe discriminant").unwrap();
    let fraction = source.find("-b").unwrap() + 1;
    let after = source.find(" with").unwrap() + 3;
    let last = source.rfind("$\\frac").unwrap();
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        draw(app, 0..0)?;
        let preview = app.capture_screenshot(handle.into())?;
        let equation = bounds(app, block.clone())?;
        let small = bounds(app, inline.clone())?;
        assert!(
            equation.size.height > px(35.),
            "display fraction needs its own row: {equation:?}"
        );
        assert!(
            (equation.center().x - px(260.)).abs() < px(3.),
            "{equation:?}"
        );
        let scale = handle.update(app, |_, w, _| w.scale_factor())?;
        let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
        let bg = preview[(0, 0)].0[0];
        let ink = |x, y| preview[(x, y)].0[0].abs_diff(bg) > 40;
        let mid = pixel(equation.center().x + px(12.));
        let span = pixel(px(36.));
        assert!(
            (pixel(equation.top())..pixel(equation.bottom()))
                .any(|y| { (mid - span..mid + span).all(|x| ink(x, y)) }),
            "missing fraction bar"
        );
        assert!(
            (pixel(small.top())..pixel(small.bottom()))
                .any(|y| { (pixel(small.left())..pixel(small.right())).any(|x| ink(x, y)) }),
            "missing inline ink"
        );
        for (range, rect) in [(inline.clone(), small), (block.clone(), equation)] {
            handle.update(app, |e, w, cx| {
                for x in [rect.left() + px(3.), rect.right() - px(3.)] {
                    let hit = e
                        .character_index_for_point(point(x, rect.center().y), w, cx)
                        .unwrap();
                    assert!(
                        (range.start..=range.end).contains(&hit),
                        "{hit} outside {range:?}"
                    );
                }
            })?;
        }
        let tail = bounds(app, after..after)?;
        assert_eq!(
            handle.update(app, |e, w, cx| e.character_index_for_point(
                tail.center(),
                w,
                cx
            ))?,
            Some(after)
        );
        let bad = bounds(app, last..source.len())?;
        draw(app, last + 2..last + 2)?;
        assert_eq!(bounds(app, last..source.len())?, bad);
        draw(app, inline.clone())?;
        let raw_inline = bounds(app, inline.clone())?;
        assert!(
            raw_inline.size.width > small.size.width + px(5.),
            "{raw_inline:?} vs {small:?}"
        );
        draw(app, fraction..fraction)?;
        let raw = app.capture_screenshot(handle.into())?;
        let closing = bounds(app, block.end..block.end)?;
        assert!(closing.top() >= equation.top() + px(42.));
        if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir)?;
            preview.save(dir.join(format!("math-{name}.png")))?;
            raw.save(dir.join(format!("math-source-{name}.png")))?;
        }
    }
    let press = |app: &mut HeadlessAppContext, key| {
        app.update_window(handle.into(), |_, w, cx| {
            assert!(w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx))
        })
    };
    let draft = |app: &mut HeadlessAppContext| {
        handle.update(app, |e, w, cx| {
            e.text_for_range(0..4096, &mut None, w, cx).unwrap()
        })
    };
    assert!(!handle.update(app, |e, _, _| e.is_dirty())?);
    assert_eq!(draft(app)?, source);
    press(app, "z")?;
    let changed = source.replacen("-b", "-zb", 1);
    assert_eq!(draft(app)?, changed);
    press(app, "cmd-z")?;
    assert_eq!(draft(app)?, source);
    press(app, "cmd-shift-z")?;
    draw(app, 0..0)?;
    assert_eq!(fs::read(&path)?, source.as_bytes());
    press(app, "cmd-s")?;
    assert_eq!(fs::read(&path)?, changed.as_bytes());

    let wrapped = format!(
        "Start\n🧮 {} $\\frac{{1}}{{2}}$ after.\n  $$\nx^2\n$$  ",
        "wide ".repeat(13)
    );
    handle.update(app, |e, w, cx| {
        e.replace_text_in_range(Some(0..changed.len()), &wrapped, w, cx);
    })?;
    draw(app, 0..0)?;
    let start = wrapped[..wrapped.find('$').unwrap()].encode_utf16().count();
    let end = start + r"$\frac{1}{2}$".len();
    let slot = bounds(app, start..end)?;
    assert!(slot.top() > bounds(app, 6..6)?.top());
    assert!(
        slot.size.width > px(6.) && slot.size.width < px(32.),
        "{slot:?}"
    );
    assert!(slot.right() < px(500.));
    let position = slot.center();
    app.update_window(handle.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.draw(cx).clear(cx);
    })?;
    assert!(bounds(app, start..end)?.size.width > px(60.));
    let eof = wrapped.encode_utf16().count();
    draw(app, eof..eof)?;
    assert!(bounds(app, eof..eof)?.left() < px(70.));
    draw(app, 0..0)?;
    handle.update(app, |e, w, cx| e.set_selected_text_range(eof..eof, w, cx))?;
    press(app, "cmd-backspace")?;
    assert_eq!(
        draft(app)?,
        wrapped.strip_suffix("$$  ").unwrap(),
        "deleting the closing line must not delete an entire folded equation"
    );
    let mixed =
        "Start\nUse `minimum_initial_illumination_limit_123456789` to get $x$\nאבג $x$ דהו\n";
    handle.update(app, |e, w, cx| {
        e.replace_text_in_range(Some(0..4096), mixed, w, cx);
    })?;
    draw(app, 0..0)?;
    let x = mixed.find('$').unwrap();
    let rect = bounds(app, x..x + 3)?;
    assert!(
        rect.right() <= px(498.),
        "math must wrap after wide code: {rect:?}"
    );
    let rtl = mixed.rfind('$').unwrap() - 2;
    let inactive = app.capture_screenshot(handle.into())?;
    let line = bounds(app, rtl..rtl)?;
    draw(app, rtl + 1..rtl + 1)?;
    let editing = app.capture_screenshot(handle.into())?;
    let scale = handle.update(app, |_, w, _| w.scale_factor())?;
    let first = (f32::from(line.top()) * scale) as u32;
    let last = (f32::from(line.bottom()) * scale) as u32;
    let changes = (first..last)
        .map(|y| {
            (0..inactive.width())
                .filter(|&x| inactive[(x, y)] != editing[(x, y)])
                .count()
        })
        .sum::<usize>();
    assert!(
        changes < 220,
        "bidi text with non-monotonic glyphs must stay readable: {changes}"
    );
    let mark = mixed.encode_utf16().count();
    handle.update(app, |e, w, cx| {
        e.set_selected_text_range(mark..mark, w, cx);
        e.replace_and_mark_text_in_range(None, "$x$ ", None, w, cx);
        w.refresh();
    })?;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    let dollar = bounds(app, mark..mark + 1)?;
    let value = bounds(app, mark + 1..mark + 2)?;
    assert!(
        dollar.size.width > px(4.) && value.size.width > px(4.),
        "marked math must remain editable: {dollar:?} {value:?}"
    );
    app.update(|cx| cx.set_global(theme::KODA_GLADE));
    Ok(())
}
