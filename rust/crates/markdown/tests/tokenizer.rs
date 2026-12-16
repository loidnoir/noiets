use markdown::{
    BlockScan, Line, LineKind, TaskMarker, Token, TokenKind, changed_line_span, inline_tokens,
    line_tokens,
};

fn tokens(doc: &str) -> Vec<Token> {
    BlockScan::scan(doc)
        .lines
        .iter()
        .flat_map(|line| line_tokens(doc, line))
        .collect()
}

fn first(doc: &str, kind: TokenKind) -> Option<&str> {
    tokens(doc)
        .into_iter()
        .find(|token| token.kind == kind)
        .map(|token| &doc[token.range])
}

fn kinds(doc: &str) -> Vec<LineKind> {
    BlockScan::scan(doc)
        .lines
        .into_iter()
        .map(|line| line.kind)
        .collect()
}

#[test]
fn heading_levels() {
    for level in 1..=6 {
        let marker = format!("{} ", "#".repeat(level));
        let doc = format!("{marker}Title");
        assert_eq!(
            kinds(&doc),
            [LineKind::Heading {
                level,
                marker_range: 0..marker.len(),
                text_range: marker.len()..doc.len(),
            }]
        );
    }
}

#[test]
fn seven_hashes_is_paragraph() {
    assert_eq!(kinds("####### nope"), [LineKind::Paragraph]);
}

#[test]
fn hash_without_space_is_not_heading() {
    assert_eq!(kinds("#tag not heading"), [LineKind::Paragraph]);
}

#[test]
fn fenced_code_block() {
    assert_eq!(
        kinds("```swift\nlet x = 1\n```\nafter"),
        [
            LineKind::FenceDelimiter {
                language: Some("swift".into())
            },
            LineKind::Code {
                language: Some("swift".into())
            },
            LineKind::FenceDelimiter { language: None },
            LineKind::Paragraph,
        ]
    );
}

#[test]
fn unclosed_fence_swallows_rest() {
    assert_eq!(
        kinds("```\ncode\nstill code")[1..],
        [const { LineKind::Code { language: None } }; 2]
    );
}

#[test]
fn emphasis_markers_inside_fence_stay_code() {
    let doc = "```\n**not bold**\n```";
    assert_eq!(first(doc, TokenKind::Bold), None);
    assert_eq!(
        first(doc, TokenKind::CodeContent { language: None }),
        Some("**not bold**")
    );
}

#[test]
fn multi_line_math_block() {
    assert_eq!(
        kinds("$$\nNPV = \\sum_{t=1}^{n} x\n$$\nafter"),
        [
            LineKind::MathDelimiter,
            LineKind::MathBlockContent,
            LineKind::MathDelimiter,
            LineKind::Paragraph,
        ]
    );
}

#[test]
fn math_block_keeps_blank_and_markup_lines() {
    let doc = "$$\na + b\n\n**raw**\n$$";
    assert_eq!(kinds(doc)[1..4], [const { LineKind::MathBlockContent }; 3]);
    assert_eq!(kinds(doc)[4], LineKind::MathDelimiter);
    assert_eq!(first(doc, TokenKind::Bold), None);
}

#[test]
fn unclosed_math_swallows_rest() {
    assert_eq!(
        kinds("$$\nx = 1\nstill math")[1..],
        [const { LineKind::MathBlockContent }; 2]
    );
}

#[test]
fn inline_dollar_stays_paragraph() {
    assert_eq!(kinds("cost is $5 or $10"), [LineKind::Paragraph]);
}

#[test]
fn frontmatter_lines() {
    assert_eq!(
        kinds("---\ntitle: X\n---\nbody"),
        [
            LineKind::FrontmatterDelimiter,
            LineKind::FrontmatterContent,
            LineKind::FrontmatterDelimiter,
            LineKind::Paragraph,
        ]
    );
}

#[test]
fn hr_versus_list() {
    assert_eq!(kinds("---"), [LineKind::HorizontalRule]);
    assert_eq!(kinds("- - -"), [LineKind::HorizontalRule]);
    assert!(matches!(kinds("- item")[0], LineKind::ListItem { .. }));
}

