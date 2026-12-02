use super::*;
use crate::document::Document;
use editor_core::LineEdit;
use markdown::BlockScan;
use std::rc::Rc;

#[test]
fn unrelated_line_edits_reuse_table_splits_and_image_parses() {
    let tail = "\n\n| a |\n| b |\n\n![[image.bmp]]\n\n| c |";
    let mut doc = Document::new(format!("intro{tail}"));
    let original = Rc::clone(doc.table(2).unwrap());
    doc.update(
        format!("split\nintro{tail}"),
        &[LineEdit {
            old_lines: 0..1,
            new_lines: 0..2,
        }],
    );
    assert!(Rc::ptr_eq(&original, doc.table(3).unwrap()));
    assert_eq!(doc.replacement_parses, (0, 2));
    assert_eq!(doc.image(6), Some("image.bmp"));
    assert_eq!(doc.image_lines("image.bmp"), [6]);
    let edited = format!("split\nintro{}", tail.replace("image.bmp", "new.bmp"));
    doc.update(
        edited,
        &[LineEdit {
            old_lines: 6..7,
            new_lines: 6..7,
        }],
    );
    assert_eq!(doc.replacement_parses, (0, 1));
    assert!(doc.image_lines("image.bmp").is_empty());
    assert_eq!(doc.image_lines("new.bmp"), [6]);
}

fn styled(text: &str, index: usize) -> Presentation {
    Document::new(text.to_owned()).presentation(index, true)
}

fn check(text: &str, index: usize, expected: &[(&str, Face, Ink, bool, bool, bool, bool)]) {
    let presentation = styled(text, index);
    let scan = BlockScan::scan(text);
    let source = &text[scan.lines[index].content_range.clone()];
    let mut start = 0;
    let actual: Vec<_> = presentation
        .runs
        .iter()
        .map(|run| {
            let value = &source[start..run.end];
            start = run.end;
            let style = run.style;
            (
                value,
                style.face,
                style.ink,
                style.bold,
                style.italic,
                style.strike,
                style.highlight,
            )
        })
        .collect();
    assert_eq!(actual, expected, "{source:?}");
    assert_eq!(start, source.len());
}

#[test]
fn headings_links_and_nested_traits_keep_source_and_utf8() {
    use Face::*;
    use Ink::*;
    check(
        "# [**Հայ**](https://x) `猫`",
        0,
        &[
            ("# [**", Heading(1), Muted, false, false, false, false),
            ("Հայ", Heading(1), Accent, true, false, false, false),
            ("**](", Heading(1), Muted, false, false, false, false),
            ("https://x", Heading(1), Accent, false, false, false, false),
            (")", Heading(1), Muted, false, false, false, false),
            (" ", Heading(1), Text, false, false, false, false),
            ("`猫`", Code, Muted, false, false, false, false),
        ],
    );
    check(
        "> _**Հայ**_ ***猫***",
        0,
        &[
            ("> _", Quote, Muted, false, false, false, false),
            ("**", Quote, Muted, false, true, false, false),
            ("Հայ", Quote, Muted, true, true, false, false),
            ("**", Quote, Muted, false, true, false, false),
            ("_ ***", Quote, Muted, false, false, false, false),
            ("猫", Quote, Muted, true, true, false, false),
            ("***", Quote, Muted, false, false, false, false),
        ],
    );
    check(
        "> quote\ncontinues",
        1,
        &[("continues", Quote, Muted, false, false, false, false)],
    );
}

#[test]
fn inline_styles_and_markers_keep_source() {
    use Face::*;
    use Ink::*;
    check(
        "~~猫~~ ==é== $α$ [[甲|乙]] https://x #日本",
        0,
        &[
            ("~~", Body, Muted, false, false, false, false),
            ("猫", Body, Muted, false, false, true, false),
            ("~~", Body, Muted, false, false, false, false),
            (" ", Body, Text, false, false, false, false),
            ("==", Body, Muted, false, false, false, false),
            ("é", Body, Text, false, false, false, true),
            ("==", Body, Muted, false, false, false, false),
            (" ", Body, Text, false, false, false, false),
            ("$", Body, Muted, false, false, false, false),
            ("α", Body, Math, false, true, false, false),
            ("$", Body, Muted, false, false, false, false),
            (" ", Body, Text, false, false, false, false),
            ("[[", Body, Muted, false, false, false, false),
            ("甲", Body, Accent, false, false, false, false),
            ("|", Body, Muted, false, false, false, false),
            ("乙", Body, Accent, false, false, false, false),
            ("]]", Body, Muted, false, false, false, false),
            (" ", Body, Text, false, false, false, false),
            ("https://x", Body, Accent, false, false, false, false),
            (" #日本", Body, Text, false, false, false, false),
        ],
    );
    check(
        "> #日本",
        0,
        &[
            ("> ", Quote, Muted, false, false, false, false),
            ("#日本", Quote, Text, false, false, false, false),
        ],
    );
}

#[test]
fn block_and_task_roles_keep_source() {
    use Face::*;
    use Ink::*;
    check(
        "- [x] **猫**",
        0,
        &[
            ("- ", Unordered, Accent, false, false, false, false),
            ("[x]", Code, Muted, false, false, false, false),
            (" ", Body, Text, false, false, false, false),
            ("**", Body, Muted, false, false, true, false),
            ("猫", Body, Muted, true, false, true, false),
            ("**", Body, Muted, false, false, true, false),
        ],
    );
    check(
        "1. [ ] α",
        0,
        &[
            ("1. ", Ordered, Accent, false, false, false, false),
            ("[ ]", Code, Accent, false, false, false, false),
            (" α", Body, Text, false, false, false, false),
        ],
    );
    check(
        "---",
        0,
        &[("---", Body, Muted, false, false, false, false)],
    );
    let front = "---\nname: 猫\n...\n";
    for (index, text) in ["---", "name: 猫", "..."].into_iter().enumerate() {
        check(
            front,
            index,
            &[(text, Code, Muted, false, false, false, false)],
        );
    }
    check(
        "|猫|",
        0,
        &[
            ("|", Code, Muted, false, false, false, false),
            ("猫", Code, Text, false, false, false, false),
            ("|", Code, Muted, false, false, false, false),
        ],
    );
    check(
        "|:-|",
        0,
        &[("|:-|", Code, Muted, false, false, false, false)],
    );
    let fence = "```rs\nlet α = 1;\n```";
    check(
        fence,
        0,
        &[("```rs", Code, Muted, false, false, false, false)],
    );
    check(
        fence,
        1,
        &[
            (
                "let",
                Code,
                Syntax(CodeKind::Keyword),
                false,
                false,
                false,
                false,
            ),
            (" α = ", Code, Text, false, false, false, false),
            (
                "1",
                Code,
                Syntax(CodeKind::Number),
                false,
                false,
                false,
                false,
            ),
            (";", Code, Text, false, false, false, false),
        ],
    );
    check(
        fence,
        2,
        &[("```", Code, Muted, false, false, false, false)],
    );
    check(
        "$$\nα+1\n$$",
        1,
        &[("α+1", Body, Math, false, true, false, false)],
    );
}
