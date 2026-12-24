use std::fs;

use gpui::{
    AppContext, Corners, EntityInputHandler, Focusable, HeadlessAppContext, Pixels, Result, px,
    rgb, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

use super::macos::near_color;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "Before\n\nTry a `small experiment` before lunch.\n\nAfter";
    let dir = tempdir()?;
    let path = dir.path().join("Experiment.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(520.), px(240.)), |window, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        window.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, window, _| window.activate_window())?;
    app.run_until_parked();

    let outside = source.find("Try").unwrap();
    let open = source.find('`').unwrap();
    let close = source.rfind('`').unwrap();
    let inside = source.find("experiment").unwrap() + 2;
    let frame = |app: &mut HeadlessAppContext, caret, palette: theme::Palette| {
        handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(caret..caret, window, cx)
        })?;
        app.update_window(handle.into(), |_, window, cx| {
            cx.set_global(palette);
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        handle.update(app, |editor, window, cx| {
            assert!(editor.focus_handle(cx).is_focused(window));
            let carets: Vec<_> = (0..=source.len())
                .map(|i| {
                    editor
                        .bounds_for_range(i..i, window.bounds(), window, cx)
                        .unwrap()
                })
                .collect();
            let fills: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(rgb(palette.table_bg).into()))
                .collect();
            (carets, fills, window.scale_factor())
        })
    };
    for (name, palette) in [("dark", theme::KODA_MOSS), ("light", theme::KODA_GLADE)] {
        let (preview, fills, scale) = frame(app, outside, palette)?;
        let shown = app.capture_screenshot(handle.into())?;
        if let Some(dir) = std::env::var_os("NOIETS_CAPTURE_DIR") {
            shown.save(std::path::PathBuf::from(dir).join(format!("inline-code-{name}.png")))?;
        }
        let (raw, raw_fills, _) = frame(app, inside, palette)?;
        let editing = app.capture_screenshot(handle.into())?;
        assert_eq!(preview, raw, "{name}: inline code relaid out on activation");
        assert!(
            raw_fills.is_empty(),
            "{name}: inline code still filled while editing"
        );

        let row = preview[open];
        assert_eq!(row.size.height, px(22.));
        let pixel = |value: Pixels| (f32::from(value) * scale).round() as u32;
        let contains_ink = |start: usize, end: usize, matches: &dyn Fn(u32, u32) -> bool| {
            (pixel(row.top())..pixel(row.bottom())).any(|y| {
                (pixel(preview[start].left())..pixel(preview[end].left())).any(|x| matches(x, y))
            })
        };
        for tick in [open, close] {
            assert!(
                contains_ink(tick, tick + 1, &|x, y| !near_color(
                    editing[(x, y)].0,
                    palette.bg
                )),
                "{name}: backtick is not visible in source mode"
            );
        }

        let fill = fills
            .iter()
            .find(|quad| quad.corner_radii != Corners::default())
            .unwrap_or_else(|| panic!("{name}: expected rounded inline code background"));
        assert_eq!(fill.corner_radii, Corners::all(px(6.).scale(scale)));
        assert_eq!(fill.bounds.size.height, px(20.).scale(scale));
        assert_eq!(fill.bounds.center().y, row.center().y.scale(scale));
        let middle_of = |i: usize| ((preview[i].left() + preview[i + 1].left()) / 2.).scale(scale);
        assert!(fill.bounds.left() <= middle_of(open + 1));
        assert!(fill.bounds.right() >= middle_of(close - 1));
        assert!(fill.bounds.left() > preview[outside].left().scale(scale));
        assert!(fill.bounds.right() < preview[source.find("lunch").unwrap()].left().scale(scale));

        let advance = |i: usize| preview[i + 1].left() - preview[i].left();
        assert!(advance(open + 1) > px(0.));
        assert!(
            (open + 1..close).all(|i| (advance(i) - advance(open + 1)).abs() < px(1.)),
            "{name}: code glyphs are not monospaced"
        );
        assert!(
            contains_ink(open + 1, close, &|x, y| near_color(
                shown[(x, y)].0,
                palette.code
            )),
            "{name}: preview is missing themed code ink"
        );
        for tick in [open, close] {
            assert!(
                !contains_ink(tick, tick + 1, &|x, y| {
                    let pixel = shown[(x, y)].0;
                    !near_color(pixel, palette.bg) && !near_color(pixel, palette.table_bg)
                }),
                "{name}: backtick is visible in preview"
            );
        }
    }

    handle.update(app, |editor, window, cx| {
        editor.replace_text_in_range(None, "X", window, cx);
        let mut expected = source.to_owned();
        expected.insert(inside, 'X');
        assert_eq!(editor.vault().text().unwrap(), expected);
        editor.replace_text_in_range(
            Some(0..expected.len()),
            "Before `אבגדהוזחט` after",
            window,
            cx,
        );
    })?;
    let (_, fills, scale) = frame(app, 0, theme::KODA_GLADE)?;
    assert!(
        fills
            .iter()
            .any(|fill| fill.bounds.size.width > px(50.).scale(scale)),
        "background must cover the full RTL span"
    );
    app.update_window(handle.into(), |_, w, _| w.remove_window())?;
    Ok(())
}
