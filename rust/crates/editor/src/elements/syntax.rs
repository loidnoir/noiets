use std::ops::Range;

use gpui::Hsla;
use markdown::{Token, TokenKind};

use crate::{
    EditorPalette,
    presentation::{Ink, Runs},
};

#[cfg(test)]
#[path = "syntax_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeKind {
    Keyword,
    Type,
    String,
    Comment,
    Number,
}

pub(crate) struct CodeSpan {
    pub range: Range<usize>,
    pub kind: CodeKind,
}

pub(crate) fn apply_spans(text: &str, token: Token, line_start: usize, runs: &mut Runs) {
    if let TokenKind::CodeContent {
        language: Some(language),
    } = token.kind
    {
        let start = token.range.start - line_start;
        for span in spans(&text[token.range], &language) {
            runs.apply(start + span.range.start..start + span.range.end, |style| {
                style.ink = Ink::Syntax(span.kind);
            });
        }
    }
}

pub(crate) fn colour(kind: CodeKind, palette: &EditorPalette) -> Hsla {
    match kind {
        CodeKind::Keyword => palette.code_keyword,
        CodeKind::Type => palette.code_type,
        CodeKind::String => palette.code_string,
        CodeKind::Comment => palette.code_comment,
        CodeKind::Number => palette.code_number,
    }
}

fn spans(line: &str, language: &str) -> Vec<CodeSpan> {
    let Some(spec) = Language::get(language) else {
        return Vec::new();
    };
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let tail = &bytes[i..];
        let (end, kind) = if spec
            .line_comment
            .is_some_and(|marker| tail.starts_with(marker.as_bytes()))
        {
            (bytes.len(), Some(CodeKind::Comment))
        } else if let Some((open, close)) = spec
            .block_comment
            .filter(|(open, _)| tail.starts_with(open.as_bytes()))
        {
            let start = i + open.len();
            (
                line[start..]
                    .find(close)
                    .map_or(bytes.len(), |at| start + at + close.len()),
                Some(CodeKind::Comment),
            )
        } else if spec.quotes.as_bytes().contains(&c) {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != c {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            ((j + 1).min(bytes.len()), Some(CodeKind::String))
        } else if c.is_ascii_digit() && (i == 0 || !is_word(bytes[i - 1])) {
            let len = tail
                .iter()
                .take_while(|&&c| is_word(c) || c == b'.')
                .count();
            (i + len, Some(CodeKind::Number))
        } else if is_word(c) && !c.is_ascii_digit() {
            let end = i + tail.iter().take_while(|&&c| is_word(c)).count();
            let word = &line[i..end];
            let kind = if spec
                .keywords
                .split_ascii_whitespace()
                .any(|keyword| keyword == word)
            {
                Some(CodeKind::Keyword)
            } else if spec.types && c.is_ascii_uppercase() {
                Some(CodeKind::Type)
            } else {
                None
            };
            (end, kind)
        } else {
            (i + 1, None)
        };
        if let Some(kind) = kind {
            spans.push(CodeSpan {
                range: i..end,
                kind,
            });
        }
        i = end;
    }
    spans
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

struct Language {
    keywords: &'static str,
    line_comment: Option<&'static str>,
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    types: bool,
}

impl Language {
    fn get(name: &str) -> Option<Self> {
        let slash = Some("//");
        let hash = Some("#");
        let c_block = Some(("/*", "*/"));
        let (keywords, line_comment, block_comment, quotes, types) = match name
            .to_ascii_lowercase()
            .as_str()
        {
            "swift" => (
                "func let var if else guard return class struct enum protocol extension import for in while switch \
                case default break continue public private internal fileprivate static final override init deinit self \
                super nil true false try catch throw throws async await actor some any where defer typealias lazy \
                weak unowned mutating do as is inout",
                slash,
                c_block,
                "\"",
                true,
            ),
            "python" | "py" => (
                "def class return if elif else for while in import from as with try except finally raise lambda pass \
                break continue and or not is None True False yield global nonlocal del assert async await match case self",
                hash,
                None,
                "\"'",
                true,
            ),
            "javascript" | "js" | "typescript" | "ts" | "jsx" | "tsx" => (
                "function const let var return if else for while do switch case default break continue class extends \
                new this super import export from as async await try catch finally throw typeof instanceof in of null \
                undefined true false void delete yield static get set interface type enum implements readonly public \
                private protected namespace declare",
                slash,
                c_block,
                "\"'`",
                true,
            ),
            "rust" | "rs" => (
                "fn let mut if else match loop while for in return struct enum trait impl pub use mod crate self Self \
                super where async await move ref static const unsafe dyn Box Some None Ok Err true false",
                slash,
                c_block,
                "\"",
                true,
            ),
            "go" => (
                "func var const if else for range return switch case default break continue type struct interface map \
                chan go defer select package import nil true false make new len cap append error",
                slash,
                c_block,
                "\"`",
                true,
            ),
            "c" | "cpp" | "c++" | "objc" | "objective-c" | "h" => (
                "int char float double void long short unsigned signed struct union enum typedef static extern const \
                volatile if else for while do switch case default break continue return goto sizeof class public \
                private protected virtual override template typename namespace using new delete nullptr true false \
                auto self nil id instancetype",
                slash,
                c_block,
                "\"'",
                true,
            ),
            "sh" | "bash" | "zsh" | "shell" => (
                "if then else elif fi for while do done case esac function return local export echo cd source alias set unset in",
                hash,
                None,
                "\"'",
                false,
            ),
            "json" => ("true false null", None, None, "\"", false),
            "yaml" | "yml" | "toml" | "ini" => ("true false null yes no", hash, None, "\"'", false),
            "sql" => (
                "SELECT FROM WHERE INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE INDEX VIEW DROP ALTER JOIN LEFT \
                RIGHT INNER OUTER ON AS AND OR NOT NULL PRIMARY KEY FOREIGN REFERENCES ORDER BY GROUP HAVING LIMIT \
                OFFSET DISTINCT UNION ALL EXISTS IN LIKE BETWEEN IS CASE WHEN THEN ELSE END select from where insert \
                into values update set delete create table join on as and or not null order by group limit",
                Some("--"),
                c_block,
                "'",
                false,
            ),
            "html" | "xml" | "css" | "markdown" | "md" => {
                ("", None, Some(("<!--", "-->")), "\"'", false)
            }
            _ => return None,
        };
        Some(Self {
            keywords,
            line_comment,
            block_comment,
            quotes,
            types,
        })
    }
}
