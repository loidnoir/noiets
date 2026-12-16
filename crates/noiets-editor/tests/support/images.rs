use std::{env, fs, path::PathBuf};

use gpui::{AppContext, EntityInputHandler, Focusable, HeadlessAppContext, Result, px, size};
use image::{Rgb, RgbImage};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let dir = tempdir()?;
    let state = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("nested"))?;
    fs::create_dir(root.join(".cache"))?;
    let image = RgbImage::from_pixel(800, 240, Rgb([238, 40, 80]));
    image.save(root.join(".cache/poster.png"))?;
    RgbImage::from_pixel(96, 64, Rgb([20, 150, 240])).save(root.join("nested/blue sky.png"))?;
    let source = concat!(
        "# Contact sheet\r\n\r\n",
        "![alt](.cache/poster.png)\r\n",
        "After the poster.\r\n",
        "![[blue sky.png]]\r\n",
        "Before ![](blue%20sky.png)[after](Log.md).\r\n",
        "`![](.cache/poster.png)`\r\n",
        "![](missing.png)\r\n"
    );
    let file = root.join("nested/Log.md");
    fs::write(&file, source)?;
    let mut vault = Vault::with_cache(root, state.path())?;
    vault.open_note("nested/Log.md")?;
    let handle = app.open_window(size(px(520.), px(540.)), |w, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        w.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, w, _| w.activate_window())?;
    let draw = |app: &mut HeadlessAppContext, at| -> Result<()> {
        handle.update(app, |e, w, cx| e.set_selected_text_range(at..at, w, cx))?;
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        }
        Ok(())
    };
    let bounds = |app: &mut HeadlessAppContext, range| {
        handle.update(app, |e, w, cx| {
            e.bounds_for_range(range, w.bounds(), w, cx).unwrap()
        })
    };
    let poster = source.find("![alt]").unwrap()..source.find("\r\nAfter").unwrap();
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        draw(app, 0)?;
        let preview = app.capture_screenshot(handle.into())?;
        if let Some(dir) = env::var_os("NOIETS_CAPTURE_DIR") {
            preview.save(PathBuf::from(dir).join(format!("images-{name}.png")))?;
        }
        let rect = bounds(app, poster.clone())?;
        assert!(
            rect.size.height > px(120.) && rect.size.height < px(180.),
            "{rect:?}"
        );
        let prose = source.find("After the poster.").unwrap();
        let text_left = bounds(app, prose..prose)?.left();
        let wiki = source.find("![[blue").unwrap();
        let wiki_rect = bounds(app, wiki..wiki)?;
        let scale = handle.update(app, |_, w, _| w.scale_factor())?;
        let pixel = |x: gpui::Pixels| (f32::from(x) * scale).round() as u32;
        for (image, right, color) in [
            (wiki_rect, text_left + px(96.), [20, 150, 240]),
            (rect, px(520.) - text_left, [238, 40, 80]),
        ] {
            assert!(
                (image.left() - text_left).abs() < px(0.5),
                "{name}: {image:?}"
            );
            let y = pixel(image.center().y);
            let span = pixel(text_left)..pixel(right);
            for x in 0..preview.width() {
                let painted = preview[(x, y)].0[..3] == color;
                assert_eq!(painted, span.contains(&x), "{name}: {image:?} at {x}");
            }
        }
        let inline = source.find("![](blue").unwrap()..source.find("[after]").unwrap();
        let left = bounds(app, inline.start..inline.start)?;
        assert!(left.size.height >= px(64.));
        let right = gpui::point(left.left() + px(92.), left.center().y);
        let hit = handle.update(app, |e, w, cx| e.character_index_for_point(right, w, cx))?;
        assert_eq!(hit, Some(inline.end));
        for needle in ["`![]", "![](missing"] {
            let pos = source.find(needle).unwrap();
            assert!(bounds(app, pos..pos)?.size.height < px(30.));
        }
        let hit = handle
            .update(app, |e, w, cx| {
                e.character_index_for_point(rect.center(), w, cx)
            })?
            .unwrap();
        assert!((poster.start..=poster.end).contains(&hit));
        draw(app, hit)?;
        assert!(bounds(app, poster.clone())?.size.height < px(30.));
        handle.update(app, |e, _, _| assert!(!e.vault().is_dirty()))?;
        assert_eq!(fs::read_to_string(&file)?, source);
    }
    app.update_window(handle.into(), |_, w, _| w.remove_window())?;
    Ok(())
}
