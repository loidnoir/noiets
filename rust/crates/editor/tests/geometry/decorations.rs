use super::helpers::{caret, head, open};
use editor::{Editor, EditorTheme, FontRole, PreviewOptions};
use gpui::{
    Entity, EntityInputHandler, Focusable, Modifiers, MouseButton, TestAppContext, TextRun,
    VisualTestContext, point, px, size,
};

pub(super) fn centred_column_geometry(cx: &mut TestAppContext) {
    let (view, cx) =
        cx.add_window_view(|_, cx| Editor::new("first\nsecond", EditorTheme::standard(cx), cx));
    for (width, inset) in [(400., 33.), (816., 33.), (1020., 135.), (1120., 185.)] {
        cx.simulate_resize(size(px(width), px(200.)));
        cx.run_until_parked();
        assert_eq!(caret(&view, cx), point(px(inset), px(28.)));
    }

    let (row, third, marked) = view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        let bounds = window.bounds();
        let row = editor.bounds_for_range(6..6, bounds, window, cx).unwrap();
        let third = editor.bounds_for_range(9..9, bounds, window, cx).unwrap();
        let marked = editor.bounds_for_range(6..9, bounds, window, cx).unwrap();
        assert_eq!(row.left(), px(185.));
        let row_height = editor.theme().body_line_height(cx.text_system());
        assert_eq!(row.top(), px(28.) + row_height);
        assert_eq!(row.size.height, row_height);
        assert_eq!(marked.origin, row.origin);
        assert!((marked.right() - third.left()).abs() < px(0.01));
        (row, third, marked)
    });
    let y = row.top() + row.size.height / 2.;
    let middle = point(third.left(), y);
    let left_margin = point(px(40.), y);
    let right_margin = point(px(1080.), y);
    for (position, offset) in [(middle, 9), (left_margin, 6), (right_margin, 12)] {
        cx.simulate_click(position, Modifiers::none());
        assert_eq!(head(&view, cx), offset);
        view.update_in(cx, |editor, window, cx| {
            assert_eq!(
                editor.character_index_for_point(position, window, cx),
                Some(offset)
            );
        });
    }
    cx.simulate_mouse_down(left_margin, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(middle, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(middle, MouseButton::Left, Modifiers::none());
    view.update_in(cx, |editor, window, cx| {
        assert_eq!(editor.core().selected_text(), "sec");
        assert_eq!(
            editor.selection_bounds_for_range(6..9, window.bounds(), window, cx),
            [marked]
        );
        editor.replace_and_mark_text_in_range(None, "sec", None, window, cx);
        let range = editor.marked_text_range(window, cx).unwrap();
        assert_eq!(
            editor.bounds_for_range(range, window.bounds(), window, cx),
            Some(marked)
        );
    });
    cx.simulate_resize(size(px(1020.), px(200.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let range = editor.marked_text_range(window, cx).unwrap();
        let moved = editor
            .bounds_for_range(range, window.bounds(), window, cx)
            .unwrap();
        assert_eq!(moved.origin, marked.origin - point(px(50.), px(0.)));
        assert_eq!(moved.size, marked.size);
    });
}

pub(super) fn styled_block_geometry(cx: &mut TestAppContext) {
    let text = "Intro\n# A `猫` heading\nBody\n```rs\nlet a = 1;\n```\nAfter";
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new(text, EditorTheme::standard(cx), cx);
        editor.set_preview_options(
            PreviewOptions {
                live_preview_enabled: false,
                always_preview: false,
            },
            cx,
        );
        editor
    });
    cx.simulate_resize(size(px(1020.), px(300.)));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    let midpoint = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let rows = [0, 6, 22, 27, 33, 44, 48].map(|index| {
            editor
                .bounds_for_range(index..index, bounds, window, cx)
                .unwrap()
        });
        assert!(rows[1].size.height > rows[0].size.height);
        assert_eq!(rows[1].top() - rows[0].bottom(), px(18.));
        assert_eq!(rows[2].top() - rows[1].bottom(), px(8.));
        assert_eq!(rows[3].top() - rows[2].bottom(), px(18.));
        assert_eq!(rows[3].left() - rows[2].left(), px(10.));
        assert_eq!(rows[3].left(), rows[4].left());
        assert_eq!(rows[4].bottom(), rows[5].top());
        assert_eq!(rows[6].top() - rows[5].bottom(), px(10.));
        let selection = editor.selection_bounds_for_range(0..53, bounds, window, cx);
        assert_eq!(selection.len(), rows.len());
        for (selected, row) in selection.iter().zip(rows) {
            assert_eq!(selected.top(), row.top());
            assert_eq!(selected.size.height, row.size.height);
        }
        assert_eq!(
            editor.character_index_for_point(
                point(px(130.), rows[0].bottom() + px(3.)),
                window,
                cx
            ),
            Some(0)
        );
        let near_heading = point(px(130.), rows[1].top() - px(3.));
        assert_eq!(
            editor.character_index_for_point(near_heading, window, cx),
            Some(6)
        );
        near_heading
    });
    cx.simulate_click(midpoint, Modifiers::none());
    assert_eq!(head(&view, cx), 6);
    for (keys, offset) in [("down", 24), ("down", 29), ("down", 35), ("up up up", 6)] {
        cx.simulate_keystrokes(keys);
        assert_eq!(head(&view, cx), offset);
    }
}

