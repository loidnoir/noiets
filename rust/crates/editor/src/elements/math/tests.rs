use super::*;
use crate::{Editor, PreviewOptions, elements::generated::GeneratedLine, layout::Replacement};
use gpui::{
    EntityInputHandler, ScrollDelta, ScrollEvent, SvgRenderer, TestAppContext, WindowAppearance,
    size,
};
use markdown::BlockScan;

#[test]
fn classifies_inline_and_display_without_parsing_other_elements() {
    let text = "p $x$ and $$y$$\n- $x$\n- [ ] $x$\n# $x$\n> $x$\n| $x$ |\n```\n$x$\n```\n$5 or $10\n  $$x$$  \n$$\na+b\n=c\n$$\n$$\nunclosed";
    let scan = BlockScan::scan(text);
    for (at, count) in [(0, 2), (1, 1), (2, 1)] {
        let Some(GeneratedLine::Inline(spans)) = inline_or_single(text, &scan.lines[at]) else {
            panic!("line {at}")
        };
        assert_eq!(spans.len(), count);
    }
    for at in [3, 4, 5, 6, 7, 8, 9, 15, 16] {
        assert!(
            inline_or_single(text, &scan.lines[at]).is_none(),
            "line {at}"
        );
    }
    assert!(matches!(
        inline_or_single(text, &scan.lines[10]),
        Some(GeneratedLine::Display { .. })
    ));
    let block = display_block(text, &scan.lines[11..15]).unwrap();
    assert_eq!(&*block.source, "a+b =c");
    assert!(display_block(text, &scan.lines[15..]).is_none());
}

fn key(source: &str, style: MathStyle) -> GeneratedKey {
    GeneratedKey::new(
        source.into(),
        Generator::Math(style),
        px(15.),
        gpui::black(),
        2.,
        size(px(640.), px(200.)),
    )
}

#[test]
fn cache_identity_includes_all_the_render_inputs() {
    let base = key("x", MathStyle::Inline);
    assert_eq!(base, key("x", MathStyle::Inline));
    assert_ne!(base, key("x", MathStyle::InlineDouble));
    assert_ne!(base, key("x", MathStyle::Display));
    assert_ne!(base, key("y", MathStyle::Inline));
    for variant in [
        GeneratedKey {
            font: 16_f32.to_bits(),
            ..base.clone()
        },
        GeneratedKey {
            scale: 1_f32.to_bits(),
            ..base.clone()
        },
        GeneratedKey {
            color: [0; 4],
            ..base.clone()
        },
    ] {
        assert_ne!(base, variant);
    }
}

#[test]
fn renders_outlined_math_at_device_scale_and_fits_display() {
    let svg = SvgRenderer::new(Arc::new(()));
    for source in [
        "x^2",
        r"\frac{a}{b}",
        r"\sum_{k=1}^n k",
        r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
    ] {
        let result = render::render(&key(source, MathStyle::Inline), &svg).unwrap();
        assert!(result.size.width > px(2.) && result.size.height > px(2.));
        assert!(result.baseline > px(0.) && result.baseline <= result.size.height);
        assert_eq!(
            result.image.size(0).width.0,
            (result.size.width.as_f32() * 2.).ceil() as i32
        );
        assert!(
            result
                .image
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0)
        );
    }
    let result = render::render(&key(&"x+".repeat(90), MathStyle::Display), &svg).unwrap();
    assert!((result.size.width - px(640.)).abs() < px(0.01));
    assert!(result.size.height < px(15.));
    assert!(render::render(&key(r"\frac{", MathStyle::Inline), &svg).is_err());
    assert!(render::render(&key(r"\rule{1000000em}{1em}", MathStyle::Inline), &svg).is_err());
}

#[test]
fn over_cap_never_calls_engine_and_panics_are_contained() {
    use render::{RenderError, run_bounded};
    let large = "x".repeat(MAX_SOURCE_BYTES + 1);
    assert_eq!(
        run_bounded(&large, || panic!()),
        Err::<(), _>(RenderError::Limit)
    );
    assert_eq!(
        run_bounded("x", || panic!()),
        Err::<(), _>(RenderError::Panic)
    );
}