#[test]
fn task_list_items() {
    let doc = "- [x] done\n- [ ] open\n- plain";
    let lines = BlockScan::scan(doc).lines;
    for (line, expected) in lines
        .iter()
        .zip([Some((true, "[x]")), Some((false, "[ ]")), None])
    {
        let LineKind::ListItem { task, .. } = &line.kind else {
            panic!("expected list item")
        };
        assert_eq!(
            task.as_ref()
                .map(|task| (task.checked, &doc[task.range.clone()])),
            expected
        );
    }
}

#[test]
fn ordered_list() {
    assert_eq!(
        kinds("12. twelve"),
        [LineKind::ListItem {
            marker_range: 0..4,
            ordered: true,
            task: None,
            content_start: 4,
        }]
    );
}

#[test]
fn blockquote() {
    let doc = "> quoted **bold**";
    assert_eq!(
        kinds(doc),
        [LineKind::Blockquote {
            marker_range: 0..2,
            content_start: 2
        }]
    );
    assert_eq!(first(doc, TokenKind::Bold), Some("bold"));
}

#[test]
fn table_rows() {
    assert_eq!(
        kinds("| a | b |\n| --- | :-: |\n| 1 | 2 |"),
        [
            LineKind::TableRow,
            LineKind::TableDelimiterRow,
            LineKind::TableRow,
        ]
    );
}

#[test]
fn bold_italic_nesting() {
    let doc = "**bold *inner* bold**";
    assert_eq!(first(doc, TokenKind::Bold), Some("bold *inner* bold"));
    assert_eq!(first(doc, TokenKind::Italic), Some("inner"));
    assert_eq!(
        tokens(doc)
            .iter()
            .filter(|token| token.kind == TokenKind::EmphasisMarker)
            .count(),
        4
    );
}

#[test]
fn triple_emphasis() {
    assert_eq!(first("***both***", TokenKind::BoldItalic), Some("both"));
}

#[test]
fn unmatched_emphasis_stays_literal() {
    assert!(tokens("just an *asterisk").is_empty());
    assert!(tokens("2 * 3 = 6").is_empty());
}

#[test]
fn underscore_needs_word_boundary() {
    assert!(tokens("snake_case_name").is_empty());
    assert_eq!(first("_italic_", TokenKind::Italic), Some("italic"));
}

#[test]
fn underscore_underline_preserves_emphasis_token_order() {
    use TokenKind::*;
    for (source, expected) in [
        (
            "_字_",
            vec![(EmphasisMarker, "_"), (Italic, "字"), (EmphasisMarker, "_")],
        ),
        (
            "*字*",
            vec![(EmphasisMarker, "*"), (Italic, "字"), (EmphasisMarker, "*")],
        ),
        (
            "**字**",
            vec![(EmphasisMarker, "**"), (Bold, "字"), (EmphasisMarker, "**")],
        ),
        (
            "***字***",
            vec![
                (EmphasisMarker, "***"),
                (BoldItalic, "字"),
                (EmphasisMarker, "***"),
            ],
        ),
        (
            "__字🙂__",
            vec![
                (EmphasisMarker, "__"),
                (Underline, "字🙂"),
                (EmphasisMarker, "__"),
            ],
        ),
        (
            "___Հայ___",
            vec![
                (EmphasisMarker, "___"),
                (UnderlineItalic, "Հայ"),
                (EmphasisMarker, "___"),
            ],
        ),
        (
            "[___字___](https://x/__a__)",
            vec![
                (LinkBracket, "["),
                (LinkText, "___字___"),
                (EmphasisMarker, "___"),
                (UnderlineItalic, "字"),
                (EmphasisMarker, "___"),
                (LinkBracket, "]("),
                (LinkUrl, "https://x/__a__"),
                (LinkBracket, ")"),
            ],
        ),
    ] {
        let actual = tokens(source)
            .into_iter()
            .map(|token| (token.kind, &source[token.range]))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected, "{source:?}");
    }
}