pub(super) fn wrapped_mixed_sizes_keep_source_positions(cx: &mut TestAppContext) {
    let text = "# A `small` styled heading with `more code` and words";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(183.), px(350.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let rect = |editor: &mut Editor,
                    window: &mut gpui::Window,
                    cx: &mut gpui::Context<Editor>,
                    start,
                    end| {
            editor
                .bounds_for_range(start..end, bounds, window, cx)
                .unwrap()
        };
        let first = rect(editor, window, cx, 0, 0);
        let tick = rect(editor, window, cx, 4, 4);
        let after_tick = rect(editor, window, cx, 5, 5);
        let mono = editor.theme().fonts.code.clone();
        let advance = cx.text_system().layout_width(
            cx.text_system().resolve_font(&mono.font),
            mono.size,
            '`',
        );
        assert!((after_tick.left() - tick.left() - advance).abs() < px(0.01));
        let last = rect(editor, window, cx, text.len(), text.len());
        assert!(last.top() > first.top());
        let point = point(last.right(), last.top() + last.size.height / 2.);
        assert_eq!(
            editor.character_index_for_point(point, window, cx),
            Some(text.len())
        );
    });
}

pub(super) fn wrapped_code_rows_keep_the_band_indent(cx: &mut TestAppContext) {
    let text = format!("```rs\n{}\n```", "let x = 1; ".repeat(6));
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(&text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(212.), px(330.)));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    assert_eq!(head(&view, cx), 6);
    let first = caret(&view, cx);
    assert_eq!(first.x, px(43.));
    cx.simulate_keystrokes("down");
    let second = caret(&view, cx);
    let offset = head(&view, cx);
    assert!(offset > 6 && offset < text.len() - 4);
    assert_eq!(second.x, first.x);
    assert!(second.y > first.y);
    cx.simulate_click(second + point(px(-5.), px(5.)), Modifiers::none());
    assert_eq!(head(&view, cx), offset);
    view.update_in(cx, |editor, window, cx| {
        let rects =
            editor.selection_bounds_for_range(6..text.len() - 4, window.bounds(), window, cx);
        assert!(rects.len() > 1);
        assert!(rects.iter().all(|row| row.left() == first.x));
    });
}

pub(super) fn task_marker_falls_back_inside_the_gutter(cx: &mut TestAppContext) {
    let source = "body\n- [x] task\n1. [x] ordered";
    let (view, cx) = open(cx, source, 480., 240.);
    let check = |line: &str, cx: &mut gpui::VisualTestContext| {
        view.update_in(cx, |editor, window, cx| {
            let at = source.find(line).unwrap();
            let row = editor
                .bounds_for_range(at..at, window.bounds(), window, cx)
                .unwrap();
            let scale = window.scale_factor();
            let disc = window
                .painted_quads()
                .into_iter()
                .find(|quad| {
                    quad.background == editor.palette().muted.into()
                        && quad.corner_radii.top_left.0 > 0.
                        && px(quad.bounds.center().y.0 / scale) >= row.top()
                        && px(quad.bounds.center().y.0 / scale) < row.bottom()
                })
                .unwrap();
            let body = editor
                .bounds_for_range(0..0, window.bounds(), window, cx)
                .unwrap();
            assert!(px(disc.bounds.left().0 / scale) >= body.left());
            assert!(px(disc.bounds.right().0 / scale) <= row.left());
            row
        })
    };
    for marker in ["", "DONE"] {
        view.update_in(cx, |editor, _, cx| {
            let mut theme = editor.theme().clone();
            theme.task.done_marker = marker.into();
            editor.set_theme(theme, cx);
        });
        cx.run_until_parked();
        let _ = check("task", cx);
        let _ = check("ordered", cx);
    }
}

