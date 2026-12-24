#[cfg(target_os = "macos")]
#[path = "support/list_guides.rs"]
mod list_guides;

#[cfg(target_os = "macos")]
#[path = "support/divider.rs"]
mod divider;

#[cfg(target_os = "macos")]
#[path = "support/header.rs"]
mod header;

#[cfg(target_os = "macos")]
#[path = "support/inline_code.rs"]
mod inline_code;

#[cfg(target_os = "macos")]
#[path = "support/list_enter.rs"]
mod list_enter;

#[cfg(target_os = "macos")]
#[path = "support/links.rs"]
mod links;

#[cfg(target_os = "macos")]
#[path = "support/math.rs"]
mod math;

#[cfg(target_os = "macos")]
#[path = "support/images.rs"]
mod images;

#[cfg(target_os = "macos")]
#[path = "support/navigation.rs"]
mod navigation;

#[cfg(target_os = "macos")]
#[path = "support/quote_indent.rs"]
mod quote_indent;

#[cfg(target_os = "macos")]
#[path = "support/rtl_strike.rs"]
mod rtl_strike;

#[cfg(target_os = "macos")]
#[path = "support/syntax.rs"]
mod syntax;

#[cfg(target_os = "macos")]
#[path = "support/tables.rs"]
mod tables;

#[cfg(target_os = "macos")]
#[path = "support/task_click.rs"]
mod task_click;

#[cfg(target_os = "macos")]
mod macos {
    use std::{env, fs, path::PathBuf, sync::Arc};

    use gpui::{
        AnyWindowHandle, AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Keystroke,
        Result, WindowHandle, point, px, size,
    };
    use noiets_core::Vault;
    use noiets_editor::{Editor, theme};
    use tempfile::tempdir;

    const HEADER: &str =
        "---\r\ntags: [writing, draft]\r\nsummary: 'Keep this YAML byte-for-byte.'\r\n---\r\n";
    const BODY: &str = "# Field notes\n\n\
The **first draft** is an invitation to notice. Keep *the surprising detail*, then give it enough room to breathe. Try a `small experiment` before you decide where the story is going.\n\n\
> A little space makes the next sentence easier to hear. When the opening feels crowded, read it slowly and listen for the place where an ordinary detail can carry the whole scene.\n\n\
12. Follow the interesting thread through the next paragraph, keeping the detail that drew you in. Before you turn the page, write down what you noticed and what you want to look for next.\n13. Leave a question for tomorrow\n\n\
- [x] Finish the **first draft**\n- [ ] Read it aloud in the morning. Listen for the detail that brings the scene to life, then leave room for another sentence beneath the sketch.\n  - [x] Record a take\n\n\
```text\nnotice → describe → revise\n```\n\n\
Leave a little room.";

    pub fn writing_surface() -> Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        let path = root.path().join("Field notes.md");
        let original = format!("{HEADER}{BODY}");
        fs::write(&path, &original)?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("Field notes.md")?;