#[test]
fn underline_combines_with_nested_styles_and_block_roles() {
    use TokenKind::*;
    for (source, outer, outer_text, inner, inner_text) in [
        (
            "**bold __underlined__**",
            Bold,
            "bold __underlined__",
            Underline,
            "underlined",
        ),
        (
            "__under *italic*__",
            Underline,
            "under *italic*",
            Italic,
            "italic",
        ),
        ("~~__x__~~", Strikethrough, "__x__", Underline, "x"),
    ] {
        assert_eq!(first(source, outer), Some(outer_text));
        assert_eq!(first(source, inner), Some(inner_text));
    }
    for source in ["# __x__", "> __x__", "- __x__", "- [x] __x__"] {
        assert_eq!(first(source, Underline), Some("x"));
    }
}

#[test]
fn opening_emphasis_run_followed_by_whitespace_is_literal() {
    for source in ["__ a__", "___ a___", "** a**", "***\ta***", "**** a****"] {
        assert!(tokens(source).is_empty(), "{source:?}");
    }
}

#[test]
fn underline_respects_underscore_delimiter_rules() {
    for source in [
        "snake__case__name",
        "a__x__",
        "__x__b",
        "__ x __",
        "__x __",
        "__x\ny__",
        r"\__x__",
        r"__x\__",
        "`__x__`",
        "$__x__$",
        "[[__x__|__y__]]",
        "#tag__x__",
    ] {
        assert!(
            tokens(source).iter().all(|token| !matches!(
                token.kind,
                TokenKind::Underline | TokenKind::UnderlineItalic
            )),
            "{source:?}"
        );
    }
    assert_eq!(first("__x__!", TokenKind::Underline), Some("x"));
}

#[test]
fn code_span_suppresses_emphasis() {
    let doc = "`a *b* c`";
    assert_eq!(first(doc, TokenKind::Italic), None);
    assert_eq!(first(doc, TokenKind::InlineCode), Some("a *b* c"));
}

#[test]
fn double_backtick_code() {
    assert_eq!(first("`` a`b ``", TokenKind::InlineCode), Some(" a`b "));
}

#[test]
fn unmatched_backtick_run_stays_literal() {
    for doc in ["before ```not code`` after", "before ``not code` after"] {
        assert!(tokens(doc).is_empty());
    }
}

#[test]
fn strikethrough_and_highlight() {
    assert_eq!(first("~~gone~~", TokenKind::Strikethrough), Some("gone"));
    assert_eq!(first("==hot==", TokenKind::Highlight), Some("hot"));
}

#[test]
fn wiki_link() {
    assert_eq!(
        first("see [[My Note]] ok", TokenKind::WikiLinkTarget),
        Some("My Note")
    );
}

#[test]
fn wiki_link_with_alias() {
    let doc = "[[Real Page|shown text]]";
    assert_eq!(first(doc, TokenKind::WikiLinkTarget), Some("Real Page"));
    assert_eq!(first(doc, TokenKind::WikiLinkAlias), Some("shown text"));
}

#[test]
fn markdown_link() {
    let doc = "a [text](https://x.com/p_(y)) b";
    assert_eq!(first(doc, TokenKind::LinkText), Some("text"));
    assert_eq!(first(doc, TokenKind::LinkUrl), Some("https://x.com/p_(y)"));
}

#[test]
fn image_link() {
    let doc = "![alt](img.png)";
    assert_eq!(first(doc, TokenKind::LinkText), Some("alt"));
    assert_eq!(first(doc, TokenKind::LinkUrl), Some("img.png"));
    assert_eq!(first(doc, TokenKind::LinkBracket), Some("!["));
}

#[test]
fn emphasis_inside_link_text() {
    assert_eq!(first("[has *it*](u)", TokenKind::Italic), Some("it"));
}

#[test]
fn tags() {
    let doc = "work on #proj/sub and #dev-2 now";
    let names: Vec<_> = tokens(doc)
        .into_iter()
        .filter(|token| token.kind == TokenKind::TagName)
        .map(|token| &doc[token.range])
        .collect();
    assert_eq!(names, ["proj/sub", "dev-2"]);
}

#[test]
fn numeric_only_or_midword_is_not_tag() {
    assert!(tokens("#123").is_empty());
    assert!(tokens("c#4x").is_empty());
}

#[test]
fn heading_text_gets_inline_tokens() {
    assert_eq!(
        first("## With `code` inside", TokenKind::InlineCode),
        Some("code")
    );
}

