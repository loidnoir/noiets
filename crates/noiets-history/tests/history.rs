use noiets_history::{Change, EditKind, History, Selection};
use std::{io::ErrorKind, time::Duration};

fn type_at(history: &mut History, text: &str, elapsed: Duration) {
    let at = history.selection().head;
    history
        .apply(
            EditKind::Typing(elapsed),
            &[Change {
                range: at..at,
                text,
            }],
            Selection::caret(at + text.len()),
        )
        .unwrap();
}

fn type_ms(history: &mut History, text: &str, elapsed: u64) {
    type_at(history, text, Duration::from_millis(elapsed));
}

#[test]
fn the_same_pause_splits_fast_typing_but_not_slow_typing() {
    for (interval, remaining) in [(45, "a bé"), (230, "")] {
        let mut history = History::new(String::new());
        for (i, text) in ["a", " ", "b", "é"].into_iter().enumerate() {
            type_ms(&mut history, text, i as u64 * interval);
        }
        type_ms(&mut history, "!", 3 * interval + 350);
        assert_eq!(history.text(), "a bé!");
        assert!(history.undo());
        assert_eq!(history.text(), remaining);
        assert_eq!(history.selection(), Selection::caret(remaining.len()));
        if !remaining.is_empty() {
            assert!(history.undo());
            assert_eq!(history.text(), "");
            assert!(history.redo());
            assert_eq!(history.text(), remaining);
        }
        assert!(history.redo());
        assert_eq!(history.text(), "a bé!");
        assert_eq!(history.selection(), Selection::caret("a bé!".len()));
    }
}

#[test]
fn pauses_between_fast_typing_bursts_do_not_become_typing_samples() {
    let mut history = History::new(String::new());
    for (i, text) in ["a", "b", "c", "d"].into_iter().enumerate() {
        type_ms(&mut history, text, i as u64 * 40);
    }
    for i in 1..=4 {
        type_ms(&mut history, ".", 120 + i * 800);
    }
    for (i, text) in ["x", "y", "z"].into_iter().enumerate() {
        type_ms(&mut history, text, 3360 + i as u64 * 40);
    }
    type_ms(&mut history, "!", 4240);
    assert!(history.undo());
    assert_eq!(history.text(), "abcd....xyz");
}

#[test]
fn typing_over_a_selection_starts_a_new_burst() {
    let mut history = History::new("old".to_owned());
    let selected = Selection { anchor: 3, head: 0 };
    history.set_selection(selected).unwrap();
    history
        .apply(
            EditKind::Typing(Duration::ZERO),
            &[Change {
                range: 0..3,
                text: "é",
            }],
            Selection::caret(2),
        )
        .unwrap();
    type_ms(&mut history, " ", 50);
    assert!(history.undo());
    assert_eq!(history.text(), "old");
    assert_eq!(history.selection(), selected);
}

#[test]
fn boundaries_split_even_if_the_caret_returns_to_its_old_position() {
    let mut history = History::new(String::new());
    type_ms(&mut history, "a", 0);
    history.set_selection(Selection::caret(0)).unwrap();
    history.set_selection(Selection::caret(1)).unwrap();
    type_ms(&mut history, "b", 20);
    history.break_group();
    type_ms(&mut history, "c", 40);
    history
        .apply(
            EditKind::Command,
            &[Change {
                range: 3..3,
                text: "pasted",
            }],
            Selection::caret(9),
        )
        .unwrap();
    type_ms(&mut history, "d", 60);
    for expected in ["abcpasted", "abc", "ab", "a", ""] {
        assert!(history.undo());
        assert_eq!(history.text(), expected);
    }
    assert!(!history.undo());
}

#[test]
fn undo_and_redo_split_typing_and_a_real_edit_branches_history() {
    let mut history = History::new(String::new());
    assert!(!history.can_undo());
    assert!(!history.can_redo());
    type_ms(&mut history, "a", 0);
    history.break_group();
    type_ms(&mut history, "b", 10);
    assert!(history.can_undo());
    assert!(history.undo());
    assert!(history.can_redo());
    assert!(history.redo());
    type_ms(&mut history, "c", 20);
    assert!(history.undo());
    assert_eq!(history.text(), "ab");
    assert!(history.undo());
    assert_eq!(history.text(), "a");
    type_ms(&mut history, "!", 30);
    assert!(!history.can_redo());
    assert!(!history.redo());
    assert!(history.undo());
    assert_eq!(history.text(), "a");
}

#[test]
fn invalid_unicode_edits_and_final_selections_roll_back_without_losing_redo() {
    let mut history = History::new("é🐈".into());
    assert_eq!(history.selection(), Selection::default());
    let before = Selection { anchor: 6, head: 2 };
    history.set_selection(before).unwrap();
    type_ms(&mut history, "!", 0);
    assert!(history.undo());

    let error = history
        .set_selection(Selection { anchor: 0, head: 1 })
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    for (range, after) in [
        (2..3, before),
        (4..5, before),
        (7..7, before),
        (usize::MAX..usize::MAX, before),
        (before.anchor..before.head, before),
        (2..2, Selection { anchor: 6, head: 2 }),
    ] {
        let error = history
            .apply(
                EditKind::Command,
                &[
                    Change {
                        range: 0..2,
                        text: "λ",
                    },
                    Change { range, text: "猫" },
                ],
                after,
            )
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(history.text(), "é🐈");
        assert_eq!(history.selection(), before);
        assert!(!history.can_undo());
        assert!(history.can_redo());
    }
    assert!(
        history
            .apply(
                EditKind::Command,
                &[
                    Change {
                        range: 0..2,
                        text: "猫"
                    },
                    Change {
                        range: 2..2,
                        text: "x"
                    }
                ],
                before
            )
            .is_err()
    );
    assert_eq!(history.text(), "é🐈");
    assert_eq!(history.selection(), before);
    assert!(history.redo());
    assert_eq!(history.text(), "é!🐈");
    assert_eq!(history.selection(), Selection::caret(3));
}

