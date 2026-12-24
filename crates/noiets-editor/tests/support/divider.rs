use std::{env, fs, path::PathBuf};

use gpui::{AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Result, px, size};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "---\r\ntags: [harbor]\r\n---\r\n>On the ferry.\r\nNobody moves.\r\n---\r\n## Crossing log\r\nThe recorder ~~saved    the clip~~.\r\n----\r\n```text\r\n---\r\n```\r\n";
    let offset = source.find("---\r\n##").unwrap();
    let dir = tempdir()?;
    let path = dir.path().join("Crossing.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(450.), px(360.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    let frame = |app: &mut HeadlessAppContext, offset, selection| -> Result<_> {
        handle.update(app, |e, w, cx| e.set_selected_text_range(selection, w, cx))?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        let im = app.capture_screenshot(handle.into())?;
        let (bounds, scale) = handle.update(app, |e, w, cx| {
            (
                e.bounds_for_range(offset..offset, w.bounds(), w, cx)
                    .unwrap(),
                w.scale_factor(),
            )
        })?;
        let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
        let bg = im[(0, 0)].0[0];
        let visible = |x, y| im[(x, y)].0[0].abs_diff(bg) > 10;
        let x = pixel(bounds.left() + px(40.));
        let end = im.width() - pixel(bounds.left()) - 2;
        let rows = (pixel(bounds.top())..pixel(bounds.bottom()))
            .filter(|&y| (x..end).all(|x| visible(x, y)))
            .collect::<Vec<_>>();
        Ok((im, bounds, scale, rows))
    };
    let after_prose = source.find("----").unwrap();
    let outside = source.find("```text").unwrap();
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        let (preview, bounds, scale, rows) = frame(app, offset, outside..outside)?;
        let (_, rule, _, after) = frame(app, after_prose, outside..outside)?;
        assert!(
            !after.is_empty() && after.len() <= scale.ceil() as usize + 1,
            "expected a divider directly after prose: {after:?}"
        );
        let (editing, raw, _, after) = frame(app, after_prose, after_prose..after_prose)?;
        assert!(after.is_empty());
        assert_eq!(raw, rule);
        let space = source.find("    the clip").unwrap();
        let gap = handle.update(app, |e, w, cx| {
            e.bounds_for_range(space + 2..space + 2, w.bounds(), w, cx)
                .unwrap()
        })?;
        let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
        let bg = preview[(0, 0)].0[0];
        assert!(
            (pixel(raw.top())..pixel(raw.bottom())).any(|y| {
                (pixel(raw.left() + px(8.))..pixel(raw.left() + px(20.)))
                    .any(|x| editing[(x, y)].0[0].abs_diff(bg) > 20)
            }),
            "expected visible dashes while editing"
        );
        assert!(
            (pixel(gap.top())..pixel(gap.bottom())).any(|y| {
                (pixel(rule.left())..pixel(rule.left() + px(60.))).any(|x| {
                    let ink = (palette.text << 8).to_be_bytes();
                    (0..3).all(|c| preview[(x, y)].0[c].abs_diff(ink[c]) < 10)
                })
            }),
            "prose above the divider should use body ink"
        );
        assert!(
            (pixel(gap.top() + px(5.))..pixel(gap.bottom() - px(5.))).any(|y| preview
                [(pixel(gap.left()), y)]
                .0[0]
                .abs_diff(bg)
                > 20),
            "strikethrough should cross the space between words"
        );
        assert!(
            !rows.is_empty() && rows.len() <= scale.ceil() as usize + 1,
            "expected one thin divider across the text column: {rows:?}"
        );
        let x = (f32::from(bounds.left()) * scale).round() as u32 + 1;
        let at = |y: gpui::Pixels| preview[(x, (f32::from(y) * scale).round() as u32)].0[0];
        let bg = preview[(0, 0)].0[0];
        assert!(
            at(bounds.top() - px(4.)).abs_diff(bg) > 10,
            "missing rail on the quote continuation"
        );
        assert_eq!(
            at(bounds.top() + px(3.)),
            bg,
            "the rail must stop before the divider"
        );
        let center = f32::from(bounds.center().y) * scale;
        assert!(rows.iter().all(|&y| (y as f32 - center).abs() <= scale));
        if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&dir)?;
            preview.save(dir.join(format!("divider-{name}.png")))?;
        }
        let (_, raw, _, rows) = frame(app, offset, offset + 1..offset + 1)?;
        assert!(rows.is_empty(), "editing the dashes must hide the divider");
        assert_eq!(raw, bounds);
        let (_, _, _, rows) = frame(app, offset, offset - 2..offset + 2)?;
        assert!(
            rows.is_empty(),
            "a selection touching the rule should show source"
        );
    }
    app.update(|cx| cx.set_global(theme::KODA_GLADE));
    assert!(!handle.update(app, |e, _, _| e.is_dirty())?);
    assert_eq!(fs::read(path)?, source.as_bytes());
    Ok(())
}
