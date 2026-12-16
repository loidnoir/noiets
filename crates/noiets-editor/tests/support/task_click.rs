use std::{fs, ops::Range, time::Duration};

use gpui::{
    AppContext, Bounds, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    Result, ScrollDelta, ScrollEvent, point, px, size,
};
use noiets_core::Vault;
use noiets_editor::Editor;
use tempfile::tempdir;

const SOURCE: &str = "Before 🧭\r\n\r\n- [x] Parent\r\n\r\n  123456789. [X]   Nested child\r\n               continuation\r\n\r\n```text\r\n- [ ] fenced\r\n```\r\n\r\n\\- [ ] literal\r\n\r\nKeep this caret.\r\n";

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = root.path().join("Tasks.md");
    let padding = "A line to scroll past.\r\n\r\n".repeat(25);
    let source = format!("{SOURCE}\r\n{padding}- [\t] Tab task\r\n\r\n{padding}");
    fs::write(&path, &source)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("Tasks.md")?;
    let handle = app.open_window(size(px(840.), px(620.)), |window, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        window.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, window, _| window.activate_window())?;
    app.run_until_parked();

    let utf16 = |byte| source[..byte].encode_utf16().count();
    let position = |text: &str| utf16(source.find(text).unwrap());
    let nested = position("  123456789.");
    let bracket = position("[X]");
    let label = position("Nested child");
    let selection_end = position(" this caret");
    let source_range = 0..source.encode_utf16().count();
    let draw = |app: &mut HeadlessAppContext| {
        app.advance_clock(Duration::from_millis(250));
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
    };
    let caret = |app: &mut HeadlessAppContext, i: usize| {
        handle.update(app, |editor, window, cx| {
            editor
                .bounds_for_range(i..i, window.bounds(), window, cx)
                .unwrap()
        })
    };
    let key = |app: &mut HeadlessAppContext, key| {
        app.update_window(handle.into(), |_, window, cx| {
            assert!(window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        })
    };
    let select = |app: &mut HeadlessAppContext, range: Range<usize>| {
        handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(range, window, cx);
        })
    };
    let selection = |app: &mut HeadlessAppContext| {
        handle.update(app, |editor, window, cx| {
            let selected = editor.selected_text_range(false, window, cx).unwrap();
            (selected.range, selected.reversed)
        })
    };
    let text = |app: &mut HeadlessAppContext| {
        handle.update(app, |editor, window, cx| {
            editor
                .text_for_range(source_range.clone(), &mut None, window, cx)
                .unwrap()
        })
    };
    let marker_ink = |app: &mut HeadlessAppContext, start, end| -> Result<Bounds<Pixels>> {
        let start = caret(app, start)?;
        let end = caret(app, end)?;
        let scale = handle.update(app, |_, window, _| window.scale_factor())?;
        let image = app.capture_screenshot(handle.into())?;
        let pixel = |v| (f32::from(v) * scale).round() as u32;
        let mut min = point(u32::MAX, u32::MAX);
        let mut max = point(0, 0);
        for y in pixel(start.top())..pixel(start.bottom()) {
            for x in pixel(start.left())..pixel(end.left()) {
                if image[(x, y)] != image[(0, 0)] {
                    min = point(min.x.min(x), min.y.min(y));
                    max = point(max.x.max(x), max.y.max(y));
                }
            }
        }
        assert!(
            min.x < max.x && min.y < max.y,
            "nested preview glyph is missing"
        );
        let unscale = |p: Point<u32>| point(px(p.x as f32 / scale), px(p.y as f32 / scale));
        Ok(Bounds::from_corners(unscale(min), unscale(max)))
    };
    let down = |position, shift| {
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            click_count: 1,
            first_mouse: false,
        })
    };
    let up = |position, shift| {
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            click_count: 1,
        })
    };
    let drag = |position| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        })
    };
    let dispatch = |app: &mut HeadlessAppContext, event| {
        app.update_window(handle.into(), |_, window, cx| {
            window.dispatch_event(event, cx)
        })
    };
    let dispatch_click = |window: &mut gpui::Window, cx: &mut gpui::App, position, shift| {
        window.dispatch_event(down(position, shift), cx);
        window.dispatch_event(up(position, shift), cx);
    };
    let click = |app: &mut HeadlessAppContext, position, shift| {
        app.update_window(handle.into(), |_, window, cx| {
            dispatch_click(window, cx, position, shift)
        })
    };

    select(app, selection_end..selection_end)?;
    key(app, "shift-left")?;
    let directed = (selection_end - 1..selection_end, true);
    assert_eq!(selection(app)?, directed);
    draw(app)?;
    let check = marker_ink(app, nested, bracket + 3)?.center();
    dispatch(app, down(check, false))?;
    assert_eq!(text(app)?, source, "pressing the glyph must not edit");
    dispatch(app, drag(point(check.x, px(-10.))))?;
    dispatch(app, drag(check))?;
    dispatch(app, up(check, false))?;
    assert_eq!(
        text(app)?,
        source,
        "dragging away must cancel even after returning"
    );
    assert_eq!(selection(app)?, directed);
    dispatch(app, down(check, false))?;
    dispatch(app, up(point(check.x, px(-10.)), false))?;
    assert_eq!(text(app)?, source, "releasing outside must cancel");

    app.update_window(handle.into(), |_, window, cx| {
        dispatch_click(window, cx, check, false);
        dispatch_click(window, cx, check, false);
    })?;
    let open = source.replace("[X]", "[ ]");
    assert_eq!(
        text(app)?,
        open,
        "the nested check must reopen once, with no second edit from old geometry"
    );
    assert_eq!(selection(app)?, directed);
    assert!(handle.update(app, |editor, _, _| editor.is_dirty())?);
    assert_eq!(fs::read(&path)?, source.as_bytes());

    key(app, "cmd-z")?;
    assert_eq!(text(app)?, source);
    assert_eq!(selection(app)?, directed);
    assert!(!handle.update(app, |editor, _, _| editor.is_dirty())?);
    key(app, "cmd-shift-z")?;
    assert_eq!(text(app)?, open);
    assert_eq!(selection(app)?, directed);

    draw(app)?;
    let ring = marker_ink(app, nested, bracket + 3)?;
    click(app, ring.center(), false)?;
    let checked = source.replace("[X]", "[x]");
    assert_eq!(text(app)?, checked, "the empty ring's interior must toggle");
    assert_eq!(selection(app)?, directed);
    draw(app)?;
    let check = marker_ink(app, nested, bracket + 3)?;
    let near = point(check.right() + px(6.), check.center().y);
    for (position, shift, what) in [
        (check.center(), true, "shift-click"),
        (near, false, "outside the glyph"),
        (caret(app, label + 2)?.center(), false, "label"),
        (
            point(
                check.center().x,
                caret(app, position("continuation"))?.center().y,
            ),
            false,
            "continuation",
        ),
        (
            caret(app, position("[ ] fenced"))?.center(),
            false,
            "fenced",
        ),
        (
            caret(app, position("[ ] literal"))?.center(),
            false,
            "literal",
        ),
    ] {
        select(app, selection_end..selection_end)?;
        draw(app)?;
        click(app, position, shift)?;
        assert_eq!(text(app)?, checked, "{what} must not toggle");
        assert_ne!(
            selection(app)?,
            (selection_end..selection_end, false),
            "{what} must still place or extend the caret"
        );
    }
    select(app, selection_end..selection_end)?;
    draw(app)?;
    select(app, label..label)?;
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    click(app, check.center(), false)?;
    assert_eq!(
        text(app)?,
        checked.replace(". [x]", ". [ ]"),
        "the icon is still visible while the label slides"
    );
    key(app, "cmd-z")?;
    assert_eq!(text(app)?, checked);
    select(app, selection_end..selection_end)?;
    draw(app)?;
    let label_point = caret(app, label + 1)?.center();
    let label_end = point(label_point.x + px(35.), label_point.y);
    dispatch(app, down(label_point, false))?;
    dispatch(app, drag(label_end))?;
    dispatch(app, up(label_end, false))?;
    assert!(
        !selection(app)?.0.is_empty(),
        "label dragging must still select text"
    );
    assert_eq!(text(app)?, checked);

    select(app, selection_end..selection_end)?;
    draw(app)?;
    let preview_check = marker_ink(app, nested, bracket + 3)?.center();
    dispatch(app, down(preview_check, false))?;
    let composition_start = position("Keep this caret");
    handle.update(app, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(
            Some(composition_start..composition_start + 4),
            "Keep",
            Some(4..4),
            window,
            cx,
        );
        assert!(editor.marked_text_range(window, cx).is_some());
    })?;
    draw(app)?;
    dispatch(app, up(preview_check, false))?;
    assert!(handle.update(app, |editor, window, cx| {
        editor.marked_text_range(window, cx).is_some()
    })?);
    assert_eq!(
        text(app)?,
        checked,
        "marked text at release must cancel an armed click"
    );
    let marked_check = marker_ink(app, nested, bracket + 3)?.center();
    click(app, marked_check, false)?;
    assert_eq!(text(app)?, checked, "marked text must block checkbox edits");

    select(app, label..label)?;
    draw(app)?;
    let raw = caret(app, bracket + 2)?.center();
    click(app, raw, false)?;
    assert_eq!(text(app)?, checked, "raw brackets must not toggle");
    assert_ne!(selection(app)?, (label..label, false));

    select(app, selection_end..selection_end)?;
    key(app, "shift-left")?;
    draw(app)?;
    let tab = position("- [\t] Tab task");
    let tab_top = caret(app, tab)?.top();
    let wheel = |delta| {
        PlatformInput::Scroll(ScrollEvent {
            position: point(px(150.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), delta)),
            ..Default::default()
        })
    };
    app.update_window(handle.into(), |_, window, cx| {
        window.dispatch_event(wheel(px(150.) - tab_top), cx);
        dispatch_click(window, cx, check.center(), false);
    })?;
    assert_eq!(text(app)?, checked, "stale scroll geometry must not toggle");
    assert_eq!(
        selection(app)?,
        directed,
        "stale scroll geometry must not place the caret"
    );
    draw(app)?;
    let scrolled = caret(app, tab)?.top();
    assert!(tab_top > px(620.) && scrolled > px(0.) && scrolled < px(300.));
    assert!(
        caret(app, selection_end)?.bottom() < px(0.),
        "caret must be offscreen"
    );
    let tab_ring = marker_ink(app, tab, tab + 5)?.center();
    dispatch(app, down(tab_ring, false))?;
    dispatch(app, wheel(px(-25.)))?;
    draw(app)?;
    let tab_ring = marker_ink(app, tab, tab + 5)?.center();
    dispatch(app, up(tab_ring, false))?;
    assert_eq!(
        text(app)?,
        checked,
        "scrolling after pressing must cancel the click"
    );
    let scrolled = caret(app, tab)?.top();
    click(app, tab_ring, false)?;
    let tab_checked = checked.replace("[\t]", "[x]");
    assert_eq!(text(app)?, tab_checked);
    assert_eq!(selection(app)?, directed);
    draw(app)?;
    draw(app)?;
    assert_eq!(
        caret(app, tab)?.top(),
        scrolled,
        "toggle must not scroll to the old caret"
    );
    key(app, "cmd-z")?;
    assert_eq!(
        text(app)?,
        checked,
        "undo must restore the original tab byte"
    );

    assert_eq!(fs::read(&path)?, source.as_bytes());
    key(app, "cmd-s")?;
    assert_eq!(fs::read(&path)?, checked.as_bytes());
    app.update_window(handle.into(), |_, window, _| window.remove_window())?;
    Ok(())
}
