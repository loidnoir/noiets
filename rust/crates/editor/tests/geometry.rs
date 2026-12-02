use editor::{Editor, EditorTheme, FontRole, PreviewOptions, init};
use gpui::{
    ClipboardItem, Entity, EntityInputHandler, Focusable, FontFallbacks, FontWeight, Modifiers,
    MouseButton, MouseDownEvent, Pixels, PlatformTextSystem, Point, ScrollDelta, ScrollEvent,
    TestAppContext, TestDispatcher, TextRun, VisualTestContext, WindowTextSystem, point, px, size,
};
use std::sync::Arc;

fn main() {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text_system.clone());
    cx.update(init);
    font_roles_resolve(&mut cx, text_system.as_ref());
    let checks = [
        wrapped_navigation,
        mouse_selection_and_scrolling,
        tab_has_visual_width,
        wrap_geometry_can_handle_mixed_direction_text,
        click_then_paste_finishes_composition,
        drag_reaches_outside_editor,
        reflow_follows_only_a_visible_caret,
        reflow_resets_vertical_goal,
        centred_column_geometry,
        styled_block_geometry,
        wrapped_mixed_sizes_keep_source_positions,
        wrapped_code_rows_keep_the_band_indent,
        drag_clamps_to_visible_rows_across_spacing,
        click_and_navigation_enter_the_rendered_character,
        preview_list_columns_and_rule_height,
        wrapped_list_reserves_only_the_first_row,
        chip_appearance_is_shared_and_theme_configurable,
        preview_draws_joined_quote_bars_and_wrapped_chips,
        hidden_caret_edges_survive_edit_and_undo,
        hidden_selection_endpoints_and_newline,
        drag_reveal_does_not_reverse_selection,
    ];
    for check in checks {
        check(&mut cx);
    }
    println!("{} geometry checks passed", checks.len() + 1);
}

fn font_roles_resolve(cx: &mut TestAppContext, platform: &dyn PlatformTextSystem) {
    let theme = cx.update(|cx| EditorTheme::standard(cx));
    let text_system = WindowTextSystem::new(cx.text_system().clone());
    let shape = |role: &FontRole, text: &str| {
        text_system.shape_line(
            text.to_owned().into(),
            role.size,
            &[TextRun {
                len: text.len(),
                font: role.font.clone(),
                ..Default::default()
            }],
            None,
        )
    };
    let fonts = &theme.fonts;
    let body = platform.font_id(&fonts.body.font).unwrap();
    let expected_family = if platform
        .all_font_names()
        .iter()
        .any(|name| name == "SF Pro")
    {
        "SF Pro"
    } else {
        ".SystemUIFont"
    };
    assert_eq!(fonts.body.font.family.as_str(), expected_family);
    let metrics = platform.font_metrics(body);
    let natural = (metrics.ascent(fonts.body.size)
        + metrics.descent(fonts.body.size).abs()
        + metrics.line_gap(fonts.body.size))
    .ceil();
    assert_eq!(theme.body_line_height(cx.text_system()), natural + px(3.5));
    assert_eq!(fonts.quote.font.family.as_str(), "Libron");
    let mut libron_faces = Vec::new();
    for font in [
        fonts.quote.font.clone(),
        fonts.quote.font.clone().bold(),
        fonts.quote.font.clone().italic(),
        fonts.quote.font.clone().bold().italic(),
    ] {
        let role = FontRole {
            font,
            size: px(17.),
        };
        let expected = platform.font_id(&role.font).unwrap();
        assert!(!libron_faces.contains(&expected));
        libron_faces.push(expected);
        assert_eq!(shape(&role, "Quote").font_id_for_index(0), Some(expected));
    }
    let mono = platform.font_id(&fonts.code.font).unwrap();
    assert_eq!(shape(&fonts.code, "i").font_id_for_index(0), Some(mono));
    assert_eq!(shape(&fonts.code, "i").width, shape(&fonts.code, "m").width);
    assert_ne!(shape(&fonts.body, "i").width, shape(&fonts.body, "m").width);

    for role in [
        &fonts.body,
        &fonts.quote,
        &fonts.ordered_list_number,
        &fonts.headings[2].font,
        &fonts.unordered_marker,
    ] {
        let primary = platform.font_id(&role.font).unwrap();
        let line = shape(role, "Latin Հա ﬓ text");
        assert_eq!(line.font_id_for_index(0), Some(primary));
        for (index, ch) in line
            .text
            .char_indices()
            .filter(|(_, ch)| ['Հ', 'ա', 'ﬓ'].contains(ch))
        {
            let id = line.font_id_for_index(index).unwrap();
            assert_ne!(id, primary);
            assert!(
                platform
                    .glyph_for_char(id, ch)
                    .is_some_and(|glyph| glyph.0 != 0)
            );
        }
        assert!(
            line.runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .all(|glyph| glyph.id.0 != 0)
        );
    }

    let sf_armenian_installed = platform
        .all_font_names()
        .iter()
        .any(|name| name == "SF Armenian");
    let weights = [
        FontWeight::NORMAL,
        FontWeight::MEDIUM,
        FontWeight::SEMIBOLD,
        FontWeight::BOLD,
    ];
    let montserrat_faces = weights.map(|weight| {
        let mut montserrat = gpui::font("Montserrat arm");
        montserrat.weight = weight;
        platform.font_id(&montserrat).unwrap()
    });
    assert_eq!(
        montserrat_faces
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        4
    );
    for weight in weights {
        let mut role = fonts.body.clone();
        role.font.weight = weight;
        let preferred = shape(&role, "Հայ").font_id_for_index(0).unwrap();
        if sf_armenian_installed {
            role.font.fallbacks = Some(FontFallbacks(Arc::new(vec!["SF Armenian".into()])));
            assert_eq!(shape(&role, "Հայ").font_id_for_index(0), Some(preferred));
            assert!(!montserrat_faces.contains(&preferred));
        } else {
            assert!(montserrat_faces.contains(&preferred));
        }
        role.font.fallbacks = Some(FontFallbacks(Arc::new(vec!["Montserrat arm".into()])));
        let line = shape(&role, "Հայ ﬓ");
        let fallback = line.font_id_for_index(0).unwrap();
        assert!(montserrat_faces.contains(&fallback));
        if weight == FontWeight::NORMAL {
            assert_eq!(fallback, montserrat_faces[0]);
        }
        assert!(
            line.runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .all(|glyph| glyph.id.0 != 0)
        );
    }
}

