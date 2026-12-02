use super::*;
use crate::document::Document;

#[test]
fn adjacent_blocks_expand_independently_and_include_unclosed_eof() {
    for (text, at, expected) in [
        ("|a|\n$$\nx\n$$", 1, 0..1),
        ("|a|\n$$\nx\n$$", 4, 1..4),
        ("$$\n", 3, 0..2),
        ("```rs\n", 6, 0..2),
        ("```\n```\n~~~\nx\n~~~", 9, 2..5),
        ("$$\n$$\n$$\nx\n$$", 6, 2..5),
    ] {
        assert_eq!(
            Document::new(text.into()).active_lines(at..at, PreviewOptions::default()),
            expected,
            "{text:?}"
        );
    }
}

#[test]
fn long_fences_only_conceal_the_first_three_source_characters() {
    let doc = Document::new("~~~~rust\nx\n~~~~\n  ```go\n```".into());
    assert_eq!(doc.presentation(0, false).text, "~rust");
    assert_eq!(doc.presentation(2, false).text, "~");
    assert_eq!(doc.presentation(3, false).text, "``go");
    assert_eq!(doc.presentation(4, false).text, "");
}

#[test]
fn preview_links_keep_clean_autolinks_and_original_tag_spelling() {
    let p = Document::new("**https://example.org** #Reading".into()).presentation(0, false);
    assert_eq!(p.preview.links[0].target, "https://example.org");
    assert_eq!(p.preview.links[1].target, "Reading");
    assert_eq!(p.preview.chips[0].kind.tag(), Some("reading"));
}

#[test]
fn underline_markers_are_hidden_without_changing_link_ranges() {
    let source = "[__字__](url) ___Հայ___";
    let doc = Document::new(source.into());
    assert_eq!(doc.presentation(0, true).text, source);
    let preview = doc.presentation(0, false);
    assert_eq!(preview.text, "字 Հայ");
    assert_eq!(preview.preview.links[0].target, "url");
    assert_eq!(&source[preview.preview.links[0].range.clone()], "__字__");
}

#[test]
fn preview_keeps_only_visible_source() {
    for (source, index, expected, block) in [
        ("# [**Հայ**](url) `猫`", 0, "Հայ 猫", BlockDecoration::None),
        (
            "~~é~~ ==猫== _a_ ***b*** $α$",
            0,
            "é 猫 a b α",
            BlockDecoration::None,
        ),
        (
            "[[甲|乙]] [[丙]] https://x #日本",
            0,
            "乙 丙 https://x #日本",
            BlockDecoration::None,
        ),
        ("- item", 0, "item", BlockDecoration::Bullet(0)),
        ("- [ ] task", 0, " task", BlockDecoration::Task(0, false)),
        ("  - [x] task", 0, "   task", BlockDecoration::Task(2, true)),
        (
            "1. ordered",
            0,
            "1. ordered",
            BlockDecoration::Ordered(3, None),
        ),
        (
            "1. [x] task",
            0,
            "1.  task",
            BlockDecoration::Ordered(3, Some(true)),
        ),
        ("> quote\nlazy", 0, "quote", BlockDecoration::Quote),
        ("> quote\nlazy", 1, "lazy", BlockDecoration::Quote),
        ("---", 0, "", BlockDecoration::Rule),
        ("---\na: b\n...", 1, "a: b", BlockDecoration::None),
        (
            "| **text** | #tag |",
            0,
            "| **text** | #tag |",
            BlockDecoration::None,
        ),
        ("```rust\nlet a = 1;\n```", 0, "rust", BlockDecoration::None),
        (
            "```rust\nlet a = 1;\n```",
            1,
            "let a = 1;",
            BlockDecoration::None,
        ),
        ("```rust\nlet a = 1;\n```", 2, "", BlockDecoration::None),
        ("$$\nα\n$$", 0, "", BlockDecoration::None),
        ("$$\nα\n$$", 1, "α", BlockDecoration::None),
    ] {
        let presentation = Document::new(source.into()).presentation(index, false);
        assert_eq!(presentation.text, expected, "{source}");
        assert_eq!(presentation.preview.decoration, block);
        assert_eq!(
            presentation.runs.last().map_or(0, |run| run.end),
            expected.len()
        );
    }
}

#[test]
fn compressed_boundaries_have_two_directional_source_edges() {
    let source = "# **é** x";
    let p = Document::new(source.into()).presentation(0, false);
    let map = &p.preview.map;
    assert_eq!(map.hidden(), [0..4, 6..8]);
    for (display, left, right) in [(0, 0, 4), (2, 6, 8), (3, 9, 9), (4, 10, 10)] {
        assert_eq!(map.to_source(display, false), left);
        assert_eq!(map.to_source(display, true), right);
        assert_eq!(map.to_display(left), display);
        assert_eq!(map.to_display(right), display);
    }
    assert_eq!(map.snap(2, true), 4);
    assert_eq!(map.snap(7, false), 6);
}

#[test]
fn links_and_chips_keep_semantic_ranges_with_nested_markup() {
    let source = "[**é** `猫`](https://x) [[Note|Alias]] #日本 http://y";
    let p = Document::new(source.into()).presentation(0, false);
    let map = &p.preview.map;
    let links: Vec<_> = p
        .preview
        .links
        .iter()
        .map(|link| {
            (
                &p.text[map.to_display(link.range.start)..map.to_display(link.range.end)],
                link.kind,
                link.target.as_str(),
            )
        })
        .collect();
    assert_eq!(
        links,
        [
            ("é 猫", LinkKind::Url, "https://x"),
            ("Alias", LinkKind::Wiki, "Note"),
            ("#日本", LinkKind::Tag, "日本"),
            ("http://y", LinkKind::Url, "http://y")
        ]
    );
    assert_eq!(
        p.preview
            .chips
            .iter()
            .map(|chip| &source[chip.range.clone()])
            .collect::<Vec<_>>(),
        ["猫", "#日本"]
    );
    assert_eq!(
        Document::new("`#code`\n```\n#code\n```".into())
            .presentation(2, false)
            .preview
            .chips
            .len(),
        0
    );
}

#[test]
fn active_range_expands_both_touched_edges() {
    let text = "intro\n|a|\n|---|\nbody\n$$\nx\n$$\n\n```js\nx\n```\nafter";
    let doc = Document::new(text.into());
    let at = |needle| text.find(needle).unwrap();
    assert_eq!(doc.active_lines(0..0, PreviewOptions::default()), 0..1);
    assert_eq!(
        doc.active_lines(at("|---|")..at("|---|"), PreviewOptions::default()),
        1..3
    );
    assert_eq!(
        doc.active_lines(at("|---|")..at("\nx\n") + 2, PreviewOptions::default()),
        1..7
    );
    assert_eq!(
        doc.active_lines(at("```js")..at("```js"), PreviewOptions::default()),
        8..11
    );
    assert_eq!(
        doc.active_lines(0..at("|a|"), PreviewOptions::default()),
        0..1
    );
    assert_eq!(
        doc.active_lines(
            0..0,
            PreviewOptions {
                live_preview_enabled: false,
                always_preview: false
            }
        ),
        0..12
    );
    assert!(
        doc.active_lines(
            0..0,
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            }
        )
        .is_empty()
    );
}