#[test]
fn inline_and_display_math() {
    assert_eq!(
        first("$e^x$", TokenKind::MathContent { display: false }),
        Some("e^x")
    );
    assert_eq!(
        first("$$\\int x$$", TokenKind::MathContent { display: true }),
        Some("\\int x")
    );
}

#[test]
fn currency_is_not_math() {
    assert!(tokens("$5 and $10").is_empty());
    assert!(tokens("costs $1,299.99 today").is_empty());
}

#[test]
fn style_closers_skip_link_destinations_but_not_labels() {
    for (source, label, destination) in [
        ("*see [__x__](a*b) tail*", "[__x__]", "a*b"),
        ("*see ![__x__](a(b*c)) tail*", "![__x__]", "a(b*c)"),
    ] {
        let content = format!("see {label}({destination}) tail");
        assert_eq!(first(source, TokenKind::Italic), Some(content.as_str()));
        assert_eq!(first(source, TokenKind::Underline), Some("x"));
        assert_eq!(first(source, TokenKind::LinkUrl), Some(destination));
    }
}

#[test]
fn style_closers_skip_opaque_inline_spans() {
    use TokenKind::*;
    for (source, style, contents, opaque, inside) in [
        (
            "__see [[page__|label]]__",
            Underline,
            "see [[page__|label]]",
            WikiLinkTarget,
            "page__",
        ),
        (
            "**before `code**stuff` after**",
            Bold,
            "before `code**stuff` after",
            InlineCode,
            "code**stuff",
        ),
        (
            "*before $a*b$ after*",
            Italic,
            "before $a*b$ after",
            MathContent { display: false },
            "a*b",
        ),
        (
            "~~see [[page~~|label]]~~",
            Strikethrough,
            "see [[page~~|label]]",
            WikiLinkAlias,
            "label",
        ),
        (
            "==see https://host/a==b after==",
            Highlight,
            "see https://host/a==b after",
            LinkUrl,
            "https://host/a==b",
        ),
        (
            "**see https://host/a** after**",
            Bold,
            "see https://host/a** after",
            LinkUrl,
            "https://host/a**",
        ),
    ] {
        assert_eq!(first(source, style), Some(contents), "{source}");
        assert_eq!(first(source, opaque), Some(inside), "{source}");
    }
}

#[test]
fn autolink_stops_at_reserved_markup() {
    assert_eq!(
        first("**https://example.org**", TokenKind::LinkUrl),
        Some("https://example.org")
    );
    assert_eq!(
        first("[https://example.org](outer)", TokenKind::LinkUrl),
        Some("https://example.org")
    );
}

#[test]
fn autolink() {
    assert_eq!(
        first("see https://example.com/a. and more", TokenKind::LinkUrl),
        Some("https://example.com/a")
    );
}

#[test]
fn escaped_markers_stay_literal() {
    assert!(tokens("\\*not italic\\*").is_empty());
}

#[test]
fn subrange_matches_full() {
    let doc = "---\ntitle: T\n---\n# Head **b**\npara with [[link]] and #tag\n```py\ncode *x*\n```\n- [x] done *it*\n> quote `c`\n| a | b |";
    let scan = BlockScan::scan(doc);
    let full = tokens(doc);
    for (i, line) in scan.lines.iter().enumerate() {
        let expected: Vec<_> = full
            .iter()
            .filter(|token| line.range.contains(&token.range.start))
            .cloned()
            .collect();
        assert_eq!(line_tokens(doc, line), expected, "line {i}");
    }
}

fn relative_tokens(doc: &str, line: &Line) -> Vec<Token> {
    line_tokens(doc, line)
        .into_iter()
        .map(|Token { kind, range }| Token {
            kind,
            range: range.start - line.range.start..range.end - line.range.start,
        })
        .collect()
}

struct Rng(u64);

impl Rng {
    fn index(&mut self, len: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % len as u64) as usize
    }
}

