use editor_core::{Buffer, EditorCore, Granularity, LineEdit, Movement, Point, Selection};
use unicode_segmentation::UnicodeSegmentation;

fn caret(at: usize) -> Selection {
    Selection {
        anchor: at,
        head: at,
    }
}

#[test]
fn byte_points_and_utf16_snap_to_graphemes() {
    let mut editor = EditorCore::new("é🙂e\u{301}\n中\n");
    let buffer = editor.buffer();
    assert_eq!(buffer.len(), 14);
    assert_eq!(buffer.len_utf16(), 8);
    assert_eq!(buffer.line_count(), 3);
    assert_eq!(buffer.line_range(0), 0..9);
    assert_eq!(buffer.line_text(1), "中");
    assert_eq!(buffer.line_range(2), 14..14);
    assert_eq!(buffer.line_range(usize::MAX), 14..14);
    assert_eq!(buffer.slice(3..8), "🙂");
    let reversed = std::ops::Range {
        start: buffer.len(),
        end: 0,
    };
    assert_eq!(buffer.slice(reversed.clone()), "");
    assert_eq!(buffer.clip(usize::MAX), 14);
    assert_eq!(buffer.offset_to_point(11), Point { line: 1, column: 0 });
    assert_eq!(
        buffer.offset_to_point(usize::MAX),
        Point { line: 2, column: 0 }
    );
    assert_eq!(
        buffer.point_to_offset(Point {
            line: 0,
            column: usize::MAX
        }),
        9
    );
    assert_eq!(
        buffer.point_to_offset(Point {
            line: usize::MAX,
            column: 0
        }),
        14
    );
    assert_eq!(buffer.point_to_offset(Point { line: 0, column: 8 }), 6);
    for (byte, utf16) in [(0, 0), (2, 1), (6, 3), (9, 5), (10, 6), (13, 7), (14, 8)] {
        assert_eq!(buffer.offset_to_utf16(byte), utf16);
        assert_eq!(buffer.utf16_to_offset(utf16), byte);
        assert_eq!(buffer.point_to_offset(buffer.offset_to_point(byte)), byte);
    }
    assert_eq!(buffer.utf16_to_offset(2), 2);
    assert_eq!(buffer.utf16_to_offset(4), 6);
    assert_eq!(buffer.utf16_to_offset(usize::MAX), 14);
    assert_eq!(buffer.offset_to_utf16(8), 3);

    editor.replace(Some(reversed), "");
    assert_eq!(editor.buffer().text(), "é🙂e\u{301}\n中\n");
    editor.set_selection(Selection {
        anchor: usize::MAX,
        head: 4,
    });
    assert!(editor.selection().is_reversed());
    assert_eq!(editor.selection().range(), 2..14);
    editor.replace(Some(3..8), "x");
    assert_eq!(editor.buffer().text(), "éxe\u{301}\n中\n");
    assert_eq!(editor.selection(), caret(3));

    let empty = Buffer::new("");
    assert!(empty.is_empty());
    assert_eq!(empty.line_count(), 1);
    assert_eq!(empty.line_text(0), "");
}

#[test]
fn only_lf_splits_lines_even_with_other_unicode_separators() {
    let mut editor = EditorCore::new("a\r\u{2028}\u{0085}\u{000b}b\r\nc\r");
    let buffer = editor.buffer();
    assert_eq!(buffer.line_count(), 2);
    assert_eq!(buffer.line_text(0), "a\r\u{2028}\u{0085}\u{000b}b\r");
    assert_eq!(buffer.line_text(1), "c\r");
    let before_crlf = buffer.line_range(0).end - 1;
    assert_eq!(buffer.clip(before_crlf + 1), before_crlf);
    editor.move_to(Movement::LineEnd, false);
    assert_eq!(editor.selection(), caret(before_crlf));
    editor.delete_forward(Granularity::Grapheme);
    assert_eq!(editor.buffer().text(), "a\r\u{2028}\u{0085}\u{000b}bc\r");
    assert!(editor.undo());
    assert_eq!(editor.buffer().line_count(), 2);
}