fn open<'a>(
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

fn centred_column_geometry(cx: &mut TestAppContext) {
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

fn styled_block_geometry(cx: &mut TestAppContext) {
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
        assert_eq!(rows[3].top() - rows[2].bottom(), px(20.));
        assert_eq!(rows[3].left() - rows[2].left(), px(10.));
        assert_eq!(rows[3].left(), rows[4].left());
        assert_eq!(rows[4].bottom(), rows[5].top());
        assert_eq!(rows[5].bottom(), rows[6].top());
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

fn wrapped_mixed_sizes_keep_source_positions(cx: &mut TestAppContext) {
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

fn wrapped_code_rows_keep_the_band_indent(cx: &mut TestAppContext) {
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

fn drag_clamps_to_visible_rows_across_spacing(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("intro\n# heading\nlast", EditorTheme::standard(cx), cx)
    });
    cx.simulate_resize(size(px(240.), px(92.)));
    cx.run_until_parked();
    let start = point(px(28.), px(35.));
    let outside = point(px(260.), px(110.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core().selected_text()),
        "intro"
    );
}

fn click_and_navigation_enter_the_rendered_character(cx: &mut TestAppContext) {
    let text = "wide body\n# Hello heading\nsecond body";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(560.), px(260.)));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    let (click, visible_start) = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let visible_start = editor.bounds_for_range(12..12, bounds, window, cx).unwrap();
        assert_eq!(visible_start.left(), px(33.));
        assert!(
            editor
                .selection_bounds_for_range(10..12, bounds, window, cx)
                .is_empty()
        );
        let h = editor.bounds_for_range(13..13, bounds, window, cx).unwrap();
        let click = point(h.left(), h.top() + h.size.height / 2.);
        assert_eq!(
            editor.character_index_for_point(click, window, cx),
            Some(13)
        );
        (click, visible_start)
    });
    cx.simulate_click(click, Modifiers::none());
    assert_eq!(head(&view, cx), 13);
    assert!(caret(&view, cx).x > click.x);
    cx.simulate_keystrokes("cmd-up down");
    assert_eq!(head(&view, cx), 12);
    assert!(caret(&view, cx).x > visible_start.left());
    cx.simulate_keystrokes("down up up");
    assert_eq!(head(&view, cx), 0);
}