        let text_system = gpui_platform::current_platform(true).text_system();
        let mut app = HeadlessAppContext::with_platform(
            text_system,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        app.update(|cx| {
            Editor::bind_keys(cx);
            cx.set_global(theme::KODA_GLADE);
            theme::register_fonts(cx)
        })?;
        let wide = app.open_window(size(px(1400.), px(600.)), |window, cx| {
            let vault = Vault::open_file(&path).unwrap();
            let editor = cx.new(|cx| Editor::new(vault, cx));
            window.focus(&editor.focus_handle(cx), cx);
            editor
        })?;
        app.update_window(wide.into(), |_, w, _| w.activate_window())?;
        app.run_until_parked();
        app.update_window(wide.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        wide.update(&mut app, |editor, window, cx| {
            let at = HEADER.encode_utf16().count();
            let left = editor
                .bounds_for_range(at..at, window.bounds(), window, cx)
                .unwrap()
                .left();
            assert_eq!(left, px(1400. * 0.10));
        })?;
        wide.update(&mut app, |editor, _, cx| editor.set_vim(true, cx))?;
        let key = |app: &mut HeadlessAppContext, k: &'static str| {
            app.update_window(wide.into(), |_, w, cx| {
                assert!(w.dispatch_keystroke(Keystroke::parse(k).unwrap(), cx));
                w.draw(cx).clear(cx);
            })
        };
        key(&mut app, "j")?;
        key(&mut app, "j")?;
        let head = |app: &mut HeadlessAppContext| {
            wide.update(app, |editor, w, cx| {
                let cursor = editor
                    .selected_text_range(false, w, cx)
                    .unwrap()
                    .range
                    .start;
                let bounds = editor
                    .bounds_for_range(cursor..cursor, w.bounds(), w, cx)
                    .unwrap();
                (cursor, bounds)
            })
        };
        let first = head(&mut app)?;
        assert_eq!(first.0, original.find("The **first").unwrap());
        key(&mut app, "j")?;
        let next = head(&mut app)?;
        assert!(next.0 > first.0 && next.0 < original.find("> A little").unwrap());
        assert_eq!(next.1.left(), first.1.left());
        key(&mut app, "k")?;
        assert_eq!(head(&mut app)?, first);
        let gutter = |app: &mut HeadlessAppContext, ms| -> Result<_> {
            app.advance_clock(std::time::Duration::from_millis(ms));
            app.update_window(wide.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            let image = app.capture_screenshot(wide.into())?;
            let scale = image.width() / 1400;
            let x = (f32::from(next.1.left()) as u32 - 1) * scale;
            let y = f32::from(next.1.center().y) as u32 * scale;
            Ok((x - 36 * scale..x).rev().find(|&col| {
                (y - 7 * scale..y + 7 * scale).any(|row| image[(col, row)] != image[(0, row)])
            }))
        };
        assert_eq!(gutter(&mut app, 0)?, None);
        key(&mut app, ":")?;
        let midway = gutter(&mut app, 75)?.expect("number beside the wrapped row");
        key(&mut app, "4")?;
        let shown = gutter(&mut app, 200)?.unwrap();
        if let Some(directory) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&directory)?;
            app.capture_screenshot(wide.into())?
                .save(directory.join("vim-line-numbers.png"))?;
        }
        assert!(midway < shown, "line numbers should slide to the right");
        assert_eq!(head(&mut app)?, first);
        key(&mut app, "enter")?;
        assert_eq!(head(&mut app)?, next, ":4 goes to the fourth display row");
        assert_eq!(gutter(&mut app, 0)?, None);
        app.update(|cx| cx.set_reduce_motion(true));
        key(&mut app, ":")?;
        assert_eq!(gutter(&mut app, 0)?, Some(shown));
        key(&mut app, "escape")?;
        app.update(|cx| cx.set_reduce_motion(false));
        assert_eq!(gutter(&mut app, 0)?, None);
        key(&mut app, "/")?;
        assert_eq!(gutter(&mut app, 200)?, None);
        key(&mut app, "escape")?;
        key(&mut app, "k")?;
        assert_eq!(head(&mut app)?, first);
        for k in ["d", "d"] {
            key(&mut app, k)?;
        }
        wide.update(&mut app, |editor, _, _| {
            assert_eq!(
                editor.vault().text().unwrap(),
                original.replace(&format!("{}\n", BODY.lines().nth(2).unwrap()), "")
            );
        })?;
        assert_eq!(fs::read_to_string(&path)?, original);
        super::links::run(&mut app)?;
        super::list_guides::run(&mut app)?;
        super::task_click::run(&mut app)?;
        super::navigation::run(&mut app)?;
        super::list_enter::run(&mut app)?;
        super::divider::run(&mut app)?;
        super::header::run(&mut app)?;
        super::quote_indent::run(&mut app)?;
        super::rtl_strike::run(&mut app)?;
        super::tables::run(&mut app)?;
        super::math::run(&mut app)?;
        super::images::run(&mut app)?;
        super::syntax::run(&mut app)?;
        super::inline_code::run(&mut app)?;
        let window = app.open_window(size(px(840.), px(620.)), |window, cx| {
            let editor = cx.new(|cx| Editor::new(vault, cx));
            window.focus(&editor.focus_handle(cx), cx);
            editor
        })?;
        let editor = window.into();
        app.update_window(editor, |_, window, _| window.activate_window())?;
        app.run_until_parked();
        app.update_window(editor, |_, window, cx| {
            assert!(window.is_window_active());
            window.draw(cx).clear(cx);
        })?;
        assert_hanging_indents(&mut app, window, &original)?;
        assert_preview_transitions(&mut app, window, &original)?;
        assert_task_motion(&mut app, window, &original)?;
        assert_tab_edits(&mut app, window, &original)?;
        assert_eq!(fs::read(&path)?, original.as_bytes());