#[test]
fn rejected_edits_do_not_interrupt_an_active_typing_group() {
    let mut history = History::new(String::new());
    type_ms(&mut history, "é", 0);
    assert!(history.set_selection(Selection::caret(1)).is_err());
    assert!(
        history
            .apply(
                EditKind::Typing(Duration::MAX),
                &[Change {
                    range: 2..2,
                    text: "x"
                }],
                Selection::caret(4),
            )
            .is_err()
    );
    type_ms(&mut history, " ", 20);
    assert!(history.undo());
    assert_eq!(history.text(), "");
}

#[test]
fn command_and_automatic_changes_undo_and_redo_as_one_directed_step() {
    let original = "9. caféDROP🐈\r\n1. fin";
    let mut history = History::new(original.to_owned());
    let start = original.find("DROP").unwrap();
    let before = Selection {
        anchor: start + 4,
        head: start,
    };
    let after = Selection {
        anchor: start + "\r\n10. 🐈".len(),
        head: start + 6,
    };
    history.set_selection(before).unwrap();
    history
        .apply(
            EditKind::Command,
            &[
                Change {
                    range: start..start + 4,
                    text: "\r\n10. ",
                },
                Change {
                    range: after.anchor + 2..after.anchor + 3,
                    text: "11",
                },
            ],
            after,
        )
        .unwrap();
    assert_eq!(history.text(), "9. café\r\n10. 🐈\r\n11. fin");
    assert_eq!(history.selection(), after);
    assert!(history.undo());
    assert_eq!(history.text().as_bytes(), original.as_bytes());
    assert_eq!(history.selection(), before);
    assert!(!history.can_undo());
    assert!(history.redo());
    assert_eq!(history.text(), "9. café\r\n10. 🐈\r\n11. fin");
    assert_eq!(history.selection(), after);
}

#[test]
fn no_op_edits_can_move_the_selection_without_creating_history() {
    let mut history = History::new("aé!".into());
    type_ms(&mut history, "z", 0);
    assert!(history.undo());
    let after = Selection { anchor: 4, head: 1 };
    for changes in [
        &[][..],
        &[
            Change {
                range: 1..3,
                text: "é",
            },
            Change {
                range: 4..4,
                text: "",
            },
        ],
        &[
            Change {
                range: 0..1,
                text: "猫",
            },
            Change {
                range: 3..5,
                text: "",
            },
            Change {
                range: 3..3,
                text: "é",
            },
            Change {
                range: 0..3,
                text: "a",
            },
        ],
    ] {
        history.apply(EditKind::Command, changes, after).unwrap();
        assert_eq!(history.text(), "aé!");
        assert_eq!(history.selection(), after);
        assert!(!history.can_undo());
        assert!(history.can_redo());
    }
    assert!(history.redo());
    assert_eq!(history.text(), "zaé!");
}

#[test]
fn long_pauses_do_not_train_cadence_and_elapsed_time_can_restart() {
    let mut history = History::new(String::new());
    for (i, text) in ["a", "b", "c", "d"].into_iter().enumerate() {
        type_ms(&mut history, text, i as u64 * 40);
    }
    for i in 1..=7 {
        type_ms(&mut history, ".", i * 5_000);
    }
    type_ms(&mut history, "e", 35_350);
    assert!(history.undo());
    assert_eq!(history.text(), "abcd.......");
    assert!(history.redo());
    type_at(&mut history, "x", Duration::MAX);
    type_ms(&mut history, "y", 1);
    type_ms(&mut history, "z", 2);
    assert!(history.undo());
    assert_eq!(history.text(), "abcd.......ex");
    assert!(history.undo());
    assert_eq!(history.text(), "abcd.......e");
}

#[test]
fn adjacent_typing_can_include_an_atomic_automatic_edit() {
    let mut history = History::new("7. ".into());
    history.set_selection(Selection::caret(3)).unwrap();
    type_ms(&mut history, "x", 0);
    history
        .apply(
            EditKind::Typing(Duration::from_millis(20)),
            &[
                Change {
                    range: 4..4,
                    text: "(",
                },
                Change {
                    range: 5..5,
                    text: ")",
                },
                Change {
                    range: 0..1,
                    text: "10",
                },
            ],
            Selection::caret(6),
        )
        .unwrap();
    type_ms(&mut history, "猫", 40);
    assert_eq!(history.text(), "10. x(猫)");
    assert!(history.undo());
    assert_eq!(history.text(), "7. ");
    assert_eq!(history.selection(), Selection::caret(3));
    assert!(!history.can_undo());
    assert!(history.redo());
    assert_eq!(history.text(), "10. x(猫)");
    assert_eq!(history.selection(), Selection::caret(9));
}
