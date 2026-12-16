use noiets_history::{EditKind, History};
use pulldown_cmark::Alignment;

use super::*;

fn vim_edit(original: &str, head: usize, direction: char) -> History {
    let initial = Selection::caret(head);
    let Some(Command::Edit { range, text, caret }) = vim_command(original, initial, direction)
    else {
        panic!("expected a table edit for {direction}");
    };
    let mut changes = vec![Change { range, text: &text }];
    let selection = Selection::caret(caret);
    let (padding, selection) =
        formatting(original, &changes, selection).unwrap_or_else(|| (Vec::new(), selection));
    changes.extend(padding.iter().map(|(range, text)| Change {
        range: range.clone(),
        text,
    }));

    let mut history = History::new(original.into());
    history.set_selection(initial).unwrap();
    history
        .apply(EditKind::Command, &changes, selection)
        .unwrap();
    let edited = history.text().to_owned();
    assert_ne!(edited, original);
    assert!(history.undo());
    assert_eq!((history.text(), history.selection()), (original, initial));
    assert!(!history.can_undo());
    assert!(history.redo());
    assert_eq!(
        (history.text(), history.selection()),
        (edited.as_str(), selection)
    );
    history
}

fn rows<'a>(text: &'a str, table: &Table) -> Vec<Vec<&'a str>> {
    table
        .rows
        .iter()
        .map(|row| row.cells.iter().map(|cell| &text[cell.clone()]).collect())
        .collect()
}

#[test]
fn vim_navigates_physical_cells_without_mutating_or_landing_on_the_delimiter() {
    let text = "intro\r\n\r\n| 雪 \\| 冬 | `a|b` | Qty |\r\n| :- | -: | :-: |\r\n| lone |\r\n| x | y | z |";
    let header = text.find("`a|b`").unwrap();
    let delimiter = text.find("-: | :-:").unwrap();
    let lone = text.find("lone").unwrap();
    for (head, direction, expected) in [
        (header + 2, 'h', text.find('雪').unwrap()),
        (text.find("\\|").unwrap() + 1, 'l', header),
        (header, 'j', lone),
        (lone, 'k', text.find('雪').unwrap()),
        (delimiter, 'k', header),
        (delimiter, 'j', lone),
        (delimiter, 'l', text.find("Qty").unwrap()),
    ] {
        let selection = Selection { anchor: 0, head };
        assert!(
            matches!(vim_command(text, selection, direction), Some(Command::Move(caret)) if caret == expected)
        );
    }
    for direction in ['h', 'j', 'k', 'l'] {
        assert!(vim_command(text, Selection::caret(0), direction).is_none());
    }
}

#[test]
fn vim_up_from_header_keeps_alignment_and_moves_old_header_to_first_data_row() {
    let text = "  | 雪 \\| 冬 | `a|b` |\r\n  | :- | -: |\r\n  | a | b |\r\n\r\nnext";
    let head = text.find("`a|b`").unwrap();
    let history = vim_edit(text, head, 'k');
    let edited = history.text();
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].alignments, [Alignment::Left, Alignment::Right]);
    let content = rows(edited, &parsed[0]);
    assert_eq!(content[0], ["", ""]);
    assert_eq!(content[2], ["雪 \\| 冬", "`a|b`"]);
    assert_eq!(content[3], ["a", "b"]);
    assert_eq!(history.selection().head, parsed[0].rows[0].cells[1].start);
    assert!(edited.ends_with("\r\n\r\nnext"));
    assert_eq!(edited.matches('\n').count(), edited.matches("\r\n").count());
}

