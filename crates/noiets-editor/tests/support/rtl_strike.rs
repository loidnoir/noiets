use gpui::{
    AppContext, EntityInputHandler, HeadlessAppContext, Result, TextRun, font, px, rgb, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "~~אבג~~";
    let dir = tempdir()?;
    let path = dir.path().join("Strike.md");
    std::fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    app.update(|cx| cx.set_global(theme::KODA_GLADE));
    let handle = app.open_window(size(px(400.), px(200.)), |_, cx| {
        cx.new(|cx| Editor::new(vault, cx))
    })?;
    app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    let (top, bottom, left, right, glyphs) = handle.update(app, |editor, window, cx| {
        let caret = editor
            .bounds_for_range(0..0, window.bounds(), window, cx)
            .unwrap();
        let line = window.text_system().shape_line(
            source.into(),
            px(theme::Metrics::FONT),
            &[TextRun {
                len: source.len(),
                font: font(theme::PROSE),
                color: rgb(theme::KODA_GLADE.text).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        let origin = caret.left() - line.x_for_index(0);
        let pixel = |v| (f32::from(v) * window.scale_factor()).round() as u32;
        let glyphs = line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.index, pixel(origin + glyph.position.x)))
            .collect::<Vec<_>>();
        let content = 2..source.len() - 2;
        let first = glyphs
            .iter()
            .position(|(index, _)| content.contains(index))
            .unwrap();
        let last = glyphs
            .iter()
            .rposition(|(index, _)| content.contains(index))
            .unwrap();
        assert!(glyphs[first].0 > glyphs[last].0, "{glyphs:?}");
        let left = glyphs[first].1;
        let right = glyphs
            .get(last + 1)
            .map_or(pixel(origin + line.width()), |glyph| glyph.1);
        (
            pixel(caret.top()),
            pixel(caret.bottom()),
            left,
            right,
            glyphs,
        )
    })?;
    let image = app.capture_screenshot(handle.into())?;
    let bg = image[(0, 0)].0[0];
    let stroke_ink = |x, y| image[(x, y)].0[0].abs_diff(bg) > 125;
    assert!(right > left + 2, "invalid visual strike bounds: {glyphs:?}");
    let strike = (top..bottom).find(|&y| (left + 1..right - 1).all(|x| stroke_ink(x, y)));
    let strike =
        strike.unwrap_or_else(|| panic!("no strike spanning the Hebrew glyphs {glyphs:?}"));
    assert!(!stroke_ink(left - 2, strike) && !stroke_ink(right + 2, strike));
    assert!(!handle.update(app, |editor, _, _| editor.is_dirty())?);
    assert_eq!(std::fs::read_to_string(path)?, source);
    Ok(())
}