        press(&mut app, editor, &["shift-down"])?;
        assert_selection(&mut app, editor, "# Field notes\n")?;
        press(&mut app, editor, &["cmd-a"])?;
        assert_selection(&mut app, editor, BODY)?;
        press(&mut app, editor, &["right", "shift-left"])?;
        assert_selection(&mut app, editor, ".")?;
        press(&mut app, editor, &["!"])?;
        let edited_body = format!("{}!", BODY.strip_suffix('.').unwrap());
        press(&mut app, editor, &["cmd-a"])?;
        assert_selection(&mut app, editor, &edited_body)?;

        press(&mut app, editor, &["cmd-z", "cmd-a"])?;
        assert_selection(&mut app, editor, BODY)?;
        press(&mut app, editor, &["cmd-shift-z", "cmd-a"])?;
        assert_selection(&mut app, editor, &edited_body)?;
        assert_eq!(fs::read(&path)?, original.as_bytes());
        press(&mut app, editor, &["right", "cmd-s"])?;
        assert_eq!(
            fs::read(&path)?,
            format!("{HEADER}{edited_body}").as_bytes()
        );

        app.update_window(editor, |_, window, cx| {
            window.blur(cx);
            window.draw(cx).clear(cx);
        })?;
        app.advance_clock(std::time::Duration::from_millis(250));
        let directory = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from);
        if let Some(directory) = &directory {
            fs::create_dir_all(directory)?;
        }
        for (appearance, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
            app.update_window(editor, |_, window, cx| {
                cx.set_global(palette);
                window.refresh();
                window.draw(cx).clear(cx);
            })?;
            let image = app.capture_screenshot(editor)?;
            assert!(
                near_color(image[(0, 0)].0, palette.bg),
                "wrong {appearance} background color: {:?}",
                image[(0, 0)]
            );
            for color in [palette.heading, palette.code, palette.marker] {
                assert!(
                    image.pixels().any(|pixel| near_color(pixel.0, color)),
                    "no rendered pixels near the {appearance} Markdown color {color:#08x}"
                );
            }
            let quote = original.find("> A little").unwrap();
            let blank = quote + original[quote..].find("\n\n").unwrap() + 1;
            let (x, y) = window.update(&mut app, |editor, win, cx| {
                let bounds = win.bounds();
                let scale = win.scale_factor();
                let mut caret = |byte: usize| {
                    let i = original[..byte].encode_utf16().count();
                    editor.bounds_for_range(i..i, bounds, win, cx).unwrap()
                };
                (
                    (f32::from(caret(blank).left()) * scale).round() as u32,
                    (f32::from(caret(quote).center().y) * scale).round() as u32,
                )
            })?;
            assert_eq!(
                (0..image.width()).find(|&col| near_color(image[(col, y)].0, palette.marker)),
                Some(x),
                "quote bar must start at the line-start caret"
            );
            let open = original.find("```text").unwrap();
            let close = original.rfind("```").unwrap();
            for (first, last, color) in [
                (quote, blank - 2, palette.marker),
                (open, close, palette.table_bg),
            ] {
                let (top, join, bottom) = window.update(&mut app, |editor, win, cx| {
                    let bounds = win.bounds();
                    let scale = win.scale_factor();
                    let [a, b] = [first, last].map(|byte| {
                        let i = original[..byte].encode_utf16().count();
                        editor.bounds_for_range(i..i, bounds, win, cx).unwrap()
                    });
                    let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
                    (pixel(a.top()), pixel(a.bottom()), pixel(b.bottom()) - 1)
                })?;
                let filled = |col, row| matches_fill(image[(col, row)].0, color, image[(0, row)].0);
                let left = (0..image.width())
                    .find(|&col| filled(col, (top + join) / 2))
                    .unwrap_or_else(|| panic!("{appearance}: missing fill {color:#08x}"));
                assert!(
                    filled(left, join - 1) && filled(left, join),
                    "{appearance}: fill {color:#08x} should be continuous at the join"
                );
                assert!(
                    !filled(left, top) && !filled(left, bottom),
                    "{appearance}: outer corners of fill {color:#08x} should be rounded"
                );
            }
            window.update(&mut app, |editor, _, _| editor.set_blurred_backdrop(true))?;
            app.update_window(editor, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })?;
            let glass = app.capture_screenshot(editor)?;
            assert!(
                (x..glass.width()).any(|col| near_color(glass[(col, y)].0, palette.text)),
                "{appearance}: quote text should use the body color on glass"
            );
            window.update(&mut app, |editor, _, _| editor.set_blurred_backdrop(false))?;
            if let Some(directory) = &directory {
                image.save(directory.join(format!("writing-surface-{appearance}.png")))?;
                glass.save(directory.join(format!("writing-glass-{appearance}.png")))?;
            }
        }
        let vault = Vault::open_file(&path)?;
        let narrow = app.open_window(size(px(540.), px(220.)), |window, cx| {
            let editor = cx.new(|cx| Editor::new(vault, cx));
            window.focus(&editor.focus_handle(cx), cx);
            editor
        })?;
        app.update_window(narrow.into(), |_, window, _| window.activate_window())?;
        app.run_until_parked();
        let draw = |app: &mut HeadlessAppContext| {
            app.update_window(narrow.into(), |_, window, cx| window.draw(cx).clear(cx))
        };
        draw(&mut app)?;
        let caret = original[..original.find("Finish the").unwrap()]
            .encode_utf16()
            .count();
        let task_top = |app: &mut HeadlessAppContext| {
            narrow.update(app, |editor, window, cx| {
                editor
                    .bounds_for_range(caret..caret, window.bounds(), window, cx)
                    .unwrap()
                    .top()
            })
        };
        let before = task_top(&mut app)?;
        app.update_window(narrow.into(), |_, window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: point(px(150.), px(100.)),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(90.) - before)),
                    ..Default::default()
                }),
                cx,
            );
        })?;
        draw(&mut app)?;
        let scrolled = task_top(&mut app)?;
        assert!(scrolled < before && scrolled > px(0.) && scrolled < px(160.));
        narrow.update(&mut app, |editor, window, cx| {
            editor.set_selected_text_range(caret..caret, window, cx)
        })?;
        for key in ["down", "up"] {
            press(&mut app, narrow.into(), &[key])?;
            draw(&mut app)?;
            assert_eq!(
                task_top(&mut app)?,
                scrolled,
                "{key}: preview transition moved the scrolled text"
            );
        }
        Ok(())
    }

    fn assert_preview_transitions(
        app: &mut HeadlessAppContext,
        handle: WindowHandle<Editor>,
        source: &str,
    ) -> Result<()> {
        let utf16 = |index: usize| source[..index].encode_utf16().count();
        let positions: Vec<_> = source
            .char_indices()
            .filter(|(i, _)| *i >= HEADER.len())
            .map(|(i, _)| utf16(i))
            .chain([utf16(source.len())])
            .collect();
        let geometry = |app: &mut HeadlessAppContext| {
            handle.update(app, |editor, window, cx| {
                let bounds = window.bounds();
                positions
                    .iter()
                    .map(|&i| {
                        let caret = editor
                            .bounds_for_range(i..i, bounds, window, cx)
                            .expect("source position must keep its caret");
                        (
                            caret,
                            editor.character_index_for_point(
                                caret.origin + point(px(0.), caret.size.height / 2.),
                                window,
                                cx,
                            ),
                        )
                    })
                    .collect::<Vec<_>>()
            })
        };
        let baseline = geometry(app)?;
        let preview = app.capture_screenshot(handle.into())?;
        let (scale, slots) = handle.update(app, |editor, window, cx| {
            let bounds = window.bounds();
            let slots = ["- [x] Finish", "- [ ] Read"].map(|needle| {
                let start = utf16(source.find(needle).unwrap());
                std::array::from_fn::<_, 7, _>(|byte| {
                    editor
                        .bounds_for_range(start + byte..start + byte, bounds, window, cx)
                        .unwrap()
                })
            });
            (window.scale_factor(), slots)
        })?;
        let px_at = |v: gpui::Pixels| (f32::from(v) * scale).round() as i32;
        let ink = slots.map(|slot| {
            let mut extent = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            let row_top = px_at(slot[0].top());
            for y in row_top..px_at(slot[0].bottom()) {
                for x in px_at(slot[0].left())..px_at(slot[5].left()) {
                    let red = preview[(x as u32, y as u32)].0[0];
                    let muted = theme::KODA_GLADE.muted.to_be_bytes()[1];
                    let bg = theme::KODA_GLADE.bg.to_be_bytes()[1];
                    if red.abs_diff(muted) < red.abs_diff(bg) {
                        extent = [
                            extent[0].min(x),
                            extent[1].min(y - row_top),
                            extent[2].max(x),
                            extent[3].max(y - row_top),
                        ];
                    }
                }
            }
            assert!(extent[0] <= extent[2], "no task symbol in its marker slot");
            extent
        });
        let label = slots[1][6];
        let top = px_at(label.top());
        let mut label_rows = (top..px_at(label.bottom())).filter(|&y| {
            (px_at(label.left()) as u32..preview.width())
                .any(|x| near_color(preview[(x, y as u32)].0, theme::KODA_GLADE.text))
        });
        let label_center_twice =
            label_rows.next().unwrap() + label_rows.next_back().unwrap() - 2 * top;
        let circle_center_twice = ink[1][1] + ink[1][3];
        assert!(
            (label_center_twice - circle_center_twice).abs() <= scale.ceil() as i32,
            "circle center {circle_center_twice}/2 must align with visible label center {label_center_twice}/2"
        );
        let size = ink.map(|[x0, y0, x1, y1]| (x1 - x0 + 1).max(y1 - y0 + 1));
        assert!(
            (size[0] - size[1]).abs() <= scale.ceil() as i32,
            "task symbols have different ink sizes: {ink:?}"
        );
        for axis in [0, 1] {
            let center_twice = ink.map(|rect| rect[axis] + rect[axis + 2]);
            assert!(
                (center_twice[0] - center_twice[1]).abs() <= (2. * scale).ceil() as i32,
                "task symbols aren't centered together: {ink:?}"
            );
        }
        assert_eq!(
            slots[0].map(|b| b.left()),
            slots[1].map(|b| b.left()),
            "task brackets and labels must align byte for byte"
        );
        for (marker, body) in [
            ("- [x]", "Finish the"),
            ("- [ ]", "aloud"),
            ("> ", "space makes"),
            ("```text", "describe"),
        ] {
            let start = utf16(source.find(marker).unwrap());
            let end = start + marker.encode_utf16().count();
            let region = handle.update(app, |editor, window, cx| {
                let region = editor
                    .bounds_for_range(start..end, window.bounds(), window, cx)
                    .unwrap();
                let caret = utf16(source.find(body).unwrap());
                editor.set_selected_text_range(caret..caret, window, cx);
                (region, window.scale_factor())
            })?;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let edited = geometry(app)?;
            if marker.starts_with("- [") {
                app.advance_clock(std::time::Duration::from_millis(250));
                app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            }
            let editing = app.capture_screenshot(handle.into())?;
            let (rect, scale) = region;
            let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
            assert!(
                (pixel(rect.top())..pixel(rect.bottom()))
                    .any(|y| (pixel(rect.left())..pixel(rect.right()))
                        .any(|x| preview[(x, y)] != editing[(x, y)])),
                "{marker}: moving the caret into the block didn't reveal its Markdown marker"
            );
            if marker == "- [ ]" {
                let slot = handle.update(app, |editor, window, cx| {
                    std::array::from_fn::<_, 6, _>(|byte| {
                        let i = start + byte;
                        editor
                            .bounds_for_range(i..i, window.bounds(), window, cx)
                            .unwrap()
                    })
                })?;
                for i in 2..=4 {
                    let ink = (px_at(slot[i].top())..px_at(slot[i].bottom())).any(|y| {
                        (px_at(slot[i].left())..px_at(slot[i + 1].left())).any(|x| {
                            !near_color(editing[(x as u32, y as u32)].0, theme::KODA_GLADE.bg)
                        })
                    });
                    assert_eq!(ink, i != 3, "[ ] must paint both brackets and no x");
                }
            }
            if marker.starts_with("- [") {
                handle.update(app, |editor, window, cx| {
                    let i = utf16(source.find("# Field notes").unwrap());
                    editor.set_selected_text_range(i..i, window, cx);
                })?;
                app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                app.advance_clock(std::time::Duration::from_millis(250));
                app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            }
            let code =
                utf16(source.find("```text").unwrap())..=utf16(source.rfind("```").unwrap() + 3);
            for ((index, actual), expected) in positions.iter().zip(&edited).zip(&baseline) {
                if marker == "```text" && code.contains(index) {
                    assert_eq!(actual.0.top(), expected.0.top(), "code must not reflow");
                } else {
                    assert_eq!(
                        actual, expected,
                        "{marker}: unrelated geometry or hit testing changed at {index}"
                    );
                }
            }
        }
        let blank = utf16(source.find("\n\n```text").unwrap() + 1);
        handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(blank..blank, window, cx)
        })?;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        let column = px_at(slots[0][0].left()) as u32;
        let code_ink = |app: &mut HeadlessAppContext| -> Result<[(Option<u32>, u8); 2]> {
            let rows = handle.update(app, |editor, window, cx| {
                let bounds = window.bounds();
                let scale = window.scale_factor();
                ["```text", "notice →"].map(|needle| {
                    let i = utf16(source.find(needle).unwrap());
                    let r = editor.bounds_for_range(i..i, bounds, window, cx).unwrap();
                    let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
                    pixel(r.top())..pixel(r.bottom())
                })
            })?;
            let image = app.capture_screenshot(handle.into())?;
            let ink: [(Option<u32>, u8); 2] = std::array::from_fn(|i| {
                let mut left = None;
                let mut contrast = 0;
                let bg = theme::KODA_GLADE.table_bg.to_be_bytes()[1];
                for x in column..column + 200 {
                    for y in rows[i].start + 6..rows[i].end - 6 {
                        let delta = bg.saturating_sub(image[(x, y)].0[0]);
                        contrast = contrast.max(delta);
                        if delta > 12 {
                            left.get_or_insert(x);
                        }
                    }
                }
                (left, contrast)
            });
            handle.update(app, |editor, window, cx| {
                for (i, needle) in ["text\nnotice", "notice →"].into_iter().enumerate() {
                    let scale = window.scale_factor();
                    let Some(left) = ink[i].0 else { continue };
                    let pos = point(
                        px(left as f32 / scale),
                        px((rows[i].start + rows[i].end) as f32 / (2. * scale)),
                    );
                    assert_eq!(
                        editor.character_index_for_point(pos, window, cx),
                        Some(utf16(source.find(needle).unwrap())),
                        "clicking the visible start of {needle:?} should hit its source"
                    );
                }
            })?;
            Ok(ink)
        };
        let at_exit = code_ink(app)?;
        let advance = |app: &mut HeadlessAppContext, millis| -> Result<_> {
            app.advance_clock(std::time::Duration::from_millis(millis));
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            code_ink(app)
        };
        let halfway = advance(app, 60)?;
        let settled = advance(app, 250)?;
        assert!(
            at_exit[0].0.unwrap() > halfway[0].0.unwrap()
                && at_exit[0].1 > halfway[0].1
                && settled[0] == (None, 0),
            "language must slide left and fade entirely: {at_exit:?} -> {halfway:?} -> {settled:?}"
        );
        assert!(
            at_exit[1].0.unwrap() < halfway[1].0.unwrap()
                && halfway[1].0.unwrap() < settled[1].0.unwrap()
                && settled[1].0.unwrap() > column + (5. * scale) as u32,
            "the code must slide right and stay visible"
        );
        let below = app.capture_screenshot(handle.into())?;
        let task = utf16(source.find("- [ ] Read").unwrap());
        let [top, bottom] = handle.update(app, |editor, window, cx| {
            let bounds = window.bounds();
            let scale = window.scale_factor();
            [task, blank].map(|i| {
                (f32::from(
                    editor
                        .bounds_for_range(i..i, bounds, window, cx)
                        .unwrap()
                        .top(),
                ) * scale)
                    .round() as u32
            })
        })?;
        assert!(
            (top..bottom).all(|y| (0..below.width()).all(|x| below[(x, y)] == preview[(x, y)])),
            "caret on the blank line below nested tasks must leave both checkboxes in preview"
        );
        let first = utf16(HEADER.len());
        handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(first..first, window, cx)
        })?;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        assert_eq!(geometry(app)?, baseline);
        assert!(
            app.capture_screenshot(handle.into())?.as_raw() == preview.as_raw(),
            "leaving the block did not restore the preview"
        );
        assert!(!handle.update(app, |editor, _, _| editor.is_dirty())?);
        Ok(())
    }

    fn assert_tab_edits(
        app: &mut HeadlessAppContext,
        handle: WindowHandle<Editor>,
        source: &str,
    ) -> Result<()> {
        let utf16 = |byte| source[..byte].encode_utf16().count();
        let start = source.find("Finish the").unwrap();
        let next = source.find("  - [x] Record").unwrap();
        let selected = utf16(start)..utf16(next);
        let select = |app: &mut HeadlessAppContext, range| {
            handle.update(app, |editor, window, cx| {
                editor.set_selected_text_range(range, window, cx)
            })
        };
        let check = |app: &mut HeadlessAppContext, expected: &str, range| {
            handle.update(app, |editor, window, cx| {
                assert_eq!(
                    editor
                        .text_for_range(
                            0..expected.encode_utf16().count() + 1,
                            &mut None,
                            window,
                            cx
                        )
                        .unwrap(),
                    expected
                );
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    range
                );
                assert!(editor.focus_handle(cx).is_focused(window));
            })
        };
        select(app, selected.clone())?;
        press(app, handle.into(), &["tab"])?;
        let indented = source
            .replacen("- [x] Finish", "\t- [x] Finish", 1)
            .replacen("- [ ] Read", "\t- [ ] Read", 1);
        check(app, &indented, selected.start + 1..selected.end + 2)?;
        press(app, handle.into(), &["shift-tab"])?;
        check(app, source, selected.clone())?;
        press(app, handle.into(), &["cmd-z"])?;
        check(app, &indented, selected.start + 1..selected.end + 2)?;
        press(app, handle.into(), &["cmd-z"])?;
        check(app, source, selected)?;

        let byte = source.find(" notes").unwrap();
        let caret = utf16(byte);
        select(app, caret..caret)?;
        press(app, handle.into(), &["tab"])?;
        let mut inserted = source.to_owned();
        inserted.insert(byte, '\t');
        check(app, &inserted, caret + 1..caret + 1)?;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        handle.update(app, |editor, window, cx| {
            let [left, right] = [caret, caret + 1].map(|i| {
                editor
                    .bounds_for_range(i..i, window.bounds(), window, cx)
                    .unwrap()
            });
            assert!(
                right.left() > left.left(),
                "an inserted tab must have visible width"
            );
        })?;
        press(app, handle.into(), &["cmd-z"])?;
        handle.update(app, |editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
            assert_eq!(editor.marked_text_range(window, cx), Some(caret..caret + 1));
        })?;
        press(app, handle.into(), &["tab"])?;
        inserted.insert(byte, '仮');
        check(app, &inserted, caret + 2..caret + 2)?;
        handle.update(app, |editor, window, cx| {
            assert!(editor.marked_text_range(window, cx).is_none());
        })?;
        press(app, handle.into(), &["cmd-z", "cmd-z", "cmd-up"])?;
        check(app, source, utf16(HEADER.len())..utf16(HEADER.len()))?;
        Ok(())
    }

    fn assert_task_motion(
        app: &mut HeadlessAppContext,
        handle: WindowHandle<Editor>,
        source: &str,
    ) -> Result<()> {
        let index = |s: &str| source[..source.find(s).unwrap()].encode_utf16().count();
        let [label, tail, child, outside] =
            ["Read it aloud", "sketch.", "Record a take", "# Field notes"].map(index);
        let select = |app: &mut HeadlessAppContext, i| {
            handle.update(app, |editor, window, cx| {
                editor.set_selected_text_range(i..i, window, cx)
            })
        };
        let frame = |app: &mut HeadlessAppContext, ms| -> Result<_> {
            app.advance_clock(std::time::Duration::from_millis(ms));
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let (bounds, scale) = handle.update(app, |editor, window, cx| {
                let view = window.bounds();
                let space = editor
                    .bounds_for_range(label - 1..label - 1, view, window, cx)
                    .unwrap();
                let start = editor
                    .bounds_for_range(label..label, view, window, cx)
                    .unwrap();
                assert!(
                    space.left() < start.left(),
                    "separator and label must remain distinct caret stops: {space:?}, {start:?}"
                );
                assert_eq!(
                    editor.character_index_for_point(
                        point(space.left(), space.center().y),
                        window,
                        cx
                    ),
                    Some(label - 1)
                );
                (
                    [label, tail, child].map(|i| {
                        let b = editor.bounds_for_range(i..i, view, window, cx).unwrap();
                        assert_eq!(
                            editor.character_index_for_point(
                                point(b.left(), b.center().y),
                                window,
                                cx
                            ),
                            Some(i)
                        );
                        b
                    }),
                    window.scale_factor(),
                )
            })?;
            let px = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
            let image = app.capture_screenshot(handle.into())?;
            let r = bounds[0];
            let first_ink = (px(r.left()).saturating_sub(6)..px(r.left()) + 25)
                .find(|&x| {
                    (px(r.top())..px(r.bottom()))
                        .any(|y| near_color(image[(x, y)].0, theme::KODA_GLADE.text))
                })
                .unwrap();
            Ok((bounds, first_ink, scale))
        };
        let (preview, preview_ink, scale) = frame(app, 250)?;
        assert!(
            preview[0].top() < preview[1].top(),
            "the fixture must soft-wrap"
        );
        select(app, tail)?;
        let (enter, _, _) = frame(app, 0)?;
        let (mid, mid_ink, _) = frame(app, 75)?;
        let (raw, raw_ink, _) = frame(app, 250)?;
        select(app, outside)?;
        let (leave, _, _) = frame(app, 0)?;
        let (back, back_ink, _) = frame(app, 75)?;
        let (rest, rest_ink, _) = frame(app, 250)?;
        assert_eq!(enter, preview, "entering should not jump");
        assert_eq!(leave, raw, "leaving should not jump");
        assert_eq!(rest, preview);
        let margin = handle.update(app, |editor, window, cx| {
            let i = index("- [ ] Read");
            editor
                .bounds_for_range(i..i, window.bounds(), window, cx)
                .unwrap()
                .left()
        })?;
        assert_eq!(preview[0].left(), margin + px(20.));
        let motion = raw[0].left() - preview[0].left();
        for row in [0, 1] {
            assert_eq!(
                raw[row].left() - preview[row].left(),
                motion,
                "the label and its soft wraps must slide together"
            );
            for frame in [mid, back] {
                assert!(
                    preview[row].left() < frame[row].left() && frame[row].left() < raw[row].left()
                );
                assert_eq!(frame[row].top(), preview[row].top());
                assert_eq!(
                    frame[2], preview[2],
                    "nested task must not move with its parent"
                );
            }
        }
        assert!((raw_ink - preview_ink).abs_diff((f32::from(motion) * scale).round() as u32) <= 1);
        assert!(
            preview_ink < mid_ink
                && mid_ink < raw_ink
                && preview_ink < back_ink
                && back_ink < raw_ink
        );
        assert_eq!(preview_ink, rest_ink);
        Ok(())
    }

    fn assert_hanging_indents(
        app: &mut HeadlessAppContext,
        editor: WindowHandle<Editor>,
        source: &str,
    ) -> Result<()> {
        editor.update(app, |editor, window, cx| {
            for prefix in ["> ", "12. "] {
                let line = source
                    .lines()
                    .find(|line| line.starts_with(prefix))
                    .unwrap();
                let start = source[..source.find(line).unwrap()].encode_utf16().count();
                let body = start + prefix.len();
                let end = start + line.encode_utf16().count();
                let bounds = window.bounds();
                let [marker, first, last] = [start, body, end].map(|index| {
                    editor
                        .bounds_for_range(index..index, bounds, window, cx)
                        .expect("visible Markdown line should have caret bounds")
                });
                assert!(last.top() > first.top(), "{prefix:?} line did not wrap");
                assert!(
                    first.left() > marker.left(),
                    "{prefix:?} body had no indent"
                );

                let hit = editor
                    .character_index_for_point(point(marker.left(), last.center().y), window, cx)
                    .expect("click at the start of a wrapped row should hit the row");
                assert!(
                    hit > body && hit < end,
                    "{prefix:?} hit outside the continuation"
                );
                let continuation = editor
                    .bounds_for_range(hit..hit, bounds, window, cx)
                    .expect("wrapped row should have caret bounds");
                assert_eq!(continuation.top(), last.top());
                assert_eq!(
                    continuation.left(),
                    first.left(),
                    "{prefix:?} lost its hanging indent"
                );
            }
        })
    }

    pub(super) fn near_color([r, g, b, a]: [u8; 4], color: u32) -> bool {
        let [_, red, green, blue] = color.to_be_bytes();
        a == 255 && r.abs_diff(red) <= 8 && g.abs_diff(green) <= 8 && b.abs_diff(blue) <= 8
    }

    pub(super) fn matches_fill(pixel: [u8; 4], color: u32, background: [u8; 4]) -> bool {
        let [_, r, g, b] = color.to_be_bytes();
        let distance = |target: [u8; 4]| -> u32 {
            (0..3)
                .map(|c| u32::from(pixel[c].abs_diff(target[c])))
                .sum()
        };
        near_color(pixel, color) && distance([r, g, b, 255]) < distance(background)
    }

    fn press(
        app: &mut HeadlessAppContext,
        editor: AnyWindowHandle,
        keys: &[&'static str],
    ) -> Result<()> {
        app.update_window(editor, |_, window, cx| {
            for &key in keys {
                assert!(
                    window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                    "unhandled key: {key}"
                );
            }
        })?;
        Ok(())
    }

    fn assert_selection(
        app: &mut HeadlessAppContext,
        editor: AnyWindowHandle,
        expected: &str,
    ) -> Result<()> {
        press(app, editor, &["cmd-c"])?;
        let selected = app.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(selected.as_deref(), Some(expected));
        Ok(())
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    macos::writing_surface().unwrap();
}