pub(super) fn preview_list_columns_and_rule_height(cx: &mut TestAppContext) {
    let text = "body\n- item\n- [x] task\n1. ordered\n> quoted\n\n---\nend";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(480.), px(300.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let mut rect = |needle: &str| {
            let at = text.find(needle).unwrap();
            editor.bounds_for_range(at..at, bounds, window, cx).unwrap()
        };
        let body = rect("body");
        let bullet = rect("item");
        let task = rect("task");
        let ordered = rect("ordered");
        let quote = rect("quoted");
        let rule = rect("---");
        let dash = &editor.theme().fonts.unordered_marker;
        let width = window
            .text_system()
            .shape_line(
                "- ".into(),
                dash.size,
                &[TextRun {
                    len: 2,
                    font: dash.font.clone(),
                    ..Default::default()
                }],
                None,
            )
            .width;
        let inset = (width + px(4.)) * 0.77;
        assert!((bullet.left() - body.left() - inset).abs() < px(0.01));
        assert_eq!(bullet.left(), task.left());
        assert_eq!(bullet.left(), quote.left());
        assert!(ordered.left() >= bullet.left());
        let number = &editor.theme().fonts.ordered_list_number;
        let number = window
            .text_system()
            .shape_line(
                "1. ".into(),
                number.size,
                &[TextRun {
                    len: 3,
                    font: number.font.clone(),
                    ..Default::default()
                }],
                None,
            )
            .width;
        assert!((ordered.left() - body.left() - number.max(inset)).abs() < px(0.01));
        assert_eq!(rule.size.height, px(24.));
    });
}

pub(super) fn preview_list_and_rule_quads(cx: &mut TestAppContext) {
    let text = "body\n- bullet\n- [ ] unchecked\n- [x] checked\n\n---\nend";
    let (view, cx) = open(cx, text, 480., 300.);
    view.update_in(cx, |editor, window, cx| {
        let palette = editor.palette();
        let bounds = window.bounds();
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let mut row = |needle: &str| {
            let at = text.find(needle).unwrap();
            editor.bounds_for_range(at..at, bounds, window, cx).unwrap()
        };
        let radius = 16. * 0.2015 * scale;
        for (needle, fill, border) in [
            ("bullet", Some(palette.primary), 0.),
            ("unchecked", None, 1.5),
        ] {
            let row = row(needle);
            let quad = quads
                .iter()
                .find(|quad| {
                    quad.bounds.top().0 >= row.top().as_f32() * scale
                        && quad.bounds.bottom().0 <= row.bottom().as_f32() * scale
                        && quad.corner_radii.top_left.0 == radius
                })
                .unwrap();
            assert!((quad.bounds.size.width.0 - 2. * radius).abs() <= 1.);
            assert!((quad.bounds.size.height.0 - 2. * radius).abs() <= 1.);
            assert!(
                quad.bounds.left().0 < row.left().as_f32() * scale,
                "{needle}: {:?}, {row:?}",
                quad.bounds
            );
            let widths = &quad.border_widths;
            for width in [widths.top, widths.right, widths.bottom, widths.left] {
                assert_eq!(width, px(border).scale(scale));
            }
            assert_eq!(
                quad.background,
                fill.unwrap_or(gpui::transparent_black()).into()
            );
            if fill.is_none() {
                assert_eq!(quad.border_color, palette.primary);
            }
        }
        let checked = row(" checked");
        assert!(!quads.iter().any(|quad| {
            quad.background == palette.muted.into()
                && quad.corner_radii.top_left.0 == radius
                && quad.bounds.top().0 >= checked.top().as_f32() * scale
                && quad.bounds.bottom().0 <= checked.bottom().as_f32() * scale
        }));
        let body = row("body");
        let rule = row("---");
        let quad = quads
            .iter()
            .find(|quad| quad.background == palette.muted.opacity(0.35).into())
            .unwrap();
        assert_eq!(quad.bounds.top().0, rule.center().y.as_f32() * scale);
        assert_eq!(quad.bounds.left().0, body.left().as_f32() * scale);
        assert_eq!(quad.bounds.size.height.0, scale);
        assert_eq!(
            quad.bounds.size.width.0,
            (480. - 2. * body.left().as_f32()) * scale
        );
    });
}

