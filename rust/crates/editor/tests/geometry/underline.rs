use gpui::{EntityInputHandler, TestAppContext, px};

use super::helpers::open;

pub(super) fn underline_and_strikethrough_wrap(cx: &mut TestAppContext) {
    let styled = "one two three four five six seven eight";
    let text = format!("intro\nprefix ~~__{styled}__~~ tail");
    let (view, cx) = open(cx, &text, 240., 180.);
    view.update_in(cx, |editor, window, cx| {
        let start = text.find(styled).unwrap();
        let rows = editor.selection_bounds_for_range(
            start..start + styled.len(),
            window.bounds(),
            window,
            cx,
        );
        assert!(rows.len() >= 2);
        let scale = window.scale_factor();
        let mut strokes = window.painted_underlines();
        strokes.sort_by_key(|stroke| stroke.bounds.top());
        strokes.dedup_by_key(|stroke| stroke.bounds);
        assert_eq!(strokes.len(), rows.len() * 2);
        for (row, pair) in rows.into_iter().zip(strokes.as_chunks::<2>().0) {
            for stroke in pair {
                assert_eq!(stroke.color, editor.palette().muted);
                assert_eq!(stroke.wavy, false.into());
                assert_eq!(stroke.thickness, px(1.).scale(scale));
                assert!((stroke.bounds.left().0 - row.left().as_f32() * scale).abs() <= 1.);
                assert!((stroke.bounds.right().0 - row.right().as_f32() * scale).abs() <= 1.);
                assert!(stroke.bounds.top().0 >= row.top().as_f32() * scale);
                assert!(stroke.bounds.bottom().0 <= row.bottom().as_f32() * scale + 1.);
            }
            assert!(pair[0].bounds.bottom() < pair[1].bounds.top());
        }
    });
}

pub(super) fn thick_formatting_does_not_hide_composition(cx: &mut TestAppContext) {
    let source = "intro\n__ordinary__";
    let (view, cx) = open(cx, source, 440., 180.);
    view.update_in(cx, |editor, window, cx| {
        let mut theme = editor.theme().clone();
        theme.underline.thickness = px(12.);
        editor.set_theme(theme, cx);
        let at = source.find("ordinary").unwrap();
        editor.replace_and_mark_text_in_range(Some(at..at + 8), "ordinary", None, window, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, _| {
        let strokes = window.painted_underlines();
        let wave = strokes.iter().find(|stroke| stroke.wavy.as_bool()).unwrap();
        let plain = strokes
            .iter()
            .find(|stroke| !stroke.wavy.as_bool())
            .unwrap();
        assert_eq!(wave.color, plain.color);
        let quads = window.painted_quads();
        assert!(
            quads.iter().any(|quad| {
                quad.background == editor.palette().editor_background.into()
                    && quad.bounds.left().0 <= wave.bounds.left().0 + 1.
                    && quad.bounds.right().0 >= wave.bounds.right().0 - 1.
                    && quad.bounds.top().0 <= wave.bounds.top().0
                    && quad.bounds.bottom().0 >= wave.bounds.bottom().0
                    && plain.order < quad.order
                    && quad.order <= wave.order
            }),
            "plain={plain:?} wave={wave:?} quads={quads:?}"
        );
    });
}

pub(super) fn underline_uses_run_colour_and_keeps_ime_visible(cx: &mut TestAppContext) {
    let source = "intro\n# [__accent__](url) `code` ==__mark__==\n| __literal__ | cell |";
    let (view, cx) = open(cx, source, 580., 220.);
    view.update_in(cx, |editor, window, cx| {
        let start = source.find("accent").unwrap();
        let bounds = window.bounds();
        let row = editor
            .bounds_for_range(start..start + "accent".len(), bounds, window, cx)
            .unwrap();
        let scale = window.scale_factor();
        let underlines = window.painted_underlines();
        let stroke = underlines
            .iter()
            .find(|stroke| stroke.color == editor.palette().primary)
            .unwrap();
        assert!((stroke.bounds.left().0 - row.left().as_f32() * scale).abs() <= 1.);
        assert!((stroke.bounds.right().0 - row.right().as_f32() * scale).abs() <= 1.);
        assert!(stroke.bounds.top().0 > row.center().y.as_f32() * scale);
        assert!(stroke.bounds.bottom().0 <= row.bottom().as_f32() * scale + 1.);
        let table = source.find("__literal__").unwrap();
        let cell = editor
            .bounds_for_range(table..table, bounds, window, cx)
            .unwrap();
        assert!(
            underlines
                .iter()
                .all(|stroke| stroke.bounds.top().0 < cell.top().as_f32() * scale)
        );
        assert!(
            window
                .painted_quads()
                .iter()
                .any(|quad| quad.background == editor.palette().highlight_background.into())
        );
        editor.replace_and_mark_text_in_range(
            Some(start..start + "accent".len()),
            "accent",
            None,
            window,
            cx,
        );
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let marked = editor.marked_text_range(window, cx).unwrap();
        let row = editor
            .bounds_for_range(marked, window.bounds(), window, cx)
            .unwrap();
        let scale = window.scale_factor();
        let strokes = window.painted_underlines();
        for (wavy, color) in [
            (false, editor.palette().primary),
            (true, editor.palette().editor_text),
        ] {
            assert!(strokes.iter().any(|stroke| stroke.wavy == wavy.into()
                && stroke.color == color
                && (stroke.bounds.left().0 - row.left().as_f32() * scale).abs() <= 1.
                && (stroke.bounds.right().0 - row.right().as_f32() * scale).abs() <= 1.));
        }
    });
}
