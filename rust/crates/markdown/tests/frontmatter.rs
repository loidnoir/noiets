use markdown::{BlockScan, Frontmatter, LineKind};

#[test]
fn parses_basic_frontmatter() {
    let doc = "---\ntitle: X\ntags: [a, b]\n---\n# Hi\n";
    let fm = Frontmatter::parse(doc).unwrap();
    assert_eq!(fm.content, "title: X\ntags: [a, b]\n");
    assert_eq!(&doc[fm.range], "---\ntitle: X\ntags: [a, b]\n---\n");
}

#[test]
fn closing_dots_fence() {
    let doc = "---\na: 1\n...\nbody";
    assert_eq!(Frontmatter::parse(doc).unwrap().content, "a: 1\n");
}

#[test]
fn requires_document_start() {
    assert_eq!(Frontmatter::parse("\n---\na: 1\n---\n"), None);
    assert_eq!(Frontmatter::parse("# Hi\n---\n"), None);
}

#[test]
fn unclosed_is_not_frontmatter() {
    assert_eq!(Frontmatter::parse("---\ntitle: X\n"), None);
}

#[test]
fn empty_document() {
    assert_eq!(Frontmatter::parse(""), None);
    assert_eq!(Frontmatter::parse("---"), None);
}

#[test]
fn opening_requires_lf_but_crlf_closing_fence_is_recognized() {
    let doc = "---\ntitle: 漢🙂Հայ\r\n...\r\nafter";
    let fm = Frontmatter::parse(doc).unwrap();
    assert_eq!(fm.content, "title: 漢🙂Հայ\r\n");
    assert_eq!(fm.range, 0..doc.find("after").unwrap());
    let scan = BlockScan::scan(doc);
    assert_eq!(scan.lines[2].kind, LineKind::FrontmatterDelimiter);
    assert_eq!(&doc[scan.lines[2].content_range.clone()], "...");
    assert_eq!(Frontmatter::parse("---\r\ntitle: X\r\n---\r\n"), None);
}

#[test]
fn closing_fence_must_be_entire_line_and_may_end_at_eof() {
    let doc = "---\na\r...\n--- \n\u{2028}---\n...";
    let fm = Frontmatter::parse(doc).unwrap();
    assert_eq!(fm.range, 0..doc.len());
    assert_eq!(fm.content, "a\r...\n--- \n\u{2028}---\n");
}