#[test]
fn moves_and_edits_whole_clusters_even_when_an_edit_merges_clusters() {
    let emoji = "👩‍👩‍👧‍👦";
    let mut editor = EditorCore::new(&format!("é{emoji}e\u{301}\n"));
    let emoji_end = 2 + emoji.len();
    editor.set_selection(caret(7));
    assert_eq!(editor.selection(), caret(2));
    editor.move_to(Movement::Right, true);
    assert_eq!(editor.selected_text(), emoji);
    editor.move_to(Movement::Right, false);
    assert_eq!(editor.selection(), caret(emoji_end));
    editor.select_to(2);
    assert!(editor.selection().is_reversed());
    editor.move_to(Movement::Left, false);
    assert_eq!(editor.selection(), caret(2));
    editor.delete_forward(Granularity::Grapheme);
    assert_eq!(editor.buffer().text(), "ée\u{301}\n");
    editor.move_to(Movement::LineEnd, false);
    editor.delete_backward(Granularity::Grapheme);
    assert_eq!(editor.buffer().text(), "é\n");

    let mut editor = EditorCore::new("👩👧");
    editor.move_to(Movement::Right, false);
    editor.insert("\u{200d}");
    assert_eq!(editor.buffer().text(), "👩‍👧");
    assert_eq!(editor.selection(), caret(0));
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "👩👧");
    assert_eq!(editor.selection(), caret("👩".len()));
    assert!(editor.redo());
    assert_eq!(editor.buffer().text(), "👩‍👧");
}

#[test]
fn grapheme_navigation_matches_flat_text_across_rope_chunks() {
    let body = format!(
        "{}{}{}{}{}",
        "👩‍👧a\u{301}".repeat(150),
        "🇦".repeat(513),
        "e\u{301}".repeat(400),
        "\u{301}".repeat(700),
        "क्क".repeat(350)
    );
    for padding in 0..12 {
        let text = "x".repeat(padding) + &body;
        let editor = EditorCore::new(&text);
        let buffer = editor.buffer();
        let boundaries: Vec<_> = text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .chain([text.len()])
            .collect();
        for (i, &start) in boundaries.iter().enumerate() {
            assert_eq!(
                buffer.prev_grapheme_boundary(start),
                boundaries[i.saturating_sub(1)],
                "previous at {start} with {padding} padding"
            );
            let end = boundaries.get(i + 1).copied().unwrap_or(start);
            assert_eq!(
                buffer.next_grapheme_boundary(start),
                end,
                "next at {start} with {padding} padding"
            );
            for byte in start..end {
                assert_eq!(
                    buffer.clip(byte),
                    start,
                    "clip at {byte} with {padding} padding"
                );
            }
        }
    }
}

#[test]
fn word_and_line_commands_choose_logical_targets() {
    let mut editor = EditorCore::new("café, 東京\n\nlast word!");
    editor.move_to(Movement::WordRight, false);
    assert_eq!(editor.selection(), caret(5));
    editor.move_to(Movement::WordRight, false);
    assert_eq!(editor.selected_text(), "");
    assert_eq!(editor.selection(), caret(10));
    editor.select_word_at(4);
    assert_eq!(editor.selected_text(), "café");
    editor.select_word_at(5);
    assert_eq!(editor.selected_text(), ",");
    editor.select_line_at(8);
    assert_eq!(editor.selected_text(), "café, 東京");
    editor.move_to(Movement::DocumentEnd, false);
    editor.move_to(Movement::WordLeft, true);
    assert_eq!(editor.selected_text(), "word!");
    editor.delete_forward(Granularity::Word);
    assert_eq!(editor.buffer().text(), "café, 東京\n\nlast ");
    editor.delete_backward(Granularity::Line);
    assert_eq!(editor.buffer().text(), "café, 東京\n\n");
    editor.move_to(Movement::DocumentStart, false);
    editor.delete_forward(Granularity::Word);
    assert_eq!(editor.buffer().text(), ", 東京\n\n");
    editor.delete_forward(Granularity::Line);
    assert_eq!(editor.buffer().text(), "\n\n");
    editor.move_to(Movement::Right, false);
    editor.move_to(Movement::LineStart, false);
    assert_eq!(editor.selection(), caret(1));
    editor.select_all();
    assert_eq!(editor.selected_text(), "\n\n");
}

