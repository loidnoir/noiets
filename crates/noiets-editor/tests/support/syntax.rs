use std::fs;

use gpui::{AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Result, px, size};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "Before the block.\r\n\r\n```rust\r\nlet café = \"海 🌊\";\r\nמשתנה + 42\r\n```\r\n\r\nAfter the block.";
    let dir = tempdir()?;
    let path = dir.path().join("Syntax.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(520.), px(300.)), |window, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        window.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, window, _| window.activate_window())?;
    app.run_until_parked();
    let index = |needle: &str| {
        source[..source.find(needle).unwrap()]
            .encode_utf16()
            .count()
    };
    let caret = index("café");
    let string = index("海");
    let end = index("\";");
    for (palette, color) in [(theme::KODA_MOSS, 0x95cb82), (theme::KODA_GLADE, 0x448c27)] {
        app.update(|cx| cx.set_global(palette));
        for selected in [0, caret] {
            handle.update(app, |editor, window, cx| {
                editor.set_selected_text_range(selected..selected, window, cx);
            })?;
            app.update_window(handle.into(), |_, window, cx| {
                assert!(window.is_window_active());
                window.refresh();
                window.draw(cx).clear(cx);
            })?;
            app.advance_clock(std::time::Duration::from_millis(250));
            let image = app.capture_screenshot(handle.into())?;
            if let Some(dir) = std::env::var_os("NOIETS_CAPTURE_DIR") {
                let mode = if selected == 0 { "preview" } else { "source" };
                let theme = if palette == theme::KODA_MOSS {
                    "dark"
                } else {
                    "light"
                };
                image
                    .save(std::path::Path::new(&dir).join(format!("syntax-{mode}-{theme}.png")))?;
            }
            let (left, right, rtl, scale) = handle.update(app, |editor, window, cx| {
                let bounds = window.bounds();
                let left = editor
                    .bounds_for_range(string..string, bounds, window, cx)
                    .unwrap();
                let right = editor
                    .bounds_for_range(end..end, bounds, window, cx)
                    .unwrap();
                let hit = editor.character_index_for_point(left.center(), window, cx);
                assert_eq!(hit, Some(string));
                let n = index("42");
                let rtl = editor.bounds_for_range(n..n, bounds, window, cx).unwrap();
                (left, right, rtl, window.scale_factor())
            })?;
            let pixel = |value: gpui::Pixels| (f32::from(value) * scale).round() as u32;
            let y = pixel(left.center().y);
            let fill = image[(image.width() * 3 / 4, y)].0;
            assert!(
                super::macos::matches_fill(fill, palette.table_bg, image[(0, y)].0),
                "missing code block background with selection at {selected}: {fill:?}"
            );
            for expected in [palette.syntax.operator, palette.syntax.variable] {
                assert!(
                    (pixel(rtl.top())..pixel(rtl.bottom())).any(|y| {
                        (0..image.width())
                            .any(|x| super::macos::near_color(image[(x, y)].0, expected))
                    }),
                    "missing {expected:#08x} in right-to-left code"
                );
            }
            assert!(
                (pixel(left.top())..pixel(left.bottom())).any(|y| {
                    (pixel(left.left())..pixel(right.left()))
                        .any(|x| super::macos::near_color(image[(x, y)].0, color))
                }),
                "missing code string color {color:#08x} with selection at {selected}"
            );
            assert!(
                (pixel(rtl.top())..pixel(rtl.bottom())).any(|y| {
                    (0..image.width())
                        .any(|x| super::macos::near_color(image[(x, y)].0, palette.syntax.number))
                }),
                "missing number color in right-to-left code"
            );
        }
        let (x, y) = handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(caret..end, window, cx);
            let bounds = editor
                .bounds_for_range(string..string, window.bounds(), window, cx)
                .unwrap();
            let pixel = |v: gpui::Pixels| (f32::from(v) * window.scale_factor()).round() as u32;
            (pixel(bounds.left()), pixel(bounds.top() + px(1.)))
        })?;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        let image = app.capture_screenshot(handle.into())?;
        assert_ne!(
            image[(x, y)],
            image[(image.width() * 3 / 4, y)],
            "selected code must stand out from its background"
        );
    }
    assert_eq!(fs::read(path)?, source.as_bytes());
    Ok(())
}