#[test]
fn vim_down_starts_an_isolated_header_from_inside_a_cell_and_appends_at_bottom() {
    let text = "  | Name | `a|b` |\r\n\r\nplain";
    let head = text.find("`a|b`").unwrap();
    assert!(command(text, Selection::caret(head), Key::Enter).is_none());
    let history = vim_edit(text, head, 'j');
    let edited = history.text();
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(parsed.len(), 1);
    assert_eq!(rows(edited, &parsed[0])[0], ["Name", "`a|b`"]);
    assert_eq!(parsed[0].rows.len(), 3);
    assert_eq!(history.selection().head, parsed[0].rows[2].cells[1].start);
    let appended = vim_edit(edited, history.selection().head, 'j');
    let edited = appended.text();
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(parsed[0].rows.len(), 4);
    assert_eq!(appended.selection().head, parsed[0].rows[3].cells[1].start);
    assert!(edited.ends_with("\r\n\r\nplain"));
    assert_eq!(edited.matches('\n').count(), edited.matches("\r\n").count());
    assert!(vim_command("```\n| a | b |\n```", Selection::caret(6), 'j').is_none());
}

#[test]
fn enter_does_not_create_a_table_in_multiline_html_or_display_math() {
    for (text, first_row) in [
        ("| <span title=\"a | b |\nend\">", 0),
        ("$$\n| x | y |\n$$", 1),
    ] {
        let view = lines(text);
        let selection = Selection::caret(view[first_row].range.end);
        assert!(command(text, selection, Key::Enter).is_none(), "{text:?}");
    }
}

#[test]
fn vim_grows_column_edges_without_losing_ragged_or_implicit_cells() {
    let text = "first | key\r\n:- | -:\r\n| a |\r\nleft | `x|y` | extra\r\n| lonely \\";
    let left = vim_edit(text, text.find("left").unwrap(), 'h');
    let edited = left.text();
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(
        parsed[0].alignments,
        [Alignment::None, Alignment::Left, Alignment::Right]
    );
    let content = rows(edited, &parsed[0]);
    assert_eq!(content[0], ["", "first", "key"]);
    assert_eq!(content[2], ["", "a"]);
    assert_eq!(content[3], ["", "left", "`x|y`", "extra"]);
    assert_eq!(left.selection().head, parsed[0].rows[3].cells[0].start);

    let right = vim_edit(text, text.find("extra").unwrap(), 'l');
    let edited = right.text();
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(
        parsed[0].alignments,
        [
            Alignment::Left,
            Alignment::Right,
            Alignment::None,
            Alignment::None
        ]
    );
    let content = rows(edited, &parsed[0]);
    assert_eq!(content[0], ["first", "key", "", ""]);
    assert_eq!(content[2], ["a"]);
    assert_eq!(content[3], ["left", "`x|y`", "extra", ""]);
    assert_eq!(content[4], ["lonely \\"]);
    assert_eq!(right.selection().head, parsed[0].rows[3].cells[3].start);
}

#[test]
fn vim_right_fills_a_ragged_row_before_growing_the_table() {
    let text = "| A   | B   |\n| :-- | --: |\n| a   |\n| x   | y   |";
    let history = vim_edit(text, text.find("a   ").unwrap(), 'l');
    let edited = history.text();
    assert_eq!(
        edited,
        "| A   | B   |\n| :-- | --: |\n| a   |     |\n| x   | y   |"
    );
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(history.selection().head, parsed[0].rows[2].cells[1].start);

    let extended = vim_edit(edited, history.selection().head, 'l');
    let edited = extended.text();
    let parsed = table::tables(edited, &lines(edited));
    assert_eq!(
        parsed[0].alignments,
        [Alignment::Left, Alignment::Right, Alignment::None]
    );
    assert_eq!(rows(edited, &parsed[0])[3], ["x", "y", ""]);
    assert_eq!(extended.selection().head, parsed[0].rows[2].cells[2].start);
}

#[test]
fn explicit_insert_column_still_pads_short_rows() {
    let text = "| a | b |\n|-|-|\n| y |";
    let head = text.find('b').unwrap();
    let Some(Command::Edit { text, .. }) = command(text, Selection::caret(head), Key::InsertColumn)
    else {
        panic!("expected a column edit");
    };
    assert_eq!(text, "| a | b |  |\n|-|-| --- |\n| y |  |  |");
}