#[test]
fn contiguous_typing_stops_at_moves_deletions_newlines_and_explicit_breaks() {
    let mut editor = EditorCore::new("");
    editor.insert("a");
    editor.insert("é");
    editor.move_to(Movement::Left, false);
    editor.move_to(Movement::Right, false);
    editor.insert("c");
    editor.insert("d");
    editor.delete_backward(Granularity::Grapheme);
    editor.insert("!");
    editor.insert("\n");
    editor.insert("z");
    editor.break_undo_group();
    editor.insert("y");

    for expected in ["aéc!\nz", "aéc!\n", "aéc!", "aéc", "aécd", "aé", ""] {
        assert!(editor.undo());
        assert_eq!(editor.buffer().text(), expected);
        assert_eq!(editor.selection(), caret(expected.len()));
    }
    assert!(!editor.undo());
    for expected in ["aé", "aécd", "aéc", "aéc!", "aéc!\n", "aéc!\nz", "aéc!\nzy"] {
        assert!(editor.redo());
        assert_eq!(editor.buffer().text(), expected);
        assert_eq!(editor.selection(), caret(expected.len()));
    }
    assert!(!editor.redo());
    assert!(editor.undo());
    editor.insert("x");
    assert!(!editor.redo());
}

#[test]
fn transaction_restores_direction_and_final_selection_across_arbitrary_edits() {
    let mut editor = EditorCore::new("α beta\ngamma");
    let before = Selection { anchor: 7, head: 3 };
    editor.set_selection(before);
    let after = editor.transact(|editor| {
        editor.insert("B\nC");
        editor.transact(|editor| {
            editor.move_to(Movement::DocumentEnd, false);
            editor.delete_backward(Granularity::Word);
            editor.insert("G");
        });
        editor.select_word_at(0);
        editor.selection()
    });
    assert_eq!(editor.buffer().text(), "α B\nC\nG");
    assert_eq!(editor.selected_text(), "α");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "α beta\ngamma");
    assert_eq!(editor.selection(), before);
    assert!(!editor.undo());
    assert!(editor.redo());
    assert_eq!(editor.buffer().text(), "α B\nC\nG");
    assert_eq!(editor.selection(), after);
}

#[test]
fn composition_updates_and_identical_commit_are_one_undo_step() {
    let mut editor = EditorCore::new("A🙂Z");
    let before = Selection { anchor: 5, head: 1 };
    editor.set_selection(before);
    editor.replace_and_mark(None, "é🙂", Some(3..usize::MAX));
    assert_eq!(editor.buffer().text(), "Aé🙂Z");
    assert_eq!(editor.marked_range(), Some(1..7));
    assert_eq!(editor.selection().range(), 3..7);
    editor.replace_and_mark(None, "漢", Some(2..2));
    assert_eq!(editor.selection(), caret(1));
    assert_eq!(editor.marked_range(), Some(1..4));
    let version = editor.version();
    editor.commit_text(None, "漢");
    assert_eq!(editor.version(), version);
    assert_eq!(editor.marked_range(), None);
    assert_eq!(editor.selection(), caret(4));
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "A🙂Z");
    assert_eq!(editor.selection(), before);
    assert!(!editor.undo());
    assert!(editor.redo());
    assert_eq!(editor.buffer().text(), "A漢Z");
    assert_eq!(editor.selection(), caret(4));
    assert_eq!(editor.marked_range(), None);
}

#[test]
fn transactions_neither_split_nor_absorb_unrelated_composition_history() {
    let mut editor = EditorCore::new("a");
    editor.insert("!");
    editor.transact(|editor| editor.replace_and_mark(Some(1..2), "a", Some(0..1)));
    editor.commit_text(None, "あ");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "!a");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "a");

    editor.replace_and_mark(None, "仮", Some(0..0));
    editor.transact(|editor| editor.commit_text(None, "仮"));
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "a");
    assert!(!editor.undo());
    assert!(editor.redo());
    assert_eq!(editor.selection(), caret("仮".len()));
}

#[test]
fn marked_bytes_survive_grapheme_merging_and_unmark_finishes_composition() {
    let mut editor = EditorCore::new("ab");
    editor.move_to(Movement::Right, false);
    editor.replace_and_mark(None, "\u{301}", None);
    assert_eq!(editor.marked_range(), Some(1..3));
    editor.replace_and_mark(None, "\u{308}", None);
    assert_eq!(editor.buffer().text(), "a\u{308}b");
    editor.commit_text(None, "X");
    assert_eq!(editor.buffer().text(), "aXb");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "ab");
    assert!(!editor.undo());
    editor.replace_and_mark(None, "い", None);
    editor.unmark();
    editor.insert("!");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "aいb");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "ab");
    editor.replace_and_mark(None, "候補", None);
    editor.replace_and_mark(None, "", None);
    assert_eq!(editor.buffer().text(), "ab");
    assert_eq!(editor.marked_range(), None);
}

