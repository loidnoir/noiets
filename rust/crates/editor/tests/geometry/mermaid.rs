use editor::{Editor, EditorTheme, PreviewOptions, init_with_text_system};
use gpui::{
    AppContext, EntityInputHandler, HeadlessAppContext, Modifiers, TestAppContext, point, px, size,
};
use std::sync::Arc;

use super::helpers::{head, open};

const FLOWCHART: &str = "intro\n```mermaid\nflowchart LR\n    A --> B\n```\nend";

pub(super) fn mermaid_canvas_geometry_and_raw_reveal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, FLOWCHART, 580., 370.);
    let opening = FLOWCHART.find("```mermaid").unwrap();
    let end = FLOWCHART.find("end").unwrap();
    let click = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let scale = window.scale_factor();
        let mut at = |offset| {
            editor
                .bounds_for_range(offset..offset, bounds, window, cx)
                .unwrap()
        };
        let intro = at(0);
        let row = at(opening);
        assert_eq!(row.size.height, px(236.));
        assert_eq!(row.bottom(), at(end).top());
        let quads = window.painted_quads();
        let canvas = quads
            .iter()
            .find(|quad| {
                quad.border_color == editor.palette().muted.opacity(0.5)
                    && quad.border_widths.top.0 > 0.
            })
            .unwrap();
        assert_eq!(px(canvas.bounds.left().0 / scale), intro.left());
        assert_eq!(
            px(canvas.bounds.right().0 / scale),
            bounds.right() - intro.left()
        );
        assert_eq!(px(canvas.bounds.top().0 / scale), row.top() + px(8.));
        assert_eq!(px(canvas.bounds.bottom().0 / scale), row.bottom() - px(8.));
        assert_eq!(canvas.corner_radii.top_left.0, 6. * scale);
        assert!(
            !quads
                .iter()
                .any(|quad| quad.background == editor.palette().code_background.into())
        );
        point(bounds.center().x, row.center().y)
    });
    view.update_in(cx, |editor, _, cx| {
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
    });
    cx.simulate_keystrokes("down down");
    assert_eq!(head(&view, cx), end);
    cx.simulate_keystrokes("up up");
    assert_eq!(head(&view, cx), 0);
    view.update_in(cx, |editor, _, cx| {
        editor.set_preview_options(PreviewOptions::default(), cx)
    });
    cx.run_until_parked();
    cx.simulate_click(click, Modifiers::none());
    cx.run_until_parked();
    assert!((opening..FLOWCHART.find("flowchart").unwrap()).contains(&head(&view, cx)));
    view.update_in(cx, |editor, window, cx| {
        let row = editor
            .bounds_for_range(opening..opening, window.bounds(), window, cx)
            .unwrap();
        assert!(row.size.height < px(60.));
        let body = FLOWCHART.find("flowchart").unwrap();
        let body_bounds = editor
            .bounds_for_range(body..body + 9, window.bounds(), window, cx)
            .unwrap();
        assert!(body_bounds.size.width > px(30.));
        let quads = window.painted_quads();
        assert!(
            quads
                .iter()
                .any(|quad| quad.background == editor.palette().code_background.into())
        );
    });
}

pub(super) fn capture_if_requested() {
    let Some(directory) = std::env::var_os("NOIETS_TEST_CAPTURE") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system.clone(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| init_with_text_system(cx, text_system));
    let showcase = include_str!("../../../../showcase.md");
    for (name, text, height) in [
        (
            "math",
            showcase
                .split_once("## Math")
                .unwrap()
                .1
                .split_once("## Mermaid")
                .unwrap()
                .0,
            480.,
        ),
        (
            "mermaid",
            showcase
                .split_once("## Mermaid")
                .unwrap()
                .1
                .split_once("## Other scripts")
                .unwrap()
                .0,
            1380.,
        ),
        (
            "task",
            "Task marker fit\n- [x] Rendered marker\n1. [x] Ordered marker",
            200.,
        ),
    ] {
        let window = cx
            .open_window(size(px(860.), px(height)), |_, cx| {
                cx.new(|cx| Editor::new(text, EditorTheme::standard(cx), cx))
            })
            .unwrap();
        cx.simulate_window_scale_factor_change(window.into(), 2.);
        cx.run_until_parked();
        let image = cx.capture_screenshot(window.into()).unwrap();
        assert!(image.pixels().skip(1).any(|pixel| *pixel != image[(0, 0)]));
        image.save(directory.join(format!("{name}.png"))).unwrap();
    }
}
