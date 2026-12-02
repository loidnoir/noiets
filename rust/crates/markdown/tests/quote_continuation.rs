use markdown::{BlockScan, LineKind, TokenKind, line_tokens};

#[test]
fn plain_lines_stay_quoted_until_blank_without_inventing_markers() {
    let text = "> First **quote**\nContinued *text*\nAnother continuation\n\nNormal text\n";
    let scan = BlockScan::scan(text);
    for (index, line) in scan.lines.iter().take(3).enumerate() {
        let LineKind::Blockquote {
            marker_range,
            content_start,
        } = &line.kind
        else {
            panic!("Expected quote at line {index}");
        };
        if index > 0 {
            assert!(marker_range.is_empty());
            assert_eq!(*content_start, line.content_range.start);
            assert!(
                line_tokens(text, line)
                    .iter()
                    .all(|token| token.kind != TokenKind::BlockquoteMarker)
            );
        }
    }
    assert_eq!(scan.lines[3].kind, LineKind::Blank);
    assert_eq!(scan.lines[4].kind, LineKind::Paragraph);
}

#[test]
fn block_syntax_interrupts_lazy_quotes() {
    for block in [
        "# Heading",
        "- List item",
        "1. Ordered item",
        "---",
        "```swift",
        "$$",
    ] {
        let scan = BlockScan::scan(&format!("> Quote\n{block}\nFollowing\n"));
        assert!(
            !matches!(scan.lines[1].kind, LineKind::Blockquote { .. }),
            "{block}"
        );
        assert!(
            !matches!(scan.lines[2].kind, LineKind::Blockquote { .. }),
            "{block}"
        );
    }
}

#[test]
fn non_paragraph_quote_does_not_permit_lazy_continuation() {
    for doc in [
        ">\nOutside",
        "> # Heading\nOutside",
        "> ```\nOutside",
        "> Quote\n> \nOutside",
    ] {
        assert_eq!(
            BlockScan::scan(doc).lines.last().unwrap().kind,
            LineKind::Paragraph,
            "{doc}"
        );
    }
}

#[test]
fn explicit_markers_restart_quotes_and_crlf_is_handled() {
    let scan = BlockScan::scan("> First\r\nLazy\r\n\r\nNormal\r\n> Second\r\nAgain");
    assert_eq!(scan.lines[3].kind, LineKind::Paragraph);
    for index in [0, 1, 4, 5] {
        assert!(matches!(
            scan.lines[index].kind,
            LineKind::Blockquote { .. }
        ));
    }
}