#[test]
fn user_operations_finish_composition_before_acting() {
    let mut editor = EditorCore::new("ab");
    editor.replace_and_mark(None, "仮", None);
    editor.move_to(Movement::DocumentEnd, false);
    assert_eq!(editor.marked_range(), None);
    editor.insert("X");
    assert_eq!(editor.buffer().text(), "仮abX");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "仮ab");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "ab");

    editor.replace_and_mark(None, "仮", None);
    editor.insert("\n");
    assert_eq!(editor.buffer().text(), "仮\nab");
    assert_eq!(editor.marked_range(), None);
    editor.replace_and_mark(None, "候", None);
    editor.delete_forward(Granularity::Grapheme);
    assert_eq!(editor.buffer().text(), "仮\n候b");
    assert_eq!(editor.marked_range(), None);
}

#[test]
fn identical_preedit_preserves_the_original_selection_for_undo() {
    let mut editor = EditorCore::new("ab");
    let before = Selection { anchor: 2, head: 0 };
    editor.set_selection(before);
    editor.replace_and_mark(None, "ab", None);
    editor.commit_text(None, "X");
    assert_eq!(editor.buffer().text(), "X");
    assert!(editor.undo());
    assert_eq!(editor.buffer().text(), "ab");
    assert_eq!(editor.selection(), before);

    editor.replace_and_mark(None, "ab", None);
    editor.replace_and_mark(None, "候補", None);
    editor.replace_and_mark(None, "ab", None);
    editor.unmark();
    assert!(!editor.undo());
    assert!(editor.redo());
    assert_eq!(editor.buffer().text(), "X");
}

#[test]
fn line_splices_keep_a_cache_in_sync_including_batched_history_and_no_ops() {
    let mut editor = EditorCore::new("stay\nalpha\nbeta\nomega\n");
    let mut mirror = lines(&editor).into_iter().map(Some).collect::<Vec<_>>();
    let mut version = editor.version();
    assert_eq!(version, 0);
    editor.replace(Some(7..7), "é\n中\n");
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..2, 1..4)],
    );
    editor.replace(Some(9..21), "!");
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..5, 1..2)],
    );
    assert!(editor.undo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..2, 1..5)],
    );
    assert!(editor.undo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..4, 1..2)],
    );
    assert!(editor.redo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..2, 1..4)],
    );
    assert!(editor.redo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..5, 1..2)],
    );

    editor.transact(|editor| {
        editor.insert("\n");
        editor.move_to(Movement::DocumentEnd, false);
        editor.insert("fin\n");
    });
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..2, 1..3), line_edit(4..5, 4..6)],
    );
    assert!(editor.undo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(4..6, 4..5), line_edit(1..3, 1..2)],
    );
    editor.insert("");
    editor.set_selection(caret(0));
    check_cache(&mut editor, &mut mirror, &mut version, &[]);
    assert!(editor.redo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(1..2, 1..3), line_edit(4..5, 4..6)],
    );
    assert!(editor.take_line_edits().is_empty());

    let line = editor.buffer().line_range(0);
    editor.replace(Some(line.end..line.end), "\r");
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(0..1, 0..1)],
    );
    assert!(editor.undo());
    check_cache(
        &mut editor,
        &mut mirror,
        &mut version,
        &[line_edit(0..1, 0..1)],
    );
}

fn line_edit(old_lines: std::ops::Range<usize>, new_lines: std::ops::Range<usize>) -> LineEdit {
    LineEdit {
        old_lines,
        new_lines,
    }
}

fn lines(editor: &EditorCore) -> Vec<String> {
    (0..editor.buffer().line_count())
        .map(|line| editor.buffer().line_text(line))
        .collect()
}

fn check_cache(
    editor: &mut EditorCore,
    mirror: &mut Vec<Option<String>>,
    version: &mut u64,
    expected: &[LineEdit],
) {
    let edits = editor.take_line_edits();
    assert_eq!(edits, expected);
    for edit in &edits {
        mirror.splice(edit.old_lines.clone(), edit.new_lines.clone().map(|_| None));
    }
    for (index, entry) in mirror.iter_mut().enumerate() {
        entry.get_or_insert_with(|| editor.buffer().line_text(index));
    }
    assert_eq!(
        mirror
            .iter()
            .map(|entry| entry.as_deref().unwrap())
            .collect::<Vec<_>>(),
        lines(editor)
    );
    assert_eq!(
        lines(editor),
        editor.buffer().text().split('\n').collect::<Vec<_>>()
    );
    *version += edits.len() as u64;
    assert_eq!(editor.version(), *version);
}
