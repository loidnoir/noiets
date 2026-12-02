use super::*;
use crate::layout::LayoutStyle;
use gpui::{EntityInputHandler, FontWeight, Rgba, TestAppContext, WindowAppearance};
use gpui::{point, size};

fn raw_editor(text: &str, cx: &mut Context<Editor>) -> Editor {
    let mut editor = Editor::new(text, EditorTheme::standard(cx), cx);
    editor.set_preview_options(
        PreviewOptions {
            live_preview_enabled: false,
            always_preview: false,
        },
        cx,
    );
    editor
}

#[gpui::test]
fn theme_matches_swift_roles(cx: &mut TestAppContext) {
    let theme = cx.update(|cx| EditorTheme::standard(cx));
    for (appearance, expected) in [
        (
            WindowAppearance::Light,
            [
                [0.972, 0.970, 0.962],
                [0.16; 3],
                [0.68; 3],
                [0.72, 0.25, 0.35],
                [0.935; 3],
                [1., 0.95, 0.60],
                [0.61, 0.15, 0.55],
                [0.16, 0.42, 0.62],
                [0.75, 0.28, 0.16],
                [0.58; 3],
                [0.15, 0.45, 0.40],
                [0.16, 0.42, 0.62],
            ],
        ),
        (
            WindowAppearance::Dark,
            [
                [0.145; 3],
                [0.86; 3],
                [0.45; 3],
                [0.90, 0.51, 0.55],
                [29. / 255.; 3],
                [0.42, 0.37, 0.12],
                [0.988, 0.365, 0.486],
                [0.463, 0.800, 0.878],
                [0.906, 0.776, 0.392],
                [0.498, 0.518, 0.565],
                [0.702, 0.616, 0.953],
                [0.620, 0.816, 0.447],
            ],
        ),
    ] {
        let palette = theme.palette(appearance);
        let accent = [95. / 255., 170. / 255., 236. / 255.];
        let actual = [
            palette.editor_background,
            palette.editor_text,
            palette.muted,
            palette.math,
            palette.code_background,
            palette.highlight_background,
            palette.code_keyword,
            palette.code_type,
            palette.code_string,
            palette.code_comment,
            palette.code_number,
            palette.code_property,
        ];
        for (actual, expected) in actual.into_iter().zip(expected).chain([
            (palette.primary, accent),
            (palette.caret, accent),
            (palette.mode_insert, [207. / 255., 80. / 255., 58. / 255.]),
            (palette.mode_visual, [141. / 255., 83. / 255., 212. / 255.]),
        ]) {
            let Rgba { r, g, b, a } = actual.into();
            for (channel, expected) in [r, g, b].into_iter().zip(expected) {
                let quantized = (expected * 255_f32).round() / 255.;
                assert!((channel - quantized).abs() < 0.000001);
                assert!((channel - expected).abs() <= 0.5 / 255. + f32::EPSILON);
            }
            assert_eq!(a, 1.);
        }
    }
    assert_eq!(
        theme.palette(WindowAppearance::VibrantDark),
        theme.palette(WindowAppearance::Dark)
    );
    assert_eq!(
        theme.palette(WindowAppearance::VibrantLight),
        theme.palette(WindowAppearance::Light)
    );

    let fonts = &theme.fonts;
    for (role, size, weight) in [
        (&fonts.body, 15., FontWeight::NORMAL),
        (&fonts.quote, 15., FontWeight::NORMAL),
        (&fonts.code, 13.5, FontWeight::NORMAL),
        (&fonts.ordered_list_number, 15., FontWeight::MEDIUM),
        (&fonts.unordered_marker, 15., FontWeight::BOLD),
    ] {
        assert_eq!((role.size, role.font.weight), (px(size), weight));
    }
    for (heading, (size, weight, before)) in fonts.headings.iter().zip([
        (24., FontWeight::BOLD, 18.),
        (20., FontWeight::BOLD, 14.),
        (18., FontWeight::SEMIBOLD, 10.),
        (16., FontWeight::SEMIBOLD, 10.),
        (16., FontWeight::SEMIBOLD, 10.),
        (16., FontWeight::SEMIBOLD, 10.),
    ]) {
        assert_eq!(
            (heading.font.size, heading.font.font.weight),
            (px(size), weight)
        );
        assert_eq!(
            (heading.spacing_before, heading.spacing_after),
            (px(before), px(8.))
        );
    }
    assert_eq!(
        (theme.line_spacing, theme.paragraph_spacing),
        (px(3.5), px(0.))
    );
}