pub(super) fn code_band_corner_quads(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "body\n```rs\ncode\n```\nend", 480., 300.);
    view.update_in(cx, |editor, window, _| {
        let color = editor.palette().code_background.into();
        let radius = 4. * window.scale_factor();
        let mut bands = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == color)
            .collect::<Vec<_>>();
        bands.sort_by(|a, b| {
            a.bounds.top().cmp(&b.bounds.top()).then_with(|| {
                b.corner_radii
                    .top_left
                    .0
                    .max(b.corner_radii.bottom_left.0)
                    .total_cmp(&a.corner_radii.top_left.0.max(a.corner_radii.bottom_left.0))
            })
        });
        bands.dedup_by_key(|quad| quad.bounds);
        assert_eq!(bands.len(), 3);
        for (band, (top, bottom)) in bands.iter().zip([(radius, 0.), (0., 0.), (0., radius)]) {
            assert_eq!(band.corner_radii.top_left.0, top);
            assert_eq!(band.corner_radii.top_right.0, top);
            assert_eq!(band.corner_radii.bottom_left.0, bottom);
            assert_eq!(band.corner_radii.bottom_right.0, bottom);
        }
    });
}

pub(super) fn wrapped_list_reserves_only_the_first_row(cx: &mut TestAppContext) {
    let text = format!(
        "body\n- item {}\n1. [x] task {}\n> quote {}",
        "word ".repeat(6),
        "word ".repeat(6),
        "word ".repeat(6)
    );
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(&text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(185.), px(440.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let baseline = editor
            .bounds_for_range(0..0, bounds, window, cx)
            .unwrap()
            .left();
        let advance = |text: &str, role: &FontRole| {
            window
                .text_system()
                .shape_line(
                    text.to_owned().into(),
                    role.size,
                    &[TextRun {
                        len: text.len(),
                        font: role.font.clone(),
                        ..Default::default()
                    }],
                    None,
                )
                .width
        };
        let inset = (advance("- ", &editor.theme().fonts.unordered_marker) + px(4.)) * 0.77;
        let number = advance("1. ", &editor.theme().fonts.ordered_list_number).max(inset);
        for (needle, first, continuation) in [
            ("item", inset, px(0.)),
            ("task", number + inset, px(0.)),
            ("quote", inset, inset),
        ] {
            let start = text.find(needle).unwrap();
            let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
            let rows = editor.selection_bounds_for_range(start..end, bounds, window, cx);
            assert!(rows.len() > 1);
            assert!(
                (rows[0].left() - baseline - first).abs() < px(0.02),
                "{needle}"
            );
            assert!(
                rows[1..]
                    .iter()
                    .all(|row| (row.left() - baseline - continuation).abs() < px(0.02)),
                "{needle}"
            );
        }
    });
}