#[test]
fn seeded_edits_cover_all_changed_lines() {
    let mut doc =
        "# Title\ntext **bold** and *it*\n```\nfence\n```\n- list [[x]]\nplain #tag".to_owned();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let alphabet = b"ab*`#-[]$ \n_~=";
    for round in 0..300 {
        let insert_at = rng.index(doc.len() + 1);
        let mut new = doc.clone();
        new.insert(insert_at, char::from(alphabet[rng.index(alphabet.len())]));
        let old_scan = BlockScan::scan(&doc);
        let new_scan = BlockScan::scan(&new);
        let span = changed_line_span(
            &old_scan.structure_signature(),
            &new_scan.structure_signature(),
        );
        let raw_edited = new_scan.line_indices_intersecting(insert_at..insert_at + 1);
        let edited = *raw_edited.start()..=*raw_edited.end() + 1;
        let line_delta = new_scan.lines.len() - old_scan.lines.len();
        for (i, line) in new_scan.lines.iter().enumerate() {
            if span.contains(&i) || edited.contains(&i) {
                continue;
            }
            let old_index = if line.range.start < insert_at {
                i
            } else {
                i - line_delta
            };
            assert_eq!(
                relative_tokens(&new, line),
                relative_tokens(&doc, &old_scan.lines[old_index]),
                "round {round}, line {i}"
            );
        }
        doc = new;
    }
}

#[test]
fn line_model_and_lookup_include_final_empty_line() {
    let empty = Line {
        range: 0..0,
        content_range: 0..0,
        kind: LineKind::Blank,
    };
    assert_eq!(BlockScan::scan("").lines, [empty]);
    let scan = BlockScan::scan("a\n\n");
    assert_eq!(
        scan.lines,
        [
            Line {
                range: 0..2,
                content_range: 0..1,
                kind: LineKind::Paragraph
            },
            Line {
                range: 2..3,
                content_range: 2..2,
                kind: LineKind::Blank
            },
            Line {
                range: 3..3,
                content_range: 3..3,
                kind: LineKind::Blank
            },
        ]
    );
    assert_eq!(scan.line_index_containing(2), 1);
    assert_eq!(scan.line_index_containing(3), 2);
    assert_eq!(scan.line_indices_intersecting(0..2), 0..=0);
    assert_eq!(scan.line_indices_intersecting(1..3), 0..=1);
    assert_eq!(scan.line_indices_intersecting(3..3), 2..=2);
    assert_eq!(kinds("a\n"), [LineKind::Paragraph, LineKind::Blank]);
    assert_eq!(
        kinds("```\n\n"),
        [
            LineKind::FenceDelimiter { language: None },
            LineKind::Code { language: None },
            LineKind::Code { language: None }
        ]
    );
    assert_eq!(
        kinds("$$\n"),
        [LineKind::MathDelimiter, LineKind::MathBlockContent]
    );
    assert_eq!(
        kinds("```rust\n")[1],
        LineKind::Code {
            language: Some("rust".into())
        }
    );
}

#[test]
fn only_lf_breaks_lines_and_crlf_excludes_cr_from_content() {
    let doc = "# 漢\r\n> 🙂\r\nlazy\r\n\r\nother\rtext\u{85}a\u{2028}b\u{2029}c\r";
    let scan = BlockScan::scan(doc);
    let content: Vec<_> = scan
        .lines
        .iter()
        .map(|line| &doc[line.content_range.clone()])
        .collect();
    let full: Vec<_> = scan
        .lines
        .iter()
        .map(|line| &doc[line.range.clone()])
        .collect();
    assert_eq!(
        content,
        [
            "# 漢",
            "> 🙂",
            "lazy",
            "",
            "other\rtext\u{85}a\u{2028}b\u{2029}c\r"
        ]
    );
    assert_eq!(full[..4], ["# 漢\r\n", "> 🙂\r\n", "lazy\r\n", "\r\n"]);
    assert_eq!(scan.line_index_containing("# 漢".len()), 0);
    assert_eq!(scan.line_index_containing("# 漢\r".len()), 0);
    assert_eq!(scan.line_index_containing("# 漢\r\n".len()), 1);
    assert_eq!(first(doc, TokenKind::HeadingText { level: 1 }), Some("漢"));
    assert_eq!(
        scan.lines[2].kind,
        LineKind::Blockquote {
            marker_range: 15..15,
            content_start: 15
        }
    );
}