#[gpui::test]
fn appearance_switch_recolors_the_existing_editor(cx: &mut TestAppContext) {
    let (view, cx) =
        cx.add_window_view(|_, cx| Editor::new("prose", EditorTheme::standard(cx), cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, _, cx| {
        let light = editor.palette();
        let caret = editor.caret_bounds();
        let version = editor.core().version();
        editor.resolve_appearance(WindowAppearance::Dark, cx);
        editor.sync_layout(cx.text_system());
        assert_eq!(
            editor.palette(),
            editor.theme.palette(WindowAppearance::Dark)
        );
        assert_ne!(editor.palette().editor_text, light.editor_text);
        assert_ne!(editor.palette().selection, light.selection);
        assert_eq!(editor.caret_bounds(), caret);
        assert_eq!(editor.core().version(), version);
        assert_eq!(editor.text(), "prose");
        editor.resolve_appearance(WindowAppearance::Light, cx);
        assert_eq!(editor.palette(), light);
    });
}

#[gpui::test]
fn text_input_key_bindings_and_clipboard_reach_the_core(cx: &mut TestAppContext) {
    cx.update(init);
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new("", EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| window.focus(&editor.focus, cx));
    cx.run_until_parked();

    cx.simulate_input("one two");
    cx.simulate_keystrokes("alt-backspace enter tab");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "one \n\t");
    cx.simulate_keystrokes("cmd-a cmd-c cmd-x cmd-v cmd-z");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "");
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "one \n\t");
}

#[gpui::test]
fn native_input_round_trips_utf16_and_composition(cx: &mut TestAppContext) {
    cx.update(init);
    let (view, cx) =
        cx.add_window_view(|_, cx| Editor::new("A🙂漢", EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| {
        assert_eq!(editor.text_length_utf16(window, cx), Some(4));
        editor.set_selected_text_range(1..3, window, cx);
        assert_eq!(editor.core().selection().range(), 1..5);
        editor.replace_and_mark_text_in_range(None, "界🙂", Some(1..3), window, cx);
        assert_eq!(editor.text(), "A界🙂漢");
        assert_eq!(editor.marked_text_range(window, cx), Some(1..4));
        assert_eq!(
            editor.selected_text_range(false, window, cx).unwrap().range,
            2..4
        );
        let mut actual = None;
        assert_eq!(
            editor
                .text_for_range(2..99, &mut actual, window, cx)
                .as_deref(),
            Some("🙂漢")
        );
        assert_eq!(actual, Some(2..5));
        editor.replace_text_in_range(None, "字", window, cx);
        assert_eq!(editor.text(), "A字漢");
        assert_eq!(editor.marked_text_range(window, cx), None);
    });
    view.update_in(cx, |editor, window, cx| window.focus(&editor.focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "A🙂漢");
}

#[gpui::test]
fn native_replacement_of_a_combining_mark_preserves_its_base(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new("ab", EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| {
        editor.set_selected_text_range(1..1, window, cx);
        editor.replace_and_mark_text_in_range(None, "\u{301}", None, window, cx);
        assert_eq!(editor.marked_text_range(window, cx), Some(1..2));
        editor.replace_text_in_range(Some(1..2), "字", window, cx);
        assert_eq!(editor.text(), "a字b");
    });
}

#[gpui::test]
fn preedit_selection_snaps_only_in_the_document(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new("🇦", EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| {
        editor.set_selected_text_range(2..2, window, cx);
        editor.replace_and_mark_text_in_range(None, "🇧🇨", Some(2..2), window, cx);
        assert_eq!(
            editor.selected_text_range(false, window, cx).unwrap().range,
            4..4
        );
        assert_eq!(editor.marked_text_range(window, cx), Some(2..6));
        editor.set_selected_text_range(6..6, window, cx);
        assert_eq!(editor.marked_text_range(window, cx), Some(2..6));
    });
}

#[gpui::test]
fn unchanged_block_height_keeps_the_height_index(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("first\nsecond\nthird\n", EditorTheme::standard(cx), cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let writes = editor.layout.top_writes;
        editor.replace_text_in_range(Some(0..1), "F", window, cx);
        assert_eq!(editor.layout.top_writes, writes);
        assert_eq!(editor.text(), "First\nsecond\nthird\n");
        editor.layout.assert_matches(editor.core().buffer());
    });
}

#[gpui::test]
fn editor_shapes_outside_the_windows_frame_cache(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new("text", EditorTheme::standard(cx), cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        editor.replace_text_in_range(Some(0..4), "probe", window, cx);
        let run = gpui::TextRun {
            len: 5,
            font: editor.theme.fonts.body.font.clone(),
            color: editor.palette().editor_text,
            ..Default::default()
        };
        let width = Editor::wrap_width(editor.viewport().unwrap());
        let probe = || {
            window
                .text_system()
                .shape_text(
                    "probe".into(),
                    editor.theme.fonts.body.size,
                    std::slice::from_ref(&run),
                    Some(width),
                    None,
                )
                .unwrap()
                .remove(0)
        };
        let cached = probe();
        assert!(std::sync::Arc::ptr_eq(&cached, &probe()));
        assert!(!std::sync::Arc::ptr_eq(
            editor.layout.block(0).text.as_ref().unwrap().layout(),
            &cached.unwrapped_layout
        ));
    });
}

