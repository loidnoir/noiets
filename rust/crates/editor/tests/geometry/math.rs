use editor::PreviewOptions;
use gpui::{EntityInputHandler, Modifiers, TestAppContext, TextRun, point, px, underline_y_offset};

use super::helpers::{head, open};

pub(super) fn inline_box_baseline_width_hits_and_selection(cx: &mut TestAppContext) {
    let formula = r"$\rule{2em}{3em}$";
    let source = format!("intro\n__before__ {formula} after");
    let start = source.find(formula).unwrap();
    let end = start + formula.len();
    let (view, cx) = open(cx, &source, 560., 220.);
    view.update_in(cx, |editor, _, cx| {
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..PreviewOptions::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    let (left, right) = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let scale = window.scale_factor();
        let stroke = window.painted_underlines().into_iter().next().unwrap();
        let font = editor.theme().fonts.body.clone();
        let text = window.text_system().shape_line(
            "before".into(),
            font.size,
            &[TextRun {
                len: 6,
                font: font.font,
                ..Default::default()
            }],
            None,
        );
        let row = editor
            .bounds_for_range(start..end, bounds, window, cx)
            .unwrap();
        let stroke_from_baseline = underline_y_offset(row.size.height, text.ascent, text.descent)
            - (row.size.height + text.ascent - text.descent) / 2.;
        let baseline = px(stroke.bounds.top().0 / scale - stroke_from_baseline.as_f32());
        let expected = row.top() + (row.size.height + px(48.) - text.descent) / 2.;
        assert!((baseline - expected).abs() <= px(0.5));
        assert!((row.size.width - px(38.)).abs() <= px(0.5));
        let left = point(row.left() + row.size.width * 0.25, row.center().y);
        let right = point(row.left() + row.size.width * 0.75, row.center().y);
        assert_eq!(
            editor.character_index_for_point(left, window, cx),
            Some(start)
        );
        assert_eq!(
            editor.character_index_for_point(right, window, cx),
            Some(end)
        );
        (left, right)
    });
    cx.simulate_click(left, Modifiers::none());
    assert_eq!(head(&view, cx), start);
    cx.simulate_click(
        right,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        assert_eq!(editor.core().selection().range(), start..end);
        let row = editor
            .bounds_for_range(start..end, window.bounds(), window, cx)
            .unwrap();
        let scale = window.scale_factor();
        let selection = window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.background == editor.palette().selection.into())
            .unwrap();
        assert!((px(selection.bounds.left().0 / scale) - row.left()).abs() <= px(0.5));
        assert!((px(selection.bounds.top().0 / scale) - row.top()).abs() <= px(0.5));
        assert!((px(selection.bounds.size.width.0 / scale) - row.size.width).abs() <= px(0.5));
        assert!((px(selection.bounds.size.height.0 / scale) - row.size.height).abs() <= px(0.5));
    });
}

pub(super) fn tall_atomic_boxes_wrap_without_expanding_other_rows(cx: &mut TestAppContext) {
    let formula = r"$\rule{4em}{3em}$";
    let source = format!("intro\nabcdefghij {formula} x\nafter");
    let (view, cx) = open(cx, &source, 155., 230.);
    view.update_in(cx, |editor, _, cx| {
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let start = source.find(formula).unwrap();
        let end = start + formula.len();
        let mut at = |range| editor.bounds_for_range(range, bounds, window, cx).unwrap();
        let normal = at(0..0);
        let prefix = at(6..6);
        let object = at(start..end);
        let after = source.find("after").unwrap();
        assert_eq!(normal.size.height, prefix.size.height);
        assert_eq!(normal.size.height, at(after..after).size.height);
        assert_eq!(object.top(), prefix.bottom());
        assert!((object.size.width - px(70.)).abs() < px(0.1));
        assert!(object.size.height > prefix.size.height * 2.);
        assert_eq!(object.left(), prefix.left());
        assert_eq!(object.bottom(), at(after..after).top());
    });
    cx.simulate_keystrokes("down down down");
    assert_eq!(head(&view, cx), source.find("after").unwrap());
}

pub(super) fn oversized_inline_box_wraps_alone_and_clips_selection(cx: &mut TestAppContext) {
    let formula = r"$\rule{40em}{1em}$";
    let source = format!("intro\nabc {formula} def");
    let start = source.find(formula).unwrap();
    let end = start + formula.len();
    let (view, cx) = open(cx, &source, 160., 200.);
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let mut at = |range| editor.bounds_for_range(range, bounds, window, cx).unwrap();
        let prefix = at(6..7);
        let object = at(start..end);
        let suffix = at(end + 1..end + 2);
        assert_eq!(prefix.bottom(), object.top());
        assert_eq!(object.bottom(), suffix.top());
        assert!((object.size.width - px(646.)).abs() < px(0.1));
        let clipped = editor.selection_bounds_for_range(start..end, bounds, window, cx);
        assert_eq!(clipped.len(), 1);
        assert_eq!(clipped[0].left(), object.left());
        assert!(clipped[0].right() <= bounds.right());
    });
}

pub(super) fn display_block_fit_alignment_and_collapsed_rows(cx: &mut TestAppContext) {
    let source = "intro\n$$\n\\rule{80em}{2em}\n{}\n$$\nend\n$$x$$\nlast";
    let (view, cx) = open(cx, source, 780., 330.);
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let mut at = |offset| {
            editor
                .bounds_for_range(offset..offset, bounds, window, cx)
                .unwrap()
        };
        let open = at(source.find("$$").unwrap());
        let main = at(source.find("\\rule").unwrap());
        let empty = at(source.find("{}").unwrap());
        let close = at(source.find("$$\nend").unwrap());
        let end = at(source.find("end").unwrap());
        assert_eq!(open.size.height, px(4.));
        assert_eq!(main.top(), open.bottom());
        assert_eq!(empty.size.height, px(4.));
        assert_eq!(close.size.height, px(4.));
        assert_eq!(main.left(), open.left());
        assert_eq!(main.left(), end.left());
        assert!((main.size.height - px(32.)).abs() < px(0.5));
        assert!((end.top() - open.top() - px(44.)).abs() < px(0.5));
    });
}
