use std::{env, fs, path::PathBuf, time::Duration};

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Result, point, px, size,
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
    let frame = |app: &mut HeadlessAppContext, ms| {
        app.advance_clock(Duration::from_millis(ms));
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    let select = |app: &mut HeadlessAppContext, range| -> Result<()> {
        handle.update(app, |e, w, cx| e.set_selected_text_range(range, w, cx))?;
        frame(app, 0)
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
    let header_x = |app: &mut HeadlessAppContext| -> Result<_> {
        Ok([
            caret(app, "Item")?.left(),
            caret(app, "Qty")?.left(),
            caret(app, "Pier")?.left(),
        ])
    };
    let edit = offset("iii") + 3;
    let capture_dir = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from);
    if let Some(dir) = &capture_dir {
        fs::create_dir_all(dir)?;
    }
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        draw(app, edit)?;
        frame(app, 250)?;
        let raw = app.capture_screenshot(handle.into())?;
        let raw_center = caret(app, "Item")?.center().y;
        let raw_x = header_x(app)?;
        let first_body = caret(app, "Wide West")?;
        let last_body = caret(app, "iii")?;
        let after = caret(app, "More supplies")?;
        let table_top = first_body.top() - px(46.);
        let separator_top = table_top + px(30.);
        assert_eq!(raw_center, table_top + px(15.));
        assert_eq!(first_body.size.height, px(30.));
        assert_eq!(last_body.size.height, px(30.));

        draw(app, 0)?;
        frame(app, 75)?;
        let opening = caret(app, "Item")?.center().y;
        let seam = table_top + (opening - table_top) * 2.;
        handle.update(app, |e, w, cx| {
            let point = point(raw_x[1], seam - px(0.5));
            assert_eq!(
                e.character_index_for_point(point, w, cx),
                Some(offset("Qty"))
            );
            let point = point.scale(w.scale_factor());
            assert!(
                w.painted_quads().iter().any(|quad| {
                    quad.bounds.contains(&point)
                        && quad.bounds.size.height == px(1.).scale(w.scale_factor())
                        && quad.bounds.size.width > px(100.).scale(w.scale_factor())
                }),
                "the animated divider should follow the centered header"
            );
        })?;
        assert_eq!(caret(app, "Wide West")?, first_body);
        assert_eq!(caret(app, "More supplies")?, after);
        if let Some(dir) = &capture_dir {
            app.capture_screenshot(handle.into())?
                .save(dir.join(format!("table-opening-{name}.png")))?;
        }
        frame(app, 250)?;
        let preview = app.capture_screenshot(handle.into())?;
        let preview_center = caret(app, "Item")?.center().y;
        assert_eq!(header_x(app)?, raw_x, "header alignment changed");
        assert_eq!(caret(app, "Wide West")?, first_body);
        assert_eq!(caret(app, "iii")?, last_body);
        assert_eq!(caret(app, "More supplies")?, after);
        let first = caret(app, "|Qty")?;
        let last = caret(app, "|3|")?;
        assert_eq!(
            first.left(),
            last.left(),
            "short and wide cells must share a divider"
        );
        assert_eq!(first.left(), caret(app, "|125")?.left());
        assert_eq!(last_body.left(), first_body.left());
        let scale = handle.update(app, |_, w, _| w.scale_factor())?;
        let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
        let bg = preview[(0, 0)].0[0];
        let has_divider = |image: &image::RgbaImage| {
            (pixel(first.left())..pixel(first.left() + px(6.))).any(|x| {
                (pixel(table_top) + 1..pixel(last.bottom()) - 1)
                    .all(|y| image[(x, y)].0[0].abs_diff(bg) > 10)
            })
        };
        assert!(has_divider(&preview), "missing grid divider");
        let span = pixel(first.left() + px(8.))..pixel(first.left() + px(50.));
        let window_fill = preview[(0, 0)].0;
        let header_fill = preview[(span.start, pixel(separator_top + px(1.)))].0;
        let inset = if palette == theme::KODA_MOSS {
            0x1d
        } else {
            0xec
        };
        assert_eq!(
            header_fill,
            [inset, inset, inset, 255],
            "{name} table header"
        );
        let border_rows = (pixel(separator_top - px(3.))..pixel(first_body.top()))
            .filter(|&y| {
                span.clone().all(|x| {
                    (0..3).any(|c| {
                        let lo = window_fill[c].min(header_fill[c]).saturating_sub(2);
                        let hi = window_fill[c].max(header_fill[c]).saturating_add(2);
                        !(lo..=hi).contains(&preview[(x, y)].0[c])
                    })
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            border_rows,
            (pixel(first_body.top() - px(1.))..pixel(first_body.top())).collect::<Vec<_>>(),
            "{name}: the expanded header should paint one seam just above the body"
        );

        assert_eq!(preview_center - raw_center, px(8.));
        assert!(
            raw_center < opening && opening < preview_center,
            "{name}: header text should animate down"
        );
        assert!(!has_divider(&raw), "caret should reveal source");

        let position = point(raw_x[1], first_body.top() - px(4.));
        app.update_window(handle.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })?;
        assert_eq!(draft(app)?.1, offset("Qty")..offset("Qty"));
        frame(app, 0)?;
        frame(app, 75)?;
        let closing = caret(app, "Item")?.center().y;
        assert!(
            raw_center < closing && closing < preview_center,
            "{name}: header text should animate back up"
        );
        frame(app, 250)?;
        let closed = app.capture_screenshot(handle.into())?;
        assert_eq!(caret(app, "Item")?.center().y, raw_center);
        assert!(!has_divider(&closed), "grid should fade out in source");
        assert_eq!(caret(app, "iii")?, last_body);
        let end = point(raw_x[2], position.y);
        app.update_window(handle.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: end,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        assert_eq!(
            draft(app)?.1,
            offset("Qty")..offset("Pier"),
            "horizontal header drag selected the separator"
        );

        draw(app, 0)?;
        frame(app, 75)?;
        let halfway = caret(app, "Item")?;
        draw(app, edit)?;
        assert_eq!(caret(app, "Item")?, halfway, "reversing should not jump");
        frame(app, 75)?;
        let reversing = caret(app, "Item")?.center().y;
        assert!(raw_center < reversing && reversing < halfway.center().y);
        draw(app, 0)?;
        frame(app, 250)?;
        select(app, edit..offset("More supplies"))?;
        frame(app, 250)?;
        let selected = app.capture_screenshot(handle.into())?;
        assert!(!has_divider(&selected), "selection should reveal source");
        draw(app, edit)?;
        if palette == theme::KODA_GLADE {
            app.update(|cx| cx.set_reduce_motion(true));
            draw(app, 0)?;
            assert_eq!(caret(app, "Item")?.center().y, preview_center);
            draw(app, edit)?;
            assert_eq!(caret(app, "Item")?.center().y, raw_center);
            app.update(|cx| cx.set_reduce_motion(false));
        }
        if let Some(dir) = &capture_dir {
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
    draw(app, offset("Wide West"))?;
    frame(app, 250)?;
    draw(app, offset("summary"))?;
    frame(app, 75)?;
    let moving = caret(app, "Item")?;
    assert!(moving.center().y < caret(app, "Wide West")?.top() - px(23.));
    key(app, "x")?;
    frame(app, 0)?;
    let item = offset("Item") + 1;
    let shifted = handle.update(app, |e, w, cx| {
        e.bounds_for_range(item..item, w.bounds(), w, cx).unwrap()
    })?;
    assert_eq!(
        shifted.center().y,
        moving.center().y,
        "typing above a table interrupted its motion"
    );
    key(app, "cmd-z")?;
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