#[gpui::test]
fn invalidating_one_block_rebuilds_only_that_block(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("first\nsecond\nthird", EditorTheme::standard(cx), cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, _, cx| {
        let previous = editor.layout.shape_counts();
        let version = editor.core.version();
        editor.layout.invalidate_block(1);
        editor.sync_layout(cx.text_system());
        assert_eq!(editor.layout.reshaped_since(&previous), [1]);
        assert_eq!(editor.core.version(), version);
        editor.layout.assert_matches(editor.core().buffer());
    });
}

#[gpui::test]
fn navigation_and_ime_use_each_blocks_row_height(cx: &mut TestAppContext) {
    cx.update(init);
    let (view, cx) = cx.add_window_view(|_, cx| raw_editor("w\nz\nq", cx));
    view.update_in(cx, |editor, window, cx| window.focus(&editor.focus, cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let width = Editor::wrap_width(editor.viewport().unwrap());
        let row_height = editor.line_height;
        let mut theme = editor.theme.clone();
        theme.line_spacing += px(60.) - row_height;
        let palette = editor.palette();
        editor.layout.invalidate_block(1);
        editor.layout.sync(
            &mut editor.core,
            width,
            LayoutStyle {
                theme: &theme,
                palette,
                options: editor.preview_options,
                tag_colours: None,
                images: &editor.images,
            },
            cx.text_system(),
        );
        let window_bounds = window.bounds();
        let fragments = editor.selection_bounds_for_range(0..5, window_bounds, window, cx);
        assert_eq!(
            fragments
                .iter()
                .map(|bounds| bounds.size.height)
                .collect::<Vec<_>>(),
            [row_height, px(60.), row_height]
        );
        let hit = point(fragments[1].left() + px(1.), fragments[1].bottom() - px(1.));
        assert_eq!(editor.character_index_for_point(hit, window, cx), Some(2));
    });
    cx.simulate_keystrokes("down down up");
    view.update_in(cx, |editor, window, cx| {
        assert_eq!(editor.core.selection().head, 2);
        let bounds = editor
            .bounds_for_range(2..2, window.bounds(), window, cx)
            .unwrap();
        assert_eq!(bounds.size.height, px(60.));
    });
}

#[gpui::test]
fn undo_and_redo_normalize_restored_hidden_endpoints(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| raw_editor("# abc\nlast", cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        editor.set_selected_text_range(1..3, window, cx);
        editor.change(window, cx, |core| {
            core.transact(|core| {
                core.replace(Some(10..10), "!");
                core.set_selection(Selection { anchor: 3, head: 1 });
            });
        });
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
        editor.change(window, cx, |core| {
            assert!(core.undo());
        });
        assert_eq!(editor.core.selection(), Selection { anchor: 0, head: 3 });
        editor.change(window, cx, |core| {
            assert!(core.redo());
        });
        assert_eq!(editor.core.selection(), Selection { anchor: 3, head: 0 });
    });
}