pub(super) fn chip_appearances_are_independently_configurable(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("body\n#Reading `code`", EditorTheme::standard(cx), cx)
    });
    cx.run_until_parked();
    let verify = |view: &Entity<Editor>,
                  cx: &mut VisualTestContext,
                  opacity,
                  tag: (f32, f32, f32),
                  code: (f32, f32, f32)| {
        view.update_in(cx, |editor, window, cx| {
            let bounds = window.bounds();
            let scale = window.scale_factor();
            let palette = editor.palette();
            let quads = window.painted_quads();
            for (range, color, (radius, padding, inset)) in [
                (5..13, palette.primary.opacity(opacity), tag),
                (15..19, palette.code_background, code),
            ] {
                let text = editor.bounds_for_range(range, bounds, window, cx).unwrap();
                let quad = quads
                    .iter()
                    .find(|quad| {
                        quad.background == color.into()
                            && quad.corner_radii.top_left.0 == radius * scale
                    })
                    .unwrap();
                assert!(
                    (quad.bounds.left().0 / scale - text.left().as_f32() + padding).abs() <= 0.5
                );
                assert!(
                    (quad.bounds.size.width.0 / scale - text.size.width.as_f32() - 2. * padding)
                        .abs()
                        <= 0.5
                );
                assert!(
                    (quad.bounds.size.height.0 / scale - text.size.height.as_f32()
                        + editor.theme().line_spacing.as_f32()
                        + inset)
                        .abs()
                        <= 0.5
                );
            }
        });
    };
    verify(&view, cx, 0.14, (2., 1., 3.), (2., 1., 3.));
    view.update_in(cx, |editor, _, cx| {
        let mut theme = editor.theme().clone();
        theme.tag_chip.opacity = 0.27;
        theme.tag_chip.geometry.corner_radius = px(6.);
        theme.tag_chip.geometry.horizontal_padding = px(7.);
        theme.tag_chip.geometry.height_inset = px(6.);
        theme.inline_code_chip.corner_radius = px(1.);
        theme.inline_code_chip.horizontal_padding = px(5.);
        theme.inline_code_chip.height_inset = px(2.);
        editor.set_theme(theme, cx);
    });
    cx.run_until_parked();
    verify(&view, cx, 0.27, (6., 7., 6.), (1., 5., 2.));
}

