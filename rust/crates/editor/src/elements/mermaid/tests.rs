use crate::{
    Editor, EditorTheme, PreviewOptions, document::Document, elements::generated::GeneratedLine,
    layout::Replacement,
};
use gpui::{EntityInputHandler, TestAppContext, point, px, size};

use super::*;

#[test]
fn detects_nonempty_mermaid_fences_without_discarding_body_indent() {
    for (source, body, rows) in [
        ("```MeRmAiD\nflowchart TD\n```", Some("flowchart TD"), 3),
        (
            "  ~~~~mermaid\r\n    flowchart TD\r\n      A-->B\r\n  ~~~~~",
            Some("    flowchart TD\n      A-->B"),
            4,
        ),
        ("```mermaid\nflowchart TD", Some("flowchart TD"), 2),
        ("```mermaid\n```", None, 0),
        ("```mermaid\n  \t\n```", None, 0),
        ("```text\nflowchart TD\n```", None, 0),
    ] {
        let doc = Document::new(source.into());
        assert_eq!(doc.generated_lines().count(), rows, "{source}");
        if let Some(body) = body {
            for (index, line) in doc.generated_lines() {
                let GeneratedLine::Display { recipe, draws } = line else {
                    panic!("expected display")
                };
                assert_eq!(&*recipe.source, body);
                assert_eq!(*draws, index == 0);
            }
        }
    }
}

#[test]
fn heights_clamp_and_natural_images_never_upscale() {
    let appearance = MermaidAppearance::default();
    for (natural, expected_height, expected_size) in [
        (size(px(50.), px(10.)), px(236.), size(px(50.), px(10.))),
        (size(px(100.), px(100.)), px(416.), size(px(100.), px(100.))),
        (size(px(200.), px(800.)), px(556.), size(px(129.), px(516.))),
        (size(px(800.), px(200.)), px(236.), size(px(376.), px(94.))),
    ] {
        let layout = appearance.layout(px(400.), natural);
        assert_eq!(layout.height, expected_height);
        assert_eq!(layout.canvas.origin, point(px(0.), px(8.)));
        assert_eq!(layout.canvas.size.width, px(400.));
        assert_eq!(layout.image.size, expected_size);
        assert_eq!(layout.image.center(), layout.canvas.center());
    }
}

#[gpui::test]
fn raster_identity_depends_on_theme_font_and_scale_not_canvas_width(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut theme = EditorTheme::standard(cx);
        let source = GeneratedSource {
            source: "flowchart TD; A-->B".into(),
            producer: Generator::Mermaid,
        };
        let light = theme.light;
        let base = key(&source, &theme, light, 2.);
        assert_eq!(base, key(&source, &theme, light, 2.));
        assert_ne!(base, key(&source, &theme, theme.dark, 2.));
        assert_ne!(base, key(&source, &theme, light, 1.));
        theme.max_column_width = px(300.);
        assert_eq!(base, key(&source, &theme, light, 2.));
        theme.fonts.body.font.family = "Menlo".into();
        assert_ne!(base, key(&source, &theme, light, 2.));
    });
}

#[gpui::test]
fn pending_and_invalid_keep_code_and_an_interior_edit_replaces_the_fence(cx: &mut TestAppContext) {
    let source = "intro\n```mermaid\nnot a diagram\n```\nend";
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new(source, EditorTheme::standard(cx), cx);
        editor.set_preview_options(
            PreviewOptions {
                live_preview_enabled: false,
                ..Default::default()
            },
            cx,
        );
        editor
    });
    cx.run_until_parked();
    let fallback = |editor: &Editor| {
        assert!(editor.layout.block(1).replacement.is_none());
        assert!(editor.layout.is_code(1));
        assert!(editor.layout.is_code(2));
    };
    view.update_in(cx, |editor, window, cx| {
        editor.set_preview_options(PreviewOptions::default(), cx);
        editor.load_images(window, cx);
        fallback(editor);
    });
    cx.run_until_parked();
    view.read_with(cx, |editor, _| fallback(editor));
    let start = source.find("not a diagram").unwrap();
    view.update_in(cx, |editor, window, cx| {
        editor.replace_text_in_range(
            Some(start..start + "not a diagram".len()),
            "flowchart TD; A-->B",
            window,
            cx,
        );
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    view.read_with(cx, |editor, _| {
        assert!(matches!(
            editor.layout.block(1).replacement,
            Some(Replacement::Canvas(_))
        ));
        assert_eq!(editor.layout.top(2), editor.layout.top(4));
        assert!(editor.layout.code_band(1, px(400.)).is_none());
        assert!(editor.layout.code_band(2, px(400.)).is_none());
    });
}
