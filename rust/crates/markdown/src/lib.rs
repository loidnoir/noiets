mod block;
mod inline;

pub use block::{BlockScan, Line, LineKind, StructureId, TaskMarker};
pub use inline::inline_tokens;

use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub kind: TokenKind,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    FrontmatterDelimiter,
    FrontmatterContent,
    HeadingMarker { level: usize },
    HeadingText { level: usize },
    ListMarker { ordered: bool },
    TaskMarker { checked: bool },
    BlockquoteMarker,
    CodeFenceDelimiter,
    CodeContent { language: Option<String> },
    HorizontalRule,
    TablePipe,
    TableDelimiterRow,
    EmphasisMarker,
    Bold,
    Italic,
    BoldItalic,
    Underline,
    UnderlineItalic,
    Strikethrough,
    Highlight,
    InlineCodeMarker,
    InlineCode,
    LinkBracket,
    LinkText,
    LinkUrl,
    WikiLinkMarker,
    WikiLinkTarget,
    WikiLinkAlias,
    TagMarker,
    TagName,
    MathMarker,
    MathContent { display: bool },
}

impl TokenKind {
    pub fn hidden_in_preview(&self) -> bool {
        matches!(
            self,
            Self::HeadingMarker { .. }
                | Self::EmphasisMarker
                | Self::InlineCodeMarker
                | Self::LinkBracket
                | Self::WikiLinkMarker
                | Self::MathMarker
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frontmatter {
    pub range: Range<usize>,
    pub content: String,
}

impl Frontmatter {
    pub fn parse(text: &str) -> Option<Self> {
        let (range, content_range) = frontmatter_spans(text)?;
        Some(Self {
            range,
            content: text[content_range].to_owned(),
        })
    }
}

fn line_spans(text: &str, start: usize) -> impl Iterator<Item = (Range<usize>, Range<usize>)> {
    text[start..]
        .split_inclusive('\n')
        .scan(start, |start, line| {
            let content = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);
            let end = *start + line.len();
            let spans = (*start..end, *start..*start + content.len());
            *start = end;
            Some(spans)
        })
}

fn frontmatter_spans(text: &str) -> Option<(Range<usize>, Range<usize>)> {
    let opener = "---\n";
    if !text.starts_with(opener) {
        return None;
    }
    line_spans(text, opener.len()).find_map(|(line, content)| {
        matches!(&text[content.clone()], "---" | "...")
            .then_some((0..line.end, opener.len()..line.start))
    })
}

pub fn line_tokens(text: &str, line: &Line) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut emit = |kind, range: Range<usize>| {
        if !range.is_empty() {
            tokens.push(Token { kind, range });
        }
    };
    let content = line.content_range.clone();
    let inline = match &line.kind {
        LineKind::Blank => None,
        LineKind::Heading {
            level,
            marker_range,
            text_range,
        } => {
            emit(
                TokenKind::HeadingMarker { level: *level },
                marker_range.clone(),
            );
            emit(TokenKind::HeadingText { level: *level }, text_range.clone());
            Some(text_range.clone())
        }
        LineKind::FenceDelimiter { .. } => {
            emit(TokenKind::CodeFenceDelimiter, content);
            None
        }
        LineKind::Code { language } => {
            if !content.is_empty() {
                emit(
                    TokenKind::CodeContent {
                        language: language.clone(),
                    },
                    content,
                );
            }
            None
        }
        LineKind::MathDelimiter => {
            emit(TokenKind::MathMarker, content);
            None
        }
        LineKind::MathBlockContent => {
            emit(TokenKind::MathContent { display: true }, content);
            None
        }
        LineKind::FrontmatterDelimiter => {
            emit(TokenKind::FrontmatterDelimiter, content);
            None
        }
        LineKind::FrontmatterContent => {
            emit(TokenKind::FrontmatterContent, content);
            None
        }
        LineKind::ListItem {
            marker_range,
            ordered,
            task,
            content_start,
        } => {
            emit(
                TokenKind::ListMarker { ordered: *ordered },
                marker_range.clone(),
            );
            if let Some(task) = task {
                emit(
                    TokenKind::TaskMarker {
                        checked: task.checked,
                    },
                    task.range.clone(),
                );
            }
            Some(*content_start..content.end)
        }
        LineKind::Blockquote {
            marker_range,
            content_start,
        } => {
            emit(TokenKind::BlockquoteMarker, marker_range.clone());
            Some(*content_start..content.end)
        }
        LineKind::HorizontalRule => {
            emit(TokenKind::HorizontalRule, content);
            None
        }
        LineKind::TableDelimiterRow => {
            emit(TokenKind::TableDelimiterRow, content);
            None
        }
        LineKind::TableRow => {
            for (i, _) in text[content.clone()].match_indices('|') {
                let at = content.start + i;
                emit(TokenKind::TablePipe, at..at + 1);
            }
            Some(content)
        }
        LineKind::Paragraph => Some(content),
    };
    if let Some(range) = inline {
        tokens.extend(inline_tokens(text, range));
    }
    tokens
}

pub fn changed_line_span(old: &[StructureId], new: &[StructureId]) -> Range<usize> {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    prefix..new.len() - suffix
}

fn is_space_or_tab(c: char) -> bool {
    matches!(c, ' ' | '\t')
}
