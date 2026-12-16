use super::*;
use editor_core::Selection;
use markdown::BlockScan;

use crate::{Editor, EditorTheme, init};
use gpui::{EntityInputHandler, Focusable, TestAppContext};

#[test]
fn smart_return_line_edits() {
    for (input, expected) in [
        ("\t  猫|Հայ", "\t  猫\n\t  Հայ"),
        ("\t|  猫", "\t\n\t  猫"),
        ("  |", "  \n  "),
        ("  - 猫|字", "  - 猫\n  - 字"),
        ("\t*\t猫|", "\t*\t猫\n\t*\t"),
        ("  \t+ 猫|", "  \t+ 猫\n  \t+ "),
        ("1. 猫|\n9. next", "1. 猫\n2. \n9. next"),
        ("1. 猫|\r\n9. next\n", "1. 猫\r\n2. \r\n9. next\n"),
        ("a\nb\r\nc\r\n\tlast|", "a\nb\r\nc\r\n\tlast\r\n\t"),
        ("a\r\nb|\nc\r\n", "a\r\nb\n\nc\r\n"),
        ("  009)\t猫|字", "  009)\t猫\n  10)\t字"),
        ("- [x] 猫|", "- [x] 猫\n- [ ] "),
        ("\t1.\t[X]\t字|", "\t1.\t[X]\t字\n\t2.\t[ ]\t"),
        ("- [ ] text|", "- [ ] text\n- [ ] "),
        ("  - |", ""),
        ("  - \t |", ""),
        ("  -  | \t\r\nkeep", "\r\nkeep"),
        ("999999999. x|", "999999999. x\n999999999. "),
        ("\t3) [x]|", ""),
        ("  |- abc", "  \n  - abc"),
        ("  3|) abc", "  3\n  ) abc"),
        ("  > 猫|字", "  > 猫\n  字"),
        ("  > |", "  > \n  "),
        ("  ~~~\n\t  - x|y\n  ~~~", "  ~~~\n\t  - x\n\t  y\n  ~~~"),
    ] {
        let caret = input.find('|').unwrap();
        let mut text = input.replace('|', "");
        let scan = BlockScan::scan(&text);
        let line = &scan.lines[scan.line_index_containing(caret)];
        let edit = return_edit(&text, line, caret);
        text.replace_range(edit.range, &edit.text);
        assert_eq!(text, expected, "{input:?}");
    }
}

#[test]
fn smart_return_classifies_after_replacing_the_selection() {
    for (source, selected, expected) in [
        ("- 猫字末", "字", "- 猫\n- 末"),
        ("  - 猫", "猫", ""),
        ("- 猫\nnext", "猫\nne", "- \n- xt"),
        ("- 猫", "-", "\n 猫"),
        ("🇨x🇦", "x", "🇨\n🇦"),
        ("- \rx\n", "x", "\r\n"),
    ] {
        let mut core = EditorCore::new(source);
        let start = source.find(selected).unwrap();
        let selection = Selection {
            anchor: start + selected.len(),
            head: start,
        };
        core.set_selection(selection);
        newline(&mut core, &LayoutCache::default());
        assert_eq!(core.buffer().text(), expected);
        assert!(core.undo());
        assert_eq!(core.buffer().text(), source);
        assert_eq!(core.selection(), selection);
    }
}

#[gpui::test]
fn smart_return_key_splits_selection_in_one_undo_step(cx: &mut TestAppContext) {
    cx.update(init);
    let source = "intro\n3) [x] left DROPright\n9) following";
    let at = source.find("DROP").unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(source, EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        editor.set_selected_text_range(at..at + 4, window, cx);
    });
    cx.simulate_keystrokes("enter");
    let continued = "intro\n3) [x] left \n4) [ ] right\n9) following";
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.text(), continued);
        let caret = continued.find("right").unwrap();
        assert_eq!(
            editor.core().selection(),
            Selection {
                head: caret,
                anchor: caret
            }
        );
        assert_eq!(editor.layout.active_lines(), &(2..3));
        assert_eq!(
            editor.layout.block(1).text.as_ref().unwrap().source(),
            "3)  left "
        );
        assert_eq!(
            editor.layout.block(2).text.as_ref().unwrap().source(),
            "4) [ ] right"
        );
    });
    cx.simulate_keystrokes("a cmd-z");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), continued);
    cx.simulate_keystrokes("cmd-z");
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.text(), source);
        assert_eq!(editor.core().selection().range(), at..at + 4);
    });
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), continued);
}

#[gpui::test]
fn smart_return_key_finishes_ime_before_continuing(cx: &mut TestAppContext) {
    cx.update(init);
    let source = "- ";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(source, EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        editor.set_selected_text_range(2..2, window, cx);
        editor.replace_and_mark_text_in_range(None, "猫", None, window, cx);
        assert!(editor.core().marked_range().is_some());
    });
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.text(), "- 猫");
        assert_eq!(editor.core().marked_range(), None);
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "- 猫\n- ");
}

#[test]
fn smart_return_accepts_a_candidate_that_joins_the_previous_grapheme() {
    let mut core = EditorCore::new("a");
    core.replace_and_mark(Some(1..1), "\u{301}", Some(0..2));
    assert_eq!(core.marked_range(), Some(1..3));
    assert_eq!(core.selection().range(), 0..3);
    newline(&mut core, &LayoutCache::default());
    assert_eq!(core.selection().range(), 3..3);
    core.insert("b");
    assert_eq!(core.buffer().text(), "a\u{301}b");
}

#[gpui::test]
fn smart_return_commits_a_selected_ime_candidate(cx: &mut TestAppContext) {
    cx.update(init);
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new("- ", EditorTheme::standard(cx), cx));
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        editor.set_selected_text_range(2..2, window, cx);
        editor.replace_and_mark_text_in_range(None, "猫", Some(0..1), window, cx);
        assert_eq!(editor.core().selection().range(), 2..5);
    });
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |editor, _| {
        assert_eq!(editor.text(), "- 猫");
        assert_eq!(editor.core().marked_range(), None);
        assert_eq!(editor.core().selection().range(), 5..5);
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(view.read_with(cx, |editor, _| editor.text()), "- 猫\n- ");
}
