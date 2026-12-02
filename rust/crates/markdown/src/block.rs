use std::ops::{Range, RangeInclusive};

use crate::{frontmatter_spans, is_space_or_tab, line_spans};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskMarker {
    pub checked: bool,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineKind {
    Blank,
    Heading {
        level: usize,
        marker_range: Range<usize>,
        text_range: Range<usize>,
    },
    FenceDelimiter {
        language: Option<String>,
    },
    Code {
        language: Option<String>,
    },
    MathDelimiter,
    MathBlockContent,
    FrontmatterDelimiter,
    FrontmatterContent,
    ListItem {
        marker_range: Range<usize>,
        ordered: bool,
        task: Option<TaskMarker>,
        content_start: usize,
    },
    Blockquote {
        marker_range: Range<usize>,
        content_start: usize,
    },
    HorizontalRule,
    TableDelimiterRow,
    TableRow,
    Paragraph,
}

impl LineKind {
    pub fn structure_id(&self) -> StructureId {
        match self {
            Self::Blank => StructureId::Blank,
            Self::Heading { level, .. } => StructureId::Heading(*level),
            Self::FenceDelimiter { language } => StructureId::FenceDelimiter(language.clone()),
            Self::Code { language } => StructureId::Code(language.clone()),
            Self::MathDelimiter => StructureId::MathDelimiter,
            Self::MathBlockContent => StructureId::MathBlockContent,
            Self::FrontmatterDelimiter => StructureId::FrontmatterDelimiter,
            Self::FrontmatterContent => StructureId::FrontmatterContent,
            Self::ListItem { ordered, .. } => StructureId::ListItem { ordered: *ordered },
            Self::Blockquote { .. } => StructureId::Blockquote,
            Self::HorizontalRule => StructureId::HorizontalRule,
            Self::TableDelimiterRow => StructureId::TableDelimiterRow,
            Self::TableRow => StructureId::TableRow,
            Self::Paragraph => StructureId::Paragraph,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StructureId {
    Blank,
    Heading(usize),
    FenceDelimiter(Option<String>),
    Code(Option<String>),
    MathDelimiter,
    MathBlockContent,
    FrontmatterDelimiter,
    FrontmatterContent,
    ListItem { ordered: bool },
    Blockquote,
    HorizontalRule,
    TableDelimiterRow,
    TableRow,
    Paragraph,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub range: Range<usize>,
    pub content_range: Range<usize>,
    pub kind: LineKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockScan {
    pub lines: Vec<Line>,
}

impl BlockScan {
    pub fn scan(text: &str) -> Self {
        let frontmatter_end = frontmatter_spans(text).map_or(0, |(range, _)| range.end);
        let mut state = State::Normal;
        let mut quote_paragraph_open = false;
        let mut lines = Vec::new();
        for (range, content_range) in line_spans(text, 0) {
            let start = range.start;
            let end = content_range.end;
            let mut kind = if start < frontmatter_end {
                if start == 0 || range.end == frontmatter_end {
                    LineKind::FrontmatterDelimiter
                } else {
                    LineKind::FrontmatterContent
                }
            } else {
                classify(&text[content_range.clone()], start, &mut state)
            };
            match kind {
                LineKind::Blockquote { content_start, .. } => {
                    let inner =
                        classify(&text[content_start..end], content_start, &mut State::Normal);
                    quote_paragraph_open = match inner {
                        LineKind::Paragraph => true,
                        LineKind::ListItem { content_start, .. } => content_start < end,
                        _ => false,
                    };
                }
                LineKind::Paragraph if quote_paragraph_open => {
                    kind = LineKind::Blockquote {
                        marker_range: start..start,
                        content_start: start,
                    };
                }
                _ => quote_paragraph_open = false,
            }
            lines.push(Line {
                range,
                content_range,
                kind,
            });
        }
        if text.is_empty() || text.ends_with('\n') {
            let end = text.len();
            lines.push(Line {
                range: end..end,
                content_range: end..end,
                kind: classify("", end, &mut state),
            });
        }
        Self { lines }
    }

    pub fn line_index_containing(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|line| line.range.start <= offset)
            .saturating_sub(1)
    }

    pub fn line_indices_intersecting(&self, range: Range<usize>) -> RangeInclusive<usize> {
        self.line_index_containing(range.start)
            ..=self.line_index_containing(range.start.max(range.end.saturating_sub(1)))
    }

    pub fn structure_signature(&self) -> Vec<StructureId> {
        self.lines
            .iter()
            .map(|line| line.kind.structure_id())
            .collect()
    }
}

enum State {
    Normal,
    Fence {
        marker: char,
        length: usize,
        language: Option<String>,
    },
    Math,
}

fn classify(content: &str, at: usize, state: &mut State) -> LineKind {
    let trimmed = content.trim_matches(is_space_or_tab);
    match state {
        State::Fence {
            marker,
            length,
            language,
        } => {
            if trimmed.len() >= *length && trimmed.chars().all(|c| c == *marker) {
                *state = State::Normal;
                return LineKind::FenceDelimiter { language: None };
            }
            return LineKind::Code {
                language: language.clone(),
            };
        }
        State::Math => {
            if trimmed == "$$" {
                *state = State::Normal;
                return LineKind::MathDelimiter;
            }
            return LineKind::MathBlockContent;
        }
        State::Normal => {}
    }

    if trimmed.is_empty() {
        return LineKind::Blank;
    }
    if trimmed == "$$" {
        *state = State::Math;
        return LineKind::MathDelimiter;
    }
    if let Some((marker, length, language)) = opening_fence(content) {
        *state = State::Fence {
            marker,
            length,
            language: language.clone(),
        };
        return LineKind::FenceDelimiter { language };
    }
    if let Some(heading) = heading(content, at) {
        return heading;
    }
    if is_horizontal_rule(trimmed) {
        return LineKind::HorizontalRule;
    }
    if let Some(quote) = blockquote(content, at) {
        return quote;
    }
    if let Some(list) = list_item(content, at) {
        return list;
    }
    if trimmed.starts_with('|') {
        if trimmed.contains('-')
            && trimmed
                .chars()
                .all(|c| matches!(c, '|' | ':' | '-') || is_space_or_tab(c))
        {
            return LineKind::TableDelimiterRow;
        }
        return LineKind::TableRow;
    }
    LineKind::Paragraph
}

fn opening_fence(content: &str) -> Option<(char, usize, Option<String>)> {
    let rest = content.trim_start_matches(' ');
    if content.len() - rest.len() > 3 {
        return None;
    }
    let marker = rest.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let length = rest.chars().take_while(|&c| c == marker).count();
    if length < 3 {
        return None;
    }
    let info = rest[length..].trim_matches(is_fence_whitespace);
    if marker == '`' && info.contains('`') {
        return None;
    }
    let language = info
        .split(' ')
        .find(|word| !word.is_empty())
        .map(|word| word.chars().flat_map(char::to_lowercase).collect());
    Some((marker, length, language))
}

fn is_fence_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

fn heading(content: &str, at: usize) -> Option<LineKind> {
    let level = content.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let marker_end = match content[level..].chars().next() {
        None => at + level,
        Some(c) if is_space_or_tab(c) => at + level + 1,
        _ => return None,
    };
    Some(LineKind::Heading {
        level,
        marker_range: at..marker_end,
        text_range: marker_end..at + content.len(),
    })
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut markers = trimmed.chars().filter(|&c| !is_space_or_tab(c));
    let Some(marker @ ('-' | '*' | '_')) = markers.next() else {
        return false;
    };
    markers.next() == Some(marker) && markers.next() == Some(marker) && markers.all(|c| c == marker)
}

fn blockquote(content: &str, at: usize) -> Option<LineKind> {
    let mut rest = content.trim_start_matches(' ');
    let indent = content.len() - rest.len();
    if indent > 3 || !rest.starts_with('>') {
        return None;
    }
    while let Some(next) = rest.strip_prefix('>') {
        rest = next.strip_prefix(' ').unwrap_or(next);
    }
    let content_start = at + content.len() - rest.len();
    Some(LineKind::Blockquote {
        marker_range: at + indent..content_start,
        content_start,
    })
}

fn list_item(content: &str, at: usize) -> Option<LineKind> {
    let rest = content.trim_start_matches(is_space_or_tab);
    let marker_start = at + content.len() - rest.len();
    let (ordered, marker_len) = match rest.chars().next()? {
        '-' | '*' | '+' => (false, 1),
        '0'..='9' => {
            let digits = rest
                .chars()
                .take_while(char::is_ascii_digit)
                .take(9)
                .count();
            if !rest[digits..].starts_with(['.', ')']) {
                return None;
            }
            (true, digits + 1)
        }
        _ => return None,
    };
    if !is_space_or_tab(rest[marker_len..].chars().next()?) {
        return None;
    }
    let marker_end = marker_start + marker_len + 1;
    let rest = &rest[marker_len + 1..];
    let mut content_start = marker_end;
    let task = if let Some(marker @ ("[ ]" | "[x]" | "[X]")) = rest.get(..3)
        && rest[3..].chars().next().is_none_or(is_space_or_tab)
    {
        content_start += rest.len().min(4);
        Some(TaskMarker {
            checked: marker != "[ ]",
            range: marker_end..marker_end + 3,
        })
    } else {
        None
    };
    Some(LineKind::ListItem {
        marker_range: marker_start..marker_end,
        ordered,
        task,
        content_start,
    })
}