#[gpui::test]
fn rule_uses_replacement_geometry_without_a_glyph_payload(cx: &mut TestAppContext) {
    let (view, cx) =
        cx.add_window_view(|_, cx| Editor::new("body\n---\nafter", EditorTheme::standard(cx), cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        assert!(editor.layout.block(1).text.is_none());
        let bounds = window.bounds();
        let rule = editor.bounds_for_range(5..5, bounds, window, cx).unwrap();
        let next = editor.bounds_for_range(9..9, bounds, window, cx).unwrap();
        assert_eq!(rule.size.height, px(24.));
        assert_eq!(rule.bottom(), next.top());
        assert_eq!(
            editor.character_index_for_point(rule.origin + point(px(8.), px(12.)), window, cx),
            Some(8)
        );
    });
}

#[gpui::test]
fn large_fence_changes_only_delimiters_and_blink_skips_active_lookup(cx: &mut TestAppContext) {
    let text = format!("body\n```rs\n{}```\nafter", "let value = 1;\n".repeat(256));
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(&text, EditorTheme::standard(cx), cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let before = editor.layout.shape_counts();
        let tops = editor.layout.top_writes;
        editor.set_selected_text_range(14..14, window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [0, 1, 258]);
        assert_eq!(editor.layout.top_writes, tops + 2);
        let lookups = editor.layout.active_lookups;
        let candidates = editor.layout.transition_candidates;
        let before = editor.layout.shape_counts();
        for _ in 0..10 {
            editor.sync_layout(cx.text_system());
        }
        assert_eq!(editor.layout.active_lookups, lookups);
        assert_eq!(editor.layout.transition_candidates, candidates);
        assert!(editor.layout.reshaped_since(&before).is_empty());
        editor.set_selected_text_range(17..17, window, cx);
        assert_eq!(editor.layout.active_lookups, lookups + 1);
        assert_eq!(editor.layout.transition_candidates, candidates);
        assert!(editor.layout.reshaped_since(&before).is_empty());
        assert_eq!(editor.layout.top_writes, tops + 2);
        editor.set_selected_text_range(text.len()..text.len(), window, cx);
        assert_eq!(editor.layout.transition_candidates - candidates, 3);
        assert_eq!(editor.layout.reshaped_since(&before), [1, 258, 259]);
        assert_eq!(editor.layout.top_writes, tops + 4);
    });
}

#[gpui::test]
fn preview_reshapes_only_active_range_transitions(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new(
            "# Intro\n# Next\n> quote\nlazy\n\nend",
            EditorTheme::standard(cx),
            cx,
        )
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let before = editor.layout.shape_counts();
        editor.set_selected_text_range(8..8, window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [0, 1]);
        let before = editor.layout.shape_counts();
        editor.set_selected_text_range(8..17, window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [2]);
        let before = editor.layout.shape_counts();
        editor.set_preview_options(
            PreviewOptions {
                live_preview_enabled: false,
                always_preview: false,
            },
            cx,
        );
        assert_eq!(editor.layout.reshaped_since(&before), [0, 3, 4, 5]);
        let before = editor.layout.shape_counts();
        editor.set_preview_options(
            PreviewOptions {
                live_preview_enabled: false,
                always_preview: true,
            },
            cx,
        );
        assert_eq!(editor.layout.reshaped_since(&before), [0, 1, 2, 3, 4, 5]);
    });
}

