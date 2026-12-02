use super::helpers::{head, open};
use editor::{Editor, EditorEvent, EditorTheme, PreviewOptions};
use gpui::{
    EntityInputHandler, Focusable, FontWeight, Modifiers, MouseButton, TestAppContext, TextRun,
    point, px, size,
};
use std::{cell::RefCell, rc::Rc};

pub(super) fn rendered_table_navigation_and_drag(cx: &mut TestAppContext) {
    let text = "p\n| 猫 | xyz |";
    let (view, cx) = open(cx, text, 430., 180.);
    view.update_in(cx, |editor, _, cx| {
        let mut theme = editor.theme().clone();
        theme.max_column_width = px(80.);
        editor.set_theme(theme, cx);
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
    });
    cx.simulate_keystrokes("cmd-down");
    assert_eq!(head(&view, cx), text.len());
    cx.simulate_keystrokes("cmd-up cmd-shift-down");
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core().selected_text()),
        text
    );
    cx.simulate_keystrokes("cmd-up right right right right");
    assert_eq!(head(&view, cx), 4);
    cx.simulate_keystrokes("cmd-right");
    assert_eq!(head(&view, cx), text.len());
    let (cat_left, cat_right, xyz_right) = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let cat = editor.bounds_for_range(4..5, bounds, window, cx).unwrap();
        let xyz = editor.bounds_for_range(8..11, bounds, window, cx).unwrap();
        assert!(cat.size.width > px(2.));
        let rectangles = editor.selection_bounds_for_range(4..11, bounds, window, cx);
        assert_eq!(rectangles, [cat, xyz]);
        let y = cat.top() + px(4.);
        (
            point(cat.left() + px(1.), y),
            point(cat.right() - px(1.), y),
            point(xyz.right(), y),
        )
    });
    cx.simulate_click(cat_left, Modifiers::none());
    assert_eq!(head(&view, cx), 4);
    cx.simulate_click(cat_right, Modifiers::none());
    assert_eq!(head(&view, cx), 7);
    cx.simulate_mouse_down(cat_left, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(xyz_right, MouseButton::Left, Modifiers::none());
    view.update_in(cx, |editor, window, _| {
        let selection = editor.palette().selection.into();
        assert_eq!(
            window
                .painted_quads()
                .iter()
                .filter(|quad| quad.background == selection)
                .count(),
            2
        );
    });
    cx.simulate_mouse_up(xyz_right, MouseButton::Left, Modifiers::none());
}

pub(super) fn replacement_navigation_in_crlf_and_zero_padding(cx: &mut TestAppContext) {
    let text = "intro\r\n```\r\nx\r\n```\r\nafter";
    let (view, cx) = open(cx, text, 440., 220.);
    let body = text.find('x').unwrap();
    let after = text.find("after").unwrap();
    view.update_in(cx, |editor, window, cx| {
        editor.set_selected_text_range(after..after, window, cx);
    });
    cx.simulate_keystrokes("up");
    assert_eq!(head(&view, cx), after - 2);
    view.update_in(cx, |editor, window, cx| {
        let mut theme = editor.theme().clone();
        theme.code_block.padding = px(0.);
        editor.set_theme(theme, cx);
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
        editor.set_selected_text_range(body..body, window, cx);
    });
    cx.simulate_keystrokes("down");
    assert_eq!(head(&view, cx), after);
    cx.simulate_keystrokes("up");
    assert_eq!(head(&view, cx), body);
    view.update_in(cx, |editor, window, cx| {
        let closing = after - 5;
        let bounds = editor
            .bounds_for_range(closing..closing, window.bounds(), window, cx)
            .unwrap();
        assert!(bounds.size.height > px(0.));
    });
}

