use super::helpers::{caret, head, open};
use editor::{Editor, EditorTheme, PreviewOptions};
use gpui::{
    ClipboardItem, EntityInputHandler, Focusable, Modifiers, MouseButton, MouseDownEvent,
    ScrollDelta, ScrollEvent, TestAppContext, point, px, size,
};

pub(super) fn drag_clamps_to_visible_rows_across_spacing(cx: &mut TestAppContext) {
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

pub(super) fn click_and_navigation_enter_the_rendered_character(cx: &mut TestAppContext) {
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

pub(super) fn hidden_caret_edges_survive_edit_and_undo(cx: &mut TestAppContext) {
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

pub(super) fn hidden_selection_endpoints_and_newline(cx: &mut TestAppContext) {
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

pub(super) fn drag_reveal_does_not_reverse_selection(cx: &mut TestAppContext) {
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

pub(super) fn wrapped_navigation(cx: &mut TestAppContext) {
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

pub(super) fn mouse_selection_and_scrolling(cx: &mut TestAppContext) {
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

pub(super) fn tab_has_visual_width(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "x\tx", 220., 112.);
    cx.simulate_keystrokes("right");
    let left = caret(&view, cx);
    cx.simulate_keystrokes("right");
    let right = caret(&view, cx);
    assert_eq!(head(&view, cx), 2);
    assert!(right.x - left.x > px(16.));
}

pub(super) fn wrap_geometry_can_handle_mixed_direction_text(cx: &mut TestAppContext) {
    let text = "abc אבגדהוזחטיכלמנסעפצקרשת 漢字 abc";
    let (view, cx) = open(cx, text, 68., 300.);
    for y in [20., 44., 68., 92., 116., 140., 164.] {
        cx.simulate_click(point(px(30.), px(y)), Modifiers::none());
        assert!(text.is_char_boundary(head(&view, cx)));
    }
    cx.simulate_keystrokes("cmd-up down down down up shift-down backspace");
    assert!(view.read_with(cx, |editor, _| editor.text().len()) < text.len());
}

pub(super) fn click_then_paste_finishes_composition(cx: &mut TestAppContext) {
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

pub(super) fn reflow_follows_only_a_visible_caret(cx: &mut TestAppContext) {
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

pub(super) fn reflow_resets_vertical_goal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "abcdefghij\nq\nABCDEFGHIJ", 240., 160.);
    cx.simulate_keystrokes("alt-right down");
    assert_eq!(head(&view, cx), 12);
    cx.simulate_resize(size(px(180.), px(160.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    assert_eq!(head(&view, cx), 14);
}

pub(super) fn drag_reaches_outside_editor(cx: &mut TestAppContext) {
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