fn preview_list_columns_and_rule_height(cx: &mut TestAppContext) {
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

fn wrapped_list_reserves_only_the_first_row(cx: &mut TestAppContext) {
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

fn chip_appearance_is_shared_and_theme_configurable(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("body\n#Reading `code`", EditorTheme::standard(cx), cx)
    });
    cx.run_until_parked();
    let verify = |view: &Entity<Editor>,
                  cx: &mut VisualTestContext,
                  opacity,
                  radius: f32,
                  padding: f32,
                  inset: f32| {
        view.update_in(cx, |editor, window, cx| {
            let bounds = window.bounds();
            let scale = window.scale_factor();
            let palette = editor.palette();
            let quads = window.painted_quads();
            for (range, color) in [
                (5..13, palette.primary.opacity(opacity)),
                (15..19, palette.code_background),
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
    verify(&view, cx, 0.14, 4., 2., 3.);
    view.update_in(cx, |editor, _, cx| {
        let mut theme = editor.theme().clone();
        theme.chips.tag_opacity = 0.27;
        theme.chips.corner_radius = px(6.);
        theme.chips.horizontal_padding = px(7.);
        theme.chips.height_inset = px(6.);
        editor.set_theme(theme, cx);
    });
    cx.run_until_parked();
    verify(&view, cx, 0.27, 6., 7., 6.);
}

fn preview_draws_joined_quote_bars_and_wrapped_chips(cx: &mut TestAppContext) {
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
                assert!(
                    (chip.bounds.left().0 + 2. * scale - rect.left().as_f32() * scale).abs() <= 1.
                );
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

fn hidden_caret_edges_survive_edit_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new("**é** z", EditorTheme::standard(cx), cx);
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
        editor
    });
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("right right");
    assert_eq!(head(&view, cx), 6);
    cx.simulate_keystrokes("left");
    assert_eq!(head(&view, cx), 4);
    cx.simulate_input("x");
    assert_eq!(head(&view, cx), 5);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(head(&view, cx), 4);
    let rect = caret(&view, cx);
    cx.simulate_click(rect + point(px(-1.), px(6.)), Modifiers::none());
    assert!(matches!(head(&view, cx), 4 | 6));
}

fn hidden_selection_endpoints_and_newline(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new("# abc\nb", EditorTheme::standard(cx), cx);
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
        editor
    });
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        editor.set_selected_text_range(2..2, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("shift-left");
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core().selected_text()),
        "# "
    );
    cx.simulate_keystrokes("backspace");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "abc\nb");
    cx.simulate_keystrokes("cmd-z");
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        editor.set_selected_text_range(1..3, window, cx);
        assert_eq!(editor.core().selection().range(), 0..3);
        let selection = editor.selection_bounds_for_range(5..6, bounds, window, cx);
        assert_eq!(selection.len(), 1);
        assert!(selection[0].size.width > px(0.));
        let ime = editor.bounds_for_range(5..6, bounds, window, cx).unwrap();
        assert_eq!(ime.origin, selection[0].origin);
        assert_eq!(ime.size.height, selection[0].size.height);
        assert!((ime.size.width - selection[0].size.width).abs() < px(0.001));
    });
}