pub(super) fn table_grid_geometry_and_source_hits(cx: &mut TestAppContext) {
    let text = "intro\n| H | Value |\n|---|---|\n| a longer column than the H | **猫** #Tag |\nend";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(700.), px(260.)));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    let utf16 = |at| text[..at].encode_utf16().count();
    let h = text.find("H").unwrap();
    let v = text.find("Value").unwrap();
    let value = text.find("**猫**").unwrap();
    let inside = text.find("猫").unwrap();
    let position = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let scale = window.scale_factor();
        let mut at = |start| {
            editor
                .bounds_for_range(start..start, bounds, window, cx)
                .unwrap()
        };
        let intro = at(0);
        let header = at(h);
        let delimiter = at(text.find("---").unwrap());
        let body = at(value);
        let value_header = at(v);
        let hit = at(inside);
        assert_eq!(header.size.height, px(30.));
        assert_eq!(delimiter.size.height, px(4.));
        assert_eq!(body.size.height, px(30.));
        assert_eq!(header.left() - intro.left(), px(10.));
        assert_eq!(body.left(), value_header.left());
        let font = editor.theme().fonts.body.clone();
        let wide = "a longer column than the H";
        let width = window
            .text_system()
            .shape_line(
                wide.into(),
                font.size,
                &[TextRun {
                    len: wide.len(),
                    font: font.font,
                    ..Default::default()
                }],
                None,
            )
            .width;
        assert!((body.left() - header.left() - width - px(26.)).abs() < px(0.01));
        assert_eq!(
            editor
                .selection_bounds_for_range(
                    h..utf16(text.find("\nend").unwrap()),
                    bounds,
                    window,
                    cx
                )
                .len(),
            4
        );
        let quads = window.painted_quads();
        for (row, alpha, thickness) in [(header, 0.55, 1.5), (body, 0.25, 1.)] {
            let quad = quads
                .iter()
                .find(|quad| quad.background == editor.palette().muted.opacity(alpha).into())
                .unwrap();
            assert_eq!(
                quad.bounds.top().0,
                ((row.top() + px(29.)).as_f32() * scale).round()
            );
            assert_eq!(quad.bounds.size.height.0, thickness * scale);
            assert_eq!(
                quad.bounds.left().0,
                ((intro.left() + px(2.)).as_f32() * scale).round()
            );
        }
        assert!(
            quads
                .iter()
                .any(|quad| quad.background == editor.palette().primary.opacity(0.14).into())
        );
        point(hit.left(), body.top() + px(12.))
    });
    cx.simulate_keystrokes("down");
    assert!((text.find('|').unwrap()..text.find("\n|---").unwrap()).contains(&head(&view, cx)));
    assert_ne!(
        view.update_in(cx, |editor, window, cx| editor
            .bounds_for_range(h..h, window.bounds(), window, cx)
            .unwrap()
            .size
            .height),
        px(30.)
    );
    cx.simulate_keystrokes("cmd-up");
    cx.simulate_click(position, Modifiers::none());
    assert_eq!(head(&view, cx), inside);
    cx.simulate_keystrokes("cmd-down up");
    assert!(head(&view, cx) >= text.find("| a longer").unwrap());

    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut theme = EditorTheme::standard(cx);
        theme.table.row_height = px(46.);
        Editor::new(text, theme, cx)
    });
    cx.simulate_resize(size(px(700.), px(270.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let scale = window.scale_factor();
        let palette = editor.palette();
        let quads = window.painted_quads();
        let row = editor
            .bounds_for_range(value..value, bounds, window, cx)
            .unwrap();
        let chip = quads
            .iter()
            .find(|quad| quad.background == palette.primary.opacity(0.14).into())
            .unwrap();
        let hairline = quads
            .iter()
            .find(|quad| quad.background == palette.muted.opacity(0.25).into())
            .unwrap();
        assert_eq!(row.size.height, px(46.));
        assert_eq!(
            hairline.bounds.top().0,
            ((row.top() + px(45.)).as_f32() * scale).round()
        );
        assert_eq!(
            chip.bounds.top().0,
            ((row.top() + px(12.5)).as_f32() * scale).round()
        );
        let selection = editor.selection_bounds_for_range(
            value..utf16(value + "**猫**".len()),
            bounds,
            window,
            cx,
        );
        assert_eq!(selection[0].top(), row.top() + px(14.));
        assert_eq!(selection[0].size.height, px(20.));
    });
}

pub(super) fn table_columns_follow_custom_cell_fonts(cx: &mut TestAppContext) {
    let header = "WWWWWWWWWWWW";
    let body = "MMMMMMMMMMMMMMMMMMMM";
    let text = format!("intro\n| {header} | One |\n|---|---|\n| a | Two |\n\n| {body} | Three |");
    let (view, cx) = open(cx, &text, 1200., 350.);
    cx.run_until_parked();
    view.update_in(cx, |editor, _, cx| {
        let mut theme = editor.theme().clone();
        theme.table.size_delta = px(5.);
        theme.table.header_weight = FontWeight::BOLD;
        editor.set_theme(theme, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let role = editor.theme().fonts.body.clone();
        for (first, second, weight) in [
            (header, "One", FontWeight::BOLD),
            (body, "Three", role.font.weight),
        ] {
            let mut font = role.font.clone();
            font.weight = weight;
            let width = window
                .text_system()
                .shape_line(
                    first.to_owned().into(),
                    role.size + px(5.),
                    &[TextRun {
                        len: first.len(),
                        font,
                        ..Default::default()
                    }],
                    None,
                )
                .width;
            let mut left = |needle| {
                let at = text.find(needle).unwrap();
                editor
                    .bounds_for_range(at..at, bounds, window, cx)
                    .unwrap()
                    .left()
            };
            assert!((left(second) - left(first) - width - px(26.)).abs() < px(0.01));
        }
    });
}

pub(super) fn table_chip_paint_and_link(cx: &mut TestAppContext) {
    let text = "intro\n| x | #Tag |";
    let (view, cx) = open(cx, text, 430., 170.);
    let events = Rc::new(RefCell::new(Vec::new()));
    let _sub = cx.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            events.borrow_mut().push(event.clone())
        })
    });
    view.update_in(cx, |editor, _, cx| {
        let mut theme = editor.theme().clone();
        theme.light.muted.a = 0.8;
        theme.dark.muted.a = 0.8;
        theme.max_column_width = px(80.);
        editor.set_theme(theme, cx);
    });
    cx.run_until_parked();
    let position = view.update_in(cx, |editor, window, cx| {
        let tag = editor
            .bounds_for_range(12..12, window.bounds(), window, cx)
            .unwrap();
        let quads = window.painted_quads();
        let palette = editor.palette();
        let hairline = gpui::Hsla {
            a: 0.25,
            ..palette.muted
        }
        .into();
        assert!(quads.iter().any(|quad| quad.background == hairline));
        let chip = quads
            .iter()
            .find(|quad| quad.background == palette.primary.opacity(0.14).into())
            .unwrap();
        let scale = window.scale_factor();
        assert_eq!(
            chip.bounds.top().0,
            ((tag.top() + px(4.5)).as_f32() * scale).round()
        );
        point(tag.left() + px(2.), tag.top() + px(10.))
    });
    cx.simulate_click(position, Modifiers::none());
    assert_eq!(
        *events.borrow(),
        [EditorEvent::OpenLink {
            kind: editor::LinkKind::Tag,
            target: "Tag".into()
        }]
    );
}