#[test]
fn multibyte_inline_spans_preserve_order_and_absolute_byte_offsets() {
    use TokenKind::*;
    let prefix = "漢🙂Հայ\n    ";
    let line = "漢 *一* _բ_ **🙂** ***漢*** ~~գ~~ ==字== `🙂` [漢](🙂) ![🙂](հ) [[հ|🙂]] #漢🙂Հայ $հ$ $$漢$$ https://🙂.Հայ/漢. \\🙂 *界* Հայ";
    let doc = format!("{prefix}{line}\n");
    let expected = [
        (EmphasisMarker, "*"),
        (Italic, "一"),
        (EmphasisMarker, "*"),
        (EmphasisMarker, "_"),
        (Italic, "բ"),
        (EmphasisMarker, "_"),
        (EmphasisMarker, "**"),
        (Bold, "🙂"),
        (EmphasisMarker, "**"),
        (EmphasisMarker, "***"),
        (BoldItalic, "漢"),
        (EmphasisMarker, "***"),
        (EmphasisMarker, "~~"),
        (Strikethrough, "գ"),
        (EmphasisMarker, "~~"),
        (EmphasisMarker, "=="),
        (Highlight, "字"),
        (EmphasisMarker, "=="),
        (InlineCodeMarker, "`"),
        (InlineCode, "🙂"),
        (InlineCodeMarker, "`"),
        (LinkBracket, "["),
        (LinkText, "漢"),
        (LinkBracket, "]("),
        (LinkUrl, "🙂"),
        (LinkBracket, ")"),
        (LinkBracket, "!["),
        (LinkText, "🙂"),
        (LinkBracket, "]("),
        (LinkUrl, "հ"),
        (LinkBracket, ")"),
        (WikiLinkMarker, "[["),
        (WikiLinkTarget, "հ"),
        (WikiLinkMarker, "|"),
        (WikiLinkAlias, "🙂"),
        (WikiLinkMarker, "]]"),
        (TagMarker, "#"),
        (TagName, "漢🙂Հայ"),
        (MathMarker, "$"),
        (MathContent { display: false }, "հ"),
        (MathMarker, "$"),
        (MathMarker, "$$"),
        (MathContent { display: true }, "漢"),
        (MathMarker, "$$"),
        (LinkUrl, "https://🙂.Հայ/漢"),
        (EmphasisMarker, "*"),
        (Italic, "界"),
        (EmphasisMarker, "*"),
    ];
    let mut at = prefix.len();
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(kind, fragment)| {
            let start = at + doc[at..].find(fragment).unwrap();
            at = start + fragment.len();
            Token {
                kind,
                range: start..at,
            }
        })
        .collect();
    assert_eq!(inline_tokens(&doc, prefix.len()..doc.len() - 1), expected);
    assert_eq!(tokens(&doc), expected);
}

#[test]
fn multibyte_block_spans_and_payloads() {
    let doc = "---\ntitle: 漢🙂Հայ\n...\n## 漢🙂Հայ\n\t1) [X] 漢🙂Հայ\n>> Հայ\n| 漢 | 🙂 | Հայ |\n| :- |\n  ~~~ ՀԱՅ extra\n漢🙂Հայ\n~~~~\n$$\nՀայ🙂漢\n$$\n- - -";
    let scan = BlockScan::scan(doc);
    let task_line = &scan.lines[4];
    let at = task_line.range.start;
    assert_eq!(
        task_line.kind,
        LineKind::ListItem {
            marker_range: at + 1..at + 4,
            ordered: true,
            task: Some(TaskMarker {
                checked: true,
                range: at + 4..at + 7
            }),
            content_start: at + 8,
        }
    );
    assert_eq!(&doc[at + 8..task_line.content_range.end], "漢🙂Հայ");
    let expected = [
        (TokenKind::FrontmatterDelimiter, "---"),
        (TokenKind::FrontmatterContent, "title: 漢🙂Հայ"),
        (TokenKind::FrontmatterDelimiter, "..."),
        (TokenKind::HeadingMarker { level: 2 }, "## "),
        (TokenKind::HeadingText { level: 2 }, "漢🙂Հայ"),
        (TokenKind::ListMarker { ordered: true }, "1) "),
        (TokenKind::TaskMarker { checked: true }, "[X]"),
        (TokenKind::BlockquoteMarker, ">> "),
        (TokenKind::TablePipe, "|"),
        (TokenKind::TablePipe, "|"),
        (TokenKind::TablePipe, "|"),
        (TokenKind::TablePipe, "|"),
        (TokenKind::TableDelimiterRow, "| :- |"),
        (TokenKind::CodeFenceDelimiter, "  ~~~ ՀԱՅ extra"),
        (
            TokenKind::CodeContent {
                language: Some("հայ".into()),
            },
            "漢🙂Հայ",
        ),
        (TokenKind::CodeFenceDelimiter, "~~~~"),
        (TokenKind::MathMarker, "$$"),
        (TokenKind::MathContent { display: true }, "Հայ🙂漢"),
        (TokenKind::MathMarker, "$$"),
        (TokenKind::HorizontalRule, "- - -"),
    ];
    let mut at = 0;
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(kind, fragment)| {
            let start = at + doc[at..].find(fragment).unwrap();
            at = start + fragment.len();
            Token {
                kind,
                range: start..at,
            }
        })
        .collect();
    assert_eq!(tokens(doc), expected);
    assert!(
        scan.lines
            .iter()
            .all(|line| doc.get(line.range.clone()).is_some()
                && doc.get(line.content_range.clone()).is_some())
    );
}

