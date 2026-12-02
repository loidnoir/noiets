use editor::{Editor, EditorTheme};
use gpui::{
    Entity, EntityInputHandler, Focusable, Pixels, Point, TestAppContext, VisualTestContext, px,
    size,
};
use std::{fs, path::PathBuf};

pub(super) fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    width: f32,
    height: f32,
) -> (Entity<Editor>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut theme = EditorTheme::standard(cx);
        theme.fonts.body.font = gpui::font("Menlo");
        theme.fonts.body.size = px(16.);
        theme.line_spacing += px(24.) - theme.body_line_height(cx.text_system());
        theme.minimum_horizontal_inset = px(4.);
        theme.vertical_inset = px(8.);
        Editor::new(text, theme, cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    (view, cx)
}

pub(super) fn caret(view: &Entity<Editor>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.update_in(cx, |editor, window, cx| {
        let index = editor
            .selected_text_range(false, window, cx)
            .unwrap()
            .range
            .end;
        editor
            .bounds_for_range(index..index, window.bounds(), window, cx)
            .unwrap()
            .origin
    })
}

pub(super) fn head(view: &Entity<Editor>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |editor, _| editor.core().selection().head)
}

pub(super) struct TestImage(pub(super) PathBuf);

impl TestImage {
    pub(super) fn bmp(name: &str, width: usize, height: usize) -> Self {
        let path = std::env::temp_dir().join(format!("noiets-{}-{name}.bmp", std::process::id()));
        let stride = (width * 3).next_multiple_of(4);
        let total = (54 + stride * height) as u32;
        let mut data = vec![b'B', b'M'];
        for n in [total, 0, 54, 40, width as u32, height as u32] {
            data.extend(n.to_le_bytes());
        }
        data.extend([1, 0, 24, 0]);
        data.resize(total as usize, 0);
        fs::write(&path, data).unwrap();
        Self(path)
    }
}

impl Drop for TestImage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
