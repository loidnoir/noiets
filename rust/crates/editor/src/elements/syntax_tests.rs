use super::*;

#[test]
fn syntax_families_match_swift() {
    use CodeKind::*;
    for (language, line, expected) in [
        (
            "Swift",
            "let Thing = \"猫\\\"é\" // note",
            &[
                ("let", Keyword),
                ("Thing", Type),
                ("\"猫\\\"é\"", String),
                ("// note", Comment),
            ][..],
        ),
        (
            "py",
            "def Cat(): return 'é' # z",
            &[
                ("def", Keyword),
                ("Cat", Type),
                ("return", Keyword),
                ("'é'", String),
                ("# z", Comment),
            ],
        ),
        (
            "tsx",
            "interface Foo /*é*/ const x = `猫`",
            &[
                ("interface", Keyword),
                ("Foo", Type),
                ("/*é*/", Comment),
                ("const", Keyword),
                ("`猫`", String),
            ],
        ),
        (
            "rs",
            "fn Foo() { Some(0xff_u8) }",
            &[
                ("fn", Keyword),
                ("Foo", Type),
                ("Some", Keyword),
                ("0xff_u8", Number),
            ],
        ),
        (
            "go",
            "package Foo; var s = `x`",
            &[
                ("package", Keyword),
                ("Foo", Type),
                ("var", Keyword),
                ("`x`", String),
            ],
        ),
        (
            "objective-c",
            "id x = nil; char c = 'x'; //y",
            &[
                ("id", Keyword),
                ("nil", Keyword),
                ("char", Keyword),
                ("'x'", String),
                ("//y", Comment),
            ],
        ),
        (
            "zsh",
            "echo Foo \"$x\" #猫",
            &[("echo", Keyword), ("\"$x\"", String), ("#猫", Comment)],
        ),
        (
            "json",
            "\"KEY\": true, unquoted: 1.2e3",
            &[("\"KEY\"", String), ("true", Keyword), ("1.2e3", Number)],
        ),
        (
            "yml",
            "key: yes # comment",
            &[("yes", Keyword), ("# comment", Comment)],
        ),
        ("toml", "Thing = 'yes'", &[("'yes'", String)]),
        (
            "sql",
            "SELECT Cat FROM x where a='é' -- rest",
            &[
                ("SELECT", Keyword),
                ("FROM", Keyword),
                ("where", Keyword),
                ("'é'", String),
                ("-- rest", Comment),
            ],
        ),
        (
            "xml",
            "<Foo v='x'><!--猫-->",
            &[("'x'", String), ("<!--猫-->", Comment)],
        ),
        ("markdown", "# Foo 42", &[("42", Number)]),
        ("unknown", "let 1 //x", &[]),
    ] {
        let actual = spans(line, language)
            .into_iter()
            .map(|span| (&line[span.range], span.kind))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected, "{language}");
    }
}

#[test]
fn spans_do_not_carry_state_across_lines() {
    use CodeKind::*;
    for (line, expected) in [
        ("/* no end 猫", &[("/* no end 猫", Comment)][..]),
        ("let 9 */", &[("let", Keyword), ("9", Number)]),
        ("\"x\\", &[("\"x\\", String)]),
        ("é1 abc123 _7 2.3", &[("1", Number), ("2.3", Number)]),
    ] {
        let actual = spans(line, "rust")
            .into_iter()
            .map(|span| (&line[span.range], span.kind))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }
}