#[gpui::test]
fn tag_provider_runs_once_per_chip_not_per_paint_or_wrap(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    let calls = Rc::new(Cell::new(0));
    let tag = format!("#{}", "日本語".repeat(80));
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new(&format!("body\n{tag}"), EditorTheme::standard(cx), cx);
        let calls = calls.clone();
        editor.set_tag_colour_provider(
            Some(Box::new(move |key| {
                assert_eq!(key, "日本語".repeat(80));
                calls.set(calls.get() + 1);
                gpui::rgb(0xabcdef).into()
            })),
            cx,
        );
        editor
    });
    cx.simulate_resize(size(px(160.), px(120.)));
    cx.run_until_parked();
    let count = calls.get();
    assert!(count > 0);
    view.update_in(cx, |editor, _, cx| {
        let layout = &editor.layout;
        let top = layout.top(1);
        assert_eq!(layout.chips(1, top..top + px(1.)).count(), 0);
        assert_eq!(layout.chips(1, top..top + px(20.)).count(), 1);
        assert!(layout.chips(1, top..layout.height()).count() > 10);
        assert_eq!(layout.links(1, top..top + px(1.)).count(), 1);
        assert!(layout.links(1, top..layout.height()).count() > 10);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(calls.get(), count);
}

#[gpui::test]
fn clicking_a_preview_link_emits_without_selecting(cx: &mut TestAppContext) {
    use std::{cell::RefCell, rc::Rc};
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new(
            "body\n[**cat**](https://example.org) **https://example.org** #Reading",
            EditorTheme::standard(cx),
            cx,
        )
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let _subscription = cx.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            events.borrow_mut().push(event.clone())
        })
    });
    cx.run_until_parked();
    for range in [8..11, 44..48, 60..64] {
        let click = view.update_in(cx, |editor, window, cx| {
            let rect = editor
                .bounds_for_range(range, window.bounds(), window, cx)
                .unwrap();
            point(
                rect.left() + rect.size.width / 2.,
                rect.top() + rect.size.height / 2.,
            )
        });
        cx.simulate_click(click, gpui::Modifiers::none());
    }
    assert_eq!(
        view.read_with(cx, |editor, _| editor.core.selection().head),
        0
    );
    assert_eq!(
        *events.borrow(),
        [
            EditorEvent::OpenLink {
                kind: LinkKind::Url,
                target: "https://example.org".into()
            },
            EditorEvent::OpenLink {
                kind: LinkKind::Url,
                target: "https://example.org".into()
            },
            EditorEvent::OpenLink {
                kind: LinkKind::Tag,
                target: "Reading".into()
            },
        ]
    );
}

#[gpui::test]
fn paragraph_edits_reshape_only_the_edited_line_and_the_next(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| raw_editor("one\ntwo\nthree\nfour\nfive", cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let before = editor.layout.shape_counts();
        editor.replace_text_in_range(Some(5..5), "é", window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [1, 2]);
    });
}

#[gpui::test]
fn splitting_a_paragraph_does_not_reshape_shifted_unedited_paragraphs(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new("abc\ndef\nghi\njkl\nmno", EditorTheme::standard(cx), cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let before = editor.layout.shape_counts();
        editor.replace_text_in_range(Some(1..1), "\n", window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [0, 1, 2]);
        editor.layout.assert_matches(editor.core.buffer());
    });
}

#[gpui::test]
fn image_completion_does_not_anchor_to_a_deleted_line(cx: &mut TestAppContext) {
    let text = format!("intro\n![[pending.bmp]]\n{}", "line\n".repeat(60));
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(&text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(700.), px(200.)));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        editor.scroll = px(650.);
        editor.pending_images.push("pending.bmp".into());
        editor.replace_text_in_range(Some(0..text.len()), "short", window, cx);
        assert_eq!(editor.scroll, px(0.));
        assert_eq!(editor.text(), "short");
    });
}

#[gpui::test]
fn table_activation_reuses_widths_and_invalidates_only_the_run(cx: &mut TestAppContext) {
    let text = "intro\n| name | other |\n|---|---|\n| value | more |\nafter\n\n| separate |";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let before = editor.layout.shape_counts();
        let table = editor.layout.table_for_test(1);
        assert_eq!(table.measurements.get(), 1);
        assert!(editor.layout.block(1).text.is_none());
        let at = text.find("value").unwrap();
        editor.set_selected_text_range(at..at, window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [0, 1, 2, 3]);
        for index in 1..4 {
            assert!(editor.layout.block(index).text.is_some());
        }
        let before = editor.layout.shape_counts();
        editor.set_selected_text_range(0..text.len(), window, cx);
        assert!((1..4).all(|index| editor.layout.block(index).text.is_some()));
        let selection =
            editor.selection_bounds_for_range(0..text.len(), window.bounds(), window, cx);
        assert!(!selection.is_empty());
        editor.set_selected_text_range(0..0, window, cx);
        assert!(editor.layout.reshaped_since(&before).contains(&3));
        assert_eq!(table.measurements.get(), 1);
        assert!(editor.layout.block(1).text.is_none());
        let before = editor.layout.shape_counts();
        editor.replace_text_in_range(Some(at..at + 5), "substantially wider content", window, cx);
        editor.set_selected_text_range(0..0, window, cx);
        assert_eq!(editor.layout.table_for_test(1).measurements.get(), 1);
        assert!(!std::rc::Rc::ptr_eq(
            &editor.layout.table_for_test(1),
            &table
        ));
        assert!(!editor.layout.reshaped_since(&before).contains(&6));
    });
}