pub(super) fn preview_draws_joined_quote_bars_and_wrapped_chips(cx: &mut TestAppContext) {
    let tag = format!("#{}", "日本語".repeat(8));
    let code = "www".repeat(12);
    let text = format!("body\n> first\nlazy\n> third\n\n{tag}\n`{code}`");
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new(&text, EditorTheme::standard(cx), cx);
        editor.set_tag_colour_provider(Some(Box::new(|_| gpui::rgb(0xa065e7).into())), cx);
        editor
    });
    cx.simulate_resize(size(px(205.), px(530.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let palette = editor.palette();
        let muted = palette.muted.opacity(0.5).into();
        let tag_color = gpui::Hsla::from(gpui::rgb(0xa065e7)).opacity(0.14).into();
        let code_color = palette.code_background.into();
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let mut bars = quads
            .iter()
            .filter(|quad| quad.background == muted)
            .collect::<Vec<_>>();
        bars.sort_by(|a, b| {
            a.bounds.top().0.total_cmp(&b.bounds.top().0).then_with(|| {
                b.corner_radii
                    .top_left
                    .0
                    .max(b.corner_radii.bottom_left.0)
                    .total_cmp(&a.corner_radii.top_left.0.max(a.corner_radii.bottom_left.0))
            })
        });
        bars.dedup_by_key(|quad| quad.bounds);
        assert_eq!(bars.len(), 3);
        assert!(bars.iter().all(|bar| bar.bounds.size.width.0 == 3. * scale));
        assert_eq!(bars[0].bounds.bottom(), bars[1].bounds.top());
        assert_eq!(bars[1].bounds.bottom(), bars[2].bounds.top());
        assert_eq!(bars[0].corner_radii.bottom_left.0, 0.);
        assert_eq!(bars[2].corner_radii.bottom_left.0, 1.5 * scale);
        let window_bounds = window.bounds();
        for (needle, color) in [(&tag, tag_color), (&code, code_color)] {
            let at = text.find(needle).unwrap();
            let chars = text[..at].encode_utf16().count();
            let rects = editor.selection_bounds_for_range(
                chars..chars + needle.encode_utf16().count(),
                window_bounds,
                window,
                cx,
            );
            let mut chips = quads
                .iter()
                .filter(|quad| quad.background == color)
                .collect::<Vec<_>>();
            chips.sort_by(|a, b| a.bounds.top().0.total_cmp(&b.bounds.top().0));
            chips.dedup_by_key(|quad| quad.bounds);
            assert!(rects.len() > 1);
            assert_eq!(chips.len(), rects.len());
            for (chip, rect) in chips.into_iter().zip(rects) {
                assert!((chip.bounds.left().0 + scale - rect.left().as_f32() * scale).abs() <= 1.);
                let expected_height =
                    (rect.size.height - editor.theme().line_spacing - px(3.)).as_f32() * scale;
                assert!((chip.bounds.size.height.0 - expected_height).abs() <= 1.);
            }
        }
        let at = text.find("lazy").unwrap();
        editor.set_selected_text_range(at..at, window, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, _| {
        let scale = window.scale_factor();
        let color = editor.palette().muted.opacity(0.5).into();
        let mut bars = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == color && quad.corner_radii.top_left.0 > 0.)
            .collect::<Vec<_>>();
        bars.sort_by(|a, b| a.bounds.top().0.total_cmp(&b.bounds.top().0));
        bars.dedup_by_key(|quad| quad.bounds);
        assert_eq!(bars.len(), 2);
        assert!(
            bars.iter()
                .all(|bar| bar.corner_radii.top_left.0 == 1.5 * scale
                    && bar.corner_radii.bottom_left.0 == 1.5 * scale)
        );
    });
}

pub(super) fn equal_code_band_padding(cx: &mut TestAppContext) {
    for (language, closed, padding) in [
        ("rs", true, 10.),
        ("", true, 10.),
        ("", false, 10.),
        ("rs", true, 17.),
    ] {
        let text = format!(
            "intro\n```{language}\n{}{}",
            "x".repeat(42),
            if closed { "\n```\nafter" } else { "" }
        );
        let body = text.find('x').unwrap();
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut theme = EditorTheme::standard(cx);
            theme.code_block.padding = px(padding);
            Editor::new(&text, theme, cx)
        });
        cx.simulate_resize(size(px(300.), px(380.)));
        cx.run_until_parked();
        let assert_padding = |cx: &mut VisualTestContext, active: bool| {
            view.update_in(cx, |editor, window, cx| {
                let bounds = window.bounds();
                let x = editor.palette().code_background.into();
                let quads = window.painted_quads();
                let mut bands = quads
                    .iter()
                    .filter(|quad| quad.background == x)
                    .map(|quad| quad.bounds)
                    .collect::<Vec<_>>();
                bands.sort_by_key(|bounds| bounds.top());
                let scale = window.scale_factor();
                let top = px(bands.first().unwrap().top().0 / scale);
                let bottom = px(bands.last().unwrap().bottom().0 / scale);
                let left = px(bands[0].left().0 / scale);
                let width = px(bands[0].size.width.0 / scale);
                let label = if active {
                    6
                } else if language.is_empty() {
                    body
                } else {
                    9
                };
                let first = editor
                    .bounds_for_range(label..label, bounds, window, cx)
                    .unwrap();
                let left_code = editor
                    .bounds_for_range(body..body, bounds, window, cx)
                    .unwrap();
                let row_height = left_code.size.height;
                let last = if active && closed {
                    body + 43
                } else {
                    body + 41
                };
                let end = editor
                    .bounds_for_range(last..last, bounds, window, cx)
                    .unwrap();
                let previous = editor.bounds_for_range(0..0, bounds, window, cx).unwrap();
                assert_eq!(top - previous.bottom(), px(8.));
                assert_eq!(first.top() - top, px(padding));
                assert_eq!(bottom - end.bottom(), px(padding));
                assert_eq!(left_code.left() - left, px(padding));
                let mono = &editor.theme().fonts.code;
                let sys = window.text_system();
                let advance = sys.layout_width(sys.resolve_font(&mono.font), mono.size, 'x');
                let per_row = ((width - px(padding * 2.)) / advance).floor() as usize;
                assert!(per_row < 42);
                let last_on_row = editor
                    .bounds_for_range(body + per_row - 1..body + per_row - 1, bounds, window, cx)
                    .unwrap();
                let wrap = editor
                    .bounds_for_range(body + per_row..body + per_row, bounds, window, cx)
                    .unwrap();
                assert_eq!(last_on_row.top(), left_code.top());
                assert_eq!(wrap.left() - left, px(padding));
                assert_eq!(wrap.top() - left_code.top(), row_height);
                (left, width, bottom - top, row_height)
            })
        };
        let rendered = assert_padding(cx, false);
        view.update_in(cx, |editor, window, cx| {
            editor.set_selected_text_range(body..body, window, cx)
        });
        cx.run_until_parked();
        let raw = assert_padding(cx, true);
        assert_eq!((rendered.0, rendered.1), (raw.0, raw.1));
        let visible_fences = usize::from(language.is_empty()) + usize::from(closed);
        assert_eq!(raw.2 - rendered.2, raw.3 * visible_fences);
    }
}