#[gpui::test]
fn completion_reshapes_only_references_and_anchors_the_viewport(cx: &mut TestAppContext) {
    let text = format!("intro\n$$\\rule{{80em}}{{6em}}$$\n{}", "plain\n".repeat(40));
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new(&text, EditorTheme::standard(cx), cx);
        editor.set_preview_options(
            PreviewOptions {
                live_preview_enabled: false,
                ..Default::default()
            },
            cx,
        );
        editor
    });
    cx.simulate_resize(size(px(780.), px(210.)));
    cx.run_until_parked();
    cx.simulate_event(ScrollEvent {
        position: point(px(100.), px(70.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-140.))),
        ..Default::default()
    });
    let (index, y, shape_counts) = view.update_in(cx, |editor, window, cx| {
        editor.set_preview_options(PreviewOptions::default(), cx);
        editor.load_images(window, cx);
        let viewport = editor.viewport().unwrap();
        let index = editor
            .layout
            .intersecting_blocks(editor.scroll..editor.scroll + viewport.size.height)
            .start;
        assert!(index > 1);
        assert!(editor.layout.block(1).replacement.is_none());
        assert_eq!(
            editor.layout.block(1).text.as_ref().unwrap().source(),
            r"$$\rule{80em}{6em}$$"
        );
        (
            index,
            editor.layout.top(index) - editor.scroll,
            editor.layout.shape_counts(),
        )
    });
    cx.run_until_parked();
    view.read_with(cx, |editor, _| {
        let Some(Replacement::GeneratedImage(row)) = &editor.layout.block(1).replacement else {
            panic!("expected ready display")
        };
        assert_eq!(row.bounds.origin, point(px(0.), px(8.)));
        assert!((row.bounds.size.width - px(640.)).abs() < px(0.01));
        assert_eq!(editor.layout.reshaped_since(&shape_counts), [1]);
        let viewport = editor.viewport().unwrap();
        assert_eq!(
            editor
                .layout
                .intersecting_blocks(editor.scroll..editor.scroll + viewport.size.height)
                .start,
            index
        );
        assert_eq!(editor.layout.top(index) - editor.scroll, y);
    });
}

#[gpui::test]
fn formulas_reuse_cache_across_edits_and_caret_reveal_but_not_appearance(cx: &mut TestAppContext) {
    use editor_core::Selection;
    let text = "intro\np $x$\nq $x$\n$$x$$\n$$\\frac{$$\nnotes";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(600.), px(390.)));
    cx.run_until_parked();
    let inline_id = |editor: &Editor| {
        let mut ids = editor
            .layout
            .generated_keys(&editor.theme, editor.palette(), editor.scale)
            .filter(|(index, _)| [1, 2].contains(index))
            .map(|(_, key)| editor.images.generated(&key).unwrap().image.id);
        let first = ids.next().unwrap();
        assert_eq!(ids.next(), Some(first));
        first
    };
    let first = view.read_with(cx, |editor, _| {
        assert_eq!(
            editor.layout.block(1).text.as_ref().unwrap().source(),
            "p \u{fffc}"
        );
        assert_eq!(
            editor.layout.block(4).text.as_ref().unwrap().source(),
            r"$$\frac{$$"
        );
        assert!(matches!(
            editor.layout.block(3).replacement,
            Some(Replacement::GeneratedImage(_))
        ));
        inline_id(editor)
    });
    view.update_in(cx, |editor, window, cx| {
        editor.replace_text_in_range(Some(text.len()..text.len()), "!", window, cx);
    });
    cx.run_until_parked();
    let move_caret = |cx: &mut gpui::VisualTestContext, offset| {
        view.update_in(cx, |editor, _, cx| {
            editor.core.set_ime_selection(Selection {
                anchor: offset,
                head: offset,
            });
            editor.sync_layout(cx.text_system());
            cx.notify();
        });
        cx.run_until_parked();
    };
    move_caret(cx, 8);
    view.read_with(cx, |editor, _| {
        assert_eq!(
            editor.layout.block(1).text.as_ref().unwrap().source(),
            "p $x$"
        );
        assert_eq!(inline_id(editor), first);
    });
    move_caret(cx, text.find("$$x$$").unwrap() + 2);
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.layout.active_lines(), &(3..4));
        assert_eq!(
            editor.layout.block(3).text.as_ref().unwrap().source(),
            "$$x$$"
        );
        assert_eq!(
            editor.layout.block(1).text.as_ref().unwrap().source(),
            "p \u{fffc}"
        );
        assert_eq!(inline_id(editor), first);
    });
    view.update_in(cx, |editor, _, cx| {
        let next = if editor.appearance == WindowAppearance::Light {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        };
        editor.resolve_appearance(next, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |editor, _| assert_ne!(inline_id(editor), first));
}