#[gpui::test]
fn code_band_bounds_round_only_outer_corners(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new(
            "body\n```rs\nlet a = 1;\n```\nafter",
            EditorTheme::standard(cx),
            cx,
        )
    });
    cx.simulate_resize(size(px(1020.), px(360.)));
    cx.run_until_parked();
    view.read_with(cx, |editor, _| {
        let layout = &editor.layout;
        let viewport = editor.viewport().unwrap();
        assert_eq!(viewport.left(), px(135.));
        let width = viewport.size.width;
        assert_eq!(width, px(750.));
        let (opening, top) = layout.code_band(1, width).unwrap();
        let (middle, mid) = layout.code_band(2, width).unwrap();
        let (closing, end) = layout.code_band(3, width).unwrap();
        assert!(layout.code_band(0, width).is_none() && layout.code_band(4, width).is_none());
        assert_eq!(opening.top() - layout.top(1), px(8.));
        assert_eq!(opening.left(), px(0.));
        assert_eq!(opening.size.width, width);
        assert_eq!(opening.bottom(), middle.top());
        assert_eq!(middle.bottom(), closing.top());
        assert_eq!(
            (
                top.top_left,
                top.top_right,
                top.bottom_left,
                top.bottom_right
            ),
            (px(4.), px(4.), px(0.), px(0.))
        );
        assert_eq!(mid, gpui::Corners::default());
        assert_eq!(
            (
                end.top_left,
                end.top_right,
                end.bottom_left,
                end.bottom_right
            ),
            (px(0.), px(0.), px(4.), px(4.))
        );
    });
}

#[gpui::test]
fn fence_edits_undo_and_redo_reshape_changed_blocks(cx: &mut TestAppContext) {
    let (view, cx) =
        cx.add_window_view(|_, cx| raw_editor("one\nxxrust\nlet x = 1;\nxx\n# title\nlast", cx));
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let before = editor.layout.shape_counts();
        editor.replace_text_in_range(Some(4..6), "```", window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [1, 2, 3, 4, 5]);
        assert!(editor.layout.is_code(4));
        let before = editor.layout.shape_counts();
        editor.replace_text_in_range(Some(23..25), "```", window, cx);
        assert_eq!(editor.layout.reshaped_since(&before), [3, 4, 5]);
        assert!(!editor.layout.is_code(4));
        let before = editor.layout.shape_counts();
        editor.change(window, cx, |core| {
            core.undo();
        });
        assert_eq!(editor.layout.reshaped_since(&before), [3, 4, 5]);
        assert!(editor.layout.is_code(4));
        let before = editor.layout.shape_counts();
        editor.change(window, cx, |core| {
            core.redo();
        });
        assert_eq!(editor.layout.reshaped_since(&before), [3, 4, 5]);
        assert!(!editor.layout.is_code(4));
        editor.layout.assert_matches(editor.core.buffer());
    });
}

#[gpui::test]
fn cache_replays_multiple_edits_before_shaping_and_after_undo(cx: &mut TestAppContext) {
    cx.update(init);
    let (view, cx) = cx.add_window_view(|_, cx| {
        Editor::new(
            "first\nsecond\nthird\nlast\n",
            EditorTheme::standard(cx),
            cx,
        )
    });
    view.update_in(cx, |editor, window, cx| window.focus(&editor.focus, cx));
    cx.run_until_parked();

    view.update_in(cx, |editor, window, cx| {
        editor.change(window, cx, |core| {
            core.transact(|core| {
                core.replace(Some(0..0), "A\nB\n");
                core.replace(Some(10..23), "new\n");
                core.replace(Some(2..4), "C\nD\n");
            });
        });
    });
    cx.run_until_parked();
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.text(), "A\nC\nD\nfirst\nnew\nlast\n");
        editor.layout.assert_matches(editor.core().buffer());
    });
    cx.simulate_keystrokes("cmd-z");
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.text(), "first\nsecond\nthird\nlast\n");
        editor.layout.assert_matches(editor.core().buffer());
    });
}
