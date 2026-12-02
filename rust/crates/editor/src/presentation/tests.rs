use super::*;
use crate::document::Document;
use markdown::BlockScan;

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
fn only_preview_tag_runs_carry_badge_sizing() {
    for (source, face) in [
        ("start #Tag end", Face::Body),
        ("# start #Tag end", Face::Heading(1)),
        ("> start #Tag end", Face::Quote),
        ("- start #Tag end", Face::Body),
        ("- [x] start #Tag end", Face::Body),
        ("| #Tag | end |", Face::Code),
    ] {
        let doc = Document::new(source.into());
        for raw in [false, true] {
            let p = doc.presentation(0, raw);
            let mut start = 0;
            let appearance = TagChipAppearance::default();
            let badges = p
                .runs
                .iter()
                .filter_map(|run| {
                    let text = &p.text[start..run.end];
                    start = run.end;
                    let base = gpui::px(16.);
                    let size = run.style.text_size(base, appearance);
                    (size != base).then_some((text, run.style.face, size))
                })
                .collect::<Vec<_>>();
            if raw || face == Face::Code {
                assert!(badges.is_empty(), "{source}");
            } else {
                assert_eq!(badges, [("#Tag", face, gpui::px(14.))], "{source}");
            }
        }
    }
}

#[test]
fn underline_combines_without_changing_faces_or_ink() {
    for (source, content, face, ink, traits) in [
        ("__猫__", "猫", Face::Body, Ink::Text, [false; 4]),
        (
            "___猫___",
            "猫",
            Face::Body,
            Ink::Text,
            [false, true, false, false],
        ),
        (
            "**bold __猫__**",
            "猫",
            Face::Body,
            Ink::Text,
            [true, false, false, false],
        ),
        (
            "__under *猫*__",
            "猫",
            Face::Body,
            Ink::Text,
            [false, true, false, false],
        ),
        (
            "~~__猫__~~",
            "猫",
            Face::Body,
            Ink::Muted,
            [false, false, true, false],
        ),
        (
            "==__猫__==",
            "猫",
            Face::Body,
            Ink::Text,
            [false, false, false, true],
        ),
        (
            "# [__猫__](url)",
            "猫",
            Face::Heading(1),
            Ink::Accent,
            [false; 4],
        ),
        ("> __猫__", "猫", Face::Quote, Ink::Muted, [false; 4]),
        ("- __猫__", "猫", Face::Body, Ink::Text, [false; 4]),
    ] {
        let doc = Document::new(source.into());
        for raw in [true, false] {
            let p = doc.presentation(0, raw);
            let start = p.text.find(content).unwrap();
            let style = p.runs.iter().find(|run| run.end > start).unwrap().style;
            assert!(style.underline, "{source:?}, raw={raw}");
            assert_eq!((style.face, style.ink), (face, ink));
            assert_eq!(
                [style.bold, style.italic, style.strike, style.highlight],
                traits
            );
        }
    }
    let raw = styled("__猫__", 0);
    assert_eq!(
        raw.runs
            .iter()
            .map(|run| (run.end, run.style.ink, run.style.underline))
            .collect::<Vec<_>>(),
        [
            (2, Ink::Muted, false),
            (5, Ink::Text, true),
            (7, Ink::Muted, false)
        ]
    );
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