#[test]
fn stable_ties_keep_link_text_before_nested_emphasis() {
    use TokenKind::*;
    let all = tokens("[*a*](u)");
    let sequence: Vec<_> = all
        .into_iter()
        .map(|token| (token.kind, token.range))
        .collect();
    assert_eq!(
        sequence,
        [
            (LinkBracket, 0..1),
            (LinkText, 1..4),
            (EmphasisMarker, 1..2),
            (Italic, 2..3),
            (EmphasisMarker, 3..4),
            (LinkBracket, 4..6),
            (LinkUrl, 6..7),
            (LinkBracket, 7..8),
        ]
    );
}

#[test]
fn table_pipes_are_emitted_before_inline_tokens() {
    use TokenKind::*;
    let doc = "| [[a|b]] |";
    let sequence: Vec<_> = tokens(doc)
        .into_iter()
        .map(|token| (token.kind, &doc[token.range]))
        .collect();
    assert_eq!(
        sequence,
        [
            (TablePipe, "|"),
            (TablePipe, "|"),
            (TablePipe, "|"),
            (WikiLinkMarker, "[["),
            (WikiLinkTarget, "a"),
            (WikiLinkMarker, "|"),
            (WikiLinkAlias, "b"),
            (WikiLinkMarker, "]]"),
        ]
    );
}

#[test]
fn structure_signature_ignores_ranges_task_state_and_quote_depth() {
    let signature = |doc| BlockScan::scan(doc).structure_signature();
    let old = signature("# a\n- [ ] x\n> q\n```SWIFT info\ncode\n```\nend");
    let same = signature("# long\n  + [x] done\n>>> deep\n```swift\ncode bits\n```\nlast");
    assert_eq!(old, same);
    assert_eq!(changed_line_span(&old, &same), 7..7);
    let new = signature("# a\n- [ ] x\n> q\n```rust\ncode\n```\nend");
    assert_eq!(changed_line_span(&old, &new), 3..5);
    assert_ne!(signature("# a"), signature("## a"));
    assert_ne!(signature("- a"), signature("1. a"));
    assert_eq!(
        changed_line_span(&signature("a\n# heading\nb"), &signature("a\nb")),
        1..1
    );
}

#[test]
fn preview_only_hides_unconditional_markers() {
    use TokenKind::*;
    for kind in [
        HeadingMarker { level: 1 },
        EmphasisMarker,
        InlineCodeMarker,
        LinkBracket,
        WikiLinkMarker,
        MathMarker,
    ] {
        assert!(kind.hidden_in_preview(), "{kind:?}");
    }
    for kind in [
        TagMarker,
        CodeFenceDelimiter,
        TablePipe,
        TaskMarker { checked: true },
        LinkUrl,
        WikiLinkTarget,
    ] {
        assert!(!kind.hidden_in_preview(), "{kind:?}");
    }
}