fn drag_reveal_does_not_reverse_selection(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("body\n###### Heading", EditorTheme::standard(cx), cx)
    });
    cx.run_until_parked();
    let (start, target) = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let body = editor.bounds_for_range(0..0, bounds, window, cx).unwrap();
        let heading = editor.bounds_for_range(13..13, bounds, window, cx).unwrap();
        (
            body.origin + point(px(0.), px(5.)),
            heading.origin + point(px(0.), px(5.)),
        )
    });
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    assert_eq!(head(&view, cx), 13);
    cx.simulate_mouse_move(
        target + point(px(1.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(head(&view, cx), 13);
    cx.simulate_mouse_up(
        target + point(px(1.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(head(&view, cx), 13);
}

fn caret(view: &Entity<Editor>, cx: &mut VisualTestContext) -> Point<Pixels> {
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

fn head(view: &Entity<Editor>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |editor, _| editor.core().selection().head)
}

fn wrapped_navigation(cx: &mut TestAppContext) {
    let (view, cx) = open(
        cx,
        "abcdefghijklmnopqrstuvwxyz\nq\nABCDEFGHIJKLMNOPQRSTUVWXYZ",
        112.,
        240.,
    );
    cx.simulate_keystrokes("right right right");
    let first = caret(&view, cx);
    let mut offset = 3;
    for _ in 0..2 {
        cx.simulate_keystrokes("down");
        let next = caret(&view, cx);
        assert!((first.x - next.x).abs() < px(0.5));
        let next_offset = head(&view, cx);
        assert!(next_offset > offset && next_offset < 26);
        offset = next_offset;
    }
    cx.simulate_keystrokes("down");
    assert_eq!(head(&view, cx), 28);
    assert!(caret(&view, cx).x < first.x);
    cx.simulate_keystrokes("down");
    assert_eq!(head(&view, cx), 32);
    assert!((caret(&view, cx).x - first.x).abs() < px(0.5));
    cx.simulate_keystrokes("up up up up");
    assert_eq!(head(&view, cx), 3);
    assert_eq!(caret(&view, cx), first);

    cx.simulate_keystrokes("down");
    let second = caret(&view, cx);
    assert_eq!(second.y - first.y, px(24.));
    cx.simulate_keystrokes("cmd-left");
    let row_start = head(&view, cx);
    assert!(row_start > 0);
    assert_eq!(caret(&view, cx).y, second.y);
    cx.simulate_keystrokes("cmd-shift-right");
    let selection = view.read_with(cx, |editor, _| editor.core().selection());
    assert_eq!(selection.anchor, row_start);
    assert!(selection.head > row_start && selection.head < 26);
    assert_eq!(caret(&view, cx).y, second.y);
    cx.simulate_keystrokes("cmd-left");
    assert_eq!(head(&view, cx), row_start);
}

fn mouse_selection_and_scrolling(cx: &mut TestAppContext) {
    let text = "one two three\nlast row\n".repeat(24);
    let (view, cx) = open(cx, &text, 220., 112.);
    cx.simulate_keystrokes("right right right right right");
    let word = caret(&view, cx) + point(px(0.), px(10.));
    cx.simulate_keystrokes("cmd-up");
    let start = caret(&view, cx) + point(px(0.), px(10.));
    cx.simulate_click(word, Modifiers::none());
    assert_eq!(head(&view, cx), 5);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(word, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(word, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core().selected_text()),
        "one t"
    );
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: word,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(word, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core().selected_text()),
        "two"
    );

    cx.simulate_keystrokes("cmd-down");
    assert_eq!(head(&view, cx), text.len());
    let bottom = caret(&view, cx);
    assert_eq!(bottom.y, px(80.));
    cx.simulate_event(ScrollEvent {
        position: word,
        delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
        ..Default::default()
    });
    assert_eq!(caret(&view, cx), bottom);
    cx.simulate_event(ScrollEvent {
        position: word,
        delta: ScrollDelta::Lines(point(0., 10_000.)),
        ..Default::default()
    });
    cx.simulate_click(start, Modifiers::none());
    assert_eq!(head(&view, cx), 0);
    assert_eq!(caret(&view, cx).y, px(8.));
}

fn tab_has_visual_width(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "x\tx", 220., 112.);
    cx.simulate_keystrokes("right");
    let left = caret(&view, cx);
    cx.simulate_keystrokes("right");
    let right = caret(&view, cx);
    assert_eq!(head(&view, cx), 2);
    assert!(right.x - left.x > px(16.));
}

fn wrap_geometry_can_handle_mixed_direction_text(cx: &mut TestAppContext) {
    let text = "abc אבגדהוזחטיכלמנסעפצקרשת 漢字 abc";
    let (view, cx) = open(cx, text, 68., 300.);
    for y in [20., 44., 68., 92., 116., 140., 164.] {
        cx.simulate_click(point(px(30.), px(y)), Modifiers::none());
        assert!(text.is_char_boundary(head(&view, cx)));
    }
    cx.simulate_keystrokes("cmd-up down down down up shift-down backspace");
    assert!(view.read_with(cx, |editor, _| editor.text().len()) < text.len());
}

fn click_then_paste_finishes_composition(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "ab", 240., 112.);
    view.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
        cx.write_to_clipboard(ClipboardItem::new_string("X".into()));
    });
    cx.simulate_click(point(px(190.), px(16.)), Modifiers::none());
    cx.simulate_keystrokes("cmd-v");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "仮abX");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "仮ab");
}

fn reflow_follows_only_a_visible_caret(cx: &mut TestAppContext) {
    let text = "w".repeat(70);
    let (view, cx) = open(cx, &text, 800., 112.);
    cx.simulate_keystrokes("cmd-down");
    assert_eq!(caret(&view, cx).y, px(8.));
    cx.simulate_resize(size(px(104.), px(112.)));
    cx.run_until_parked();
    assert_eq!(caret(&view, cx).y, px(80.));

    cx.simulate_event(ScrollEvent {
        position: point(px(20.), px(20.)),
        delta: ScrollDelta::Lines(point(0., 100.)),
        ..Default::default()
    });
    cx.simulate_resize(size(px(96.), px(112.)));
    cx.run_until_parked();
    assert!(caret(&view, cx).y > px(112.));
}

fn reflow_resets_vertical_goal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "abcdefghij\nq\nABCDEFGHIJ", 240., 160.);
    cx.simulate_keystrokes("alt-right down");
    assert_eq!(head(&view, cx), 12);
    cx.simulate_resize(size(px(180.), px(160.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    assert_eq!(head(&view, cx), 14);
}

fn drag_reaches_outside_editor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "one two\nlast row\nmore", 180., 64.);
    let start = point(px(8.), px(20.));
    let outside = point(px(220.), px(90.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core().selected_text()),
        "one two\nlast row"
    );
    cx.simulate_mouse_move(start, MouseButton::Left, Modifiers::none());
    assert_eq!(head(&view, cx), 16);
}
