use std::ops::Range;

use crate::{Token, TokenKind, is_space_or_tab};

pub fn inline_tokens(text: &str, range: Range<usize>) -> Vec<Token> {
    let mut context = Context {
        text: &text[range.clone()],
        base: range.start,
        tokens: Vec::new(),
        reserved: Vec::new(),
    };
    context.scan();
    context.tokens.sort_by_key(|token| token.range.start);
    context.tokens
}

struct Context<'a> {
    text: &'a str,
    base: usize,
    tokens: Vec<Token>,
    reserved: Vec<Range<usize>>,
}

impl Context<'_> {
    fn scan(&mut self) {
        let mut i = 0;
        while let Some(c) = self.at(i) {
            if let Some(end) = self.reserved_end(i) {
                i = end;
                continue;
            }
            let next = match c {
                '\\' => Some(i + 1 + self.at(i + 1).map_or(0, char::len_utf8)),
                '`' => Some(self.code_span(i)),
                '$' => self.math(i),
                '[' => self.wiki_link(i).or_else(|| self.markdown_link(i, false)),
                '!' => self.markdown_link(i, true),
                '*' | '_' => self.emphasis(i, c),
                '~' => self.paired_style(i, c, TokenKind::Strikethrough),
                '=' => self.paired_style(i, c, TokenKind::Highlight),
                '#' => self.tag(i),
                'h' => self.autolink(i),
                _ => None,
            };
            i = next.unwrap_or(i + c.len_utf8());
        }
    }

    fn reserved_end(&self, i: usize) -> Option<usize> {
        self.reserved
            .iter()
            .find(|range| range.contains(&i))
            .map(|range| range.end)
    }

    fn emit(&mut self, kind: TokenKind, range: Range<usize>) {
        if !range.is_empty() {
            self.tokens.push(Token {
                kind,
                range: self.base + range.start..self.base + range.end,
            });
        }
    }

    fn at(&self, i: usize) -> Option<char> {
        self.text[i..].chars().next()
    }

    fn before(&self, i: usize) -> Option<char> {
        self.text[..i].chars().next_back()
    }

    fn run_length(&self, i: usize, delimiter: char) -> usize {
        self.text[i..]
            .chars()
            .take_while(|&c| c == delimiter)
            .count()
    }

    fn is_escaped(&self, i: usize) -> bool {
        self.text[..i]
            .chars()
            .rev()
            .take_while(|&c| c == '\\')
            .count()
            % 2
            == 1
    }

    fn code_span(&mut self, i: usize) -> usize {
        let len = self.run_length(i, '`');
        let content_start = i + len;
        let mut j = content_start;
        while let Some(offset) = self.text[j..].find('`') {
            j += offset;
            let close_len = self.run_length(j, '`');
            if close_len == len {
                self.emit(TokenKind::InlineCodeMarker, i..content_start);
                self.emit(TokenKind::InlineCode, content_start..j);
                self.emit(TokenKind::InlineCodeMarker, j..j + len);
                return j + len;
            }
            j += close_len;
        }
        content_start
    }

    fn math(&mut self, i: usize) -> Option<usize> {
        if self.is_escaped(i) {
            return None;
        }
        let display = self.at(i + 1) == Some('$');
        let marker_len = if display { 2 } else { 1 };
        let content_start = i + marker_len;
        if !display && is_space(self.at(content_start)) {
            return None;
        }
        for (offset, _) in self.text[content_start..].match_indices('$') {
            let j = content_start + offset;
            if self.is_escaped(j) {
                continue;
            }
            if display {
                if j == content_start || self.at(j + 1) != Some('$') {
                    continue;
                }
            } else if j == content_start
                || is_space(self.before(j))
                || self.text[content_start..j]
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ' '))
            {
                return None;
            }
            self.emit(TokenKind::MathMarker, i..content_start);
            self.emit(TokenKind::MathContent { display }, content_start..j);
            self.emit(TokenKind::MathMarker, j..j + marker_len);
            return Some(j + marker_len);
        }
        None
    }

    fn wiki_link(&mut self, i: usize) -> Option<usize> {
        if self.at(i + 1) != Some('[') {
            return None;
        }
        let target_start = i + 2;
        let mut pipe = None;
        for (offset, c) in self.text[target_start..].char_indices() {
            let j = target_start + offset;
            match c {
                ']' if self.at(j + 1) == Some(']') => {
                    if j == target_start {
                        return None;
                    }
                    self.emit(TokenKind::WikiLinkMarker, i..target_start);
                    self.emit(TokenKind::WikiLinkTarget, target_start..pipe.unwrap_or(j));
                    if let Some(pipe) = pipe {
                        self.emit(TokenKind::WikiLinkMarker, pipe..pipe + 1);
                        self.emit(TokenKind::WikiLinkAlias, pipe + 1..j);
                    }
                    self.emit(TokenKind::WikiLinkMarker, j..j + 2);
                    return Some(j + 2);
                }
                '[' => return None,
                '|' if pipe.is_none() => pipe = Some(j),
                _ => {}
            }
        }
        None
    }

    fn markdown_link(&mut self, i: usize, image: bool) -> Option<usize> {
        if image && (!self.text[i..].starts_with("![") || self.text[i..].starts_with("![[")) {
            return None;
        }
        let text_start = i + 1 + usize::from(image);
        let close_bracket = self.balanced_close(text_start, '[', ']')?;
        if self.at(close_bracket + 1) != Some('(') {
            return None;
        }
        let url_start = close_bracket + 2;
        let close_paren = self.balanced_close(url_start, '(', ')')?;
        self.emit(TokenKind::LinkBracket, i..text_start);
        self.emit(TokenKind::LinkText, text_start..close_bracket);
        self.emit(TokenKind::LinkBracket, close_bracket..url_start);
        self.emit(TokenKind::LinkUrl, url_start..close_paren);
        self.emit(TokenKind::LinkBracket, close_paren..close_paren + 1);
        self.reserved.push(close_bracket..close_paren + 1);
        Some(text_start)
    }

    fn balanced_close(&self, start: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0;
        for (offset, c) in self.text[start..].char_indices() {
            let j = start + offset;
            if c == open && !self.is_escaped(j) {
                depth += 1;
            } else if c == close && !self.is_escaped(j) {
                if depth == 0 {
                    return Some(j);
                }
                depth -= 1;
            }
        }
        None
    }

    fn emphasis(&mut self, i: usize, delimiter: char) -> Option<usize> {
        if self.is_escaped(i) || (delimiter == '_' && is_word(self.before(i))) {
            return None;
        }
        let run = self.run_length(i, delimiter);
        for len in (1..=run.min(3)).rev() {
            let content_start = i + len;
            if is_space(self.at(content_start)) {
                continue;
            }
            if let Some(close) = self.emphasis_close(content_start, delimiter, len) {
                let kind = match (delimiter, len) {
                    ('_', 3) => TokenKind::UnderlineItalic,
                    ('_', 2) => TokenKind::Underline,
                    (_, 3) => TokenKind::BoldItalic,
                    (_, 2) => TokenKind::Bold,
                    _ => TokenKind::Italic,
                };
                self.emit_style(i, content_start, close, len, kind);
                return Some(content_start);
            }
        }
        Some(i + run)
    }

    fn emphasis_close(&self, from: usize, delimiter: char, len: usize) -> Option<usize> {
        let mut j = from;
        while let Some(c) = self.at(j) {
            if let Some(end) = self.reserved_end(j) {
                j = end;
            } else if c == delimiter && !self.is_escaped(j) {
                let run = self.run_length(j, delimiter);
                if run >= len
                    && j > from
                    && !is_space(self.before(j))
                    && (delimiter != '_' || !is_word(self.at(j + run)))
                {
                    return Some(j);
                }
                j += run;
            } else {
                j += c.len_utf8();
            }
        }
        None
    }

    fn paired_style(&mut self, i: usize, delimiter: char, kind: TokenKind) -> Option<usize> {
        if self.is_escaped(i) || self.at(i + 1) != Some(delimiter) {
            return None;
        }
        let content_start = i + 2;
        if is_space(self.at(content_start)) {
            return None;
        }
        for (offset, _) in self.text[content_start..].match_indices(delimiter) {
            let j = content_start + offset;
            if self.at(j + 1) == Some(delimiter) && !self.is_escaped(j) && !is_space(self.before(j))
            {
                self.emit_style(i, content_start, j, 2, kind);
                return Some(content_start);
            }
        }
        None
    }

    fn emit_style(
        &mut self,
        i: usize,
        content_start: usize,
        close: usize,
        len: usize,
        kind: TokenKind,
    ) {
        self.emit(TokenKind::EmphasisMarker, i..content_start);
        self.emit(kind, content_start..close);
        self.emit(TokenKind::EmphasisMarker, close..close + len);
        self.reserved.push(close..close + len);
    }

    fn tag(&mut self, i: usize) -> Option<usize> {
        if self.is_escaped(i) || !is_space(self.before(i)) {
            return None;
        }
        let mut end = i + 1;
        let mut has_non_digit = false;
        for c in self.text[end..].chars() {
            let digit = c.is_ascii_digit();
            if !digit && !c.is_ascii_alphabetic() && c.is_ascii() && !matches!(c, '_' | '-' | '/') {
                break;
            }
            has_non_digit |= !digit;
            end += c.len_utf8();
        }
        if !has_non_digit {
            return None;
        }
        self.emit(TokenKind::TagMarker, i..i + 1);
        self.emit(TokenKind::TagName, i + 1..end);
        Some(end)
    }

    fn autolink(&mut self, i: usize) -> Option<usize> {
        if is_word(self.before(i)) {
            return None;
        }
        let limit = self
            .reserved
            .iter()
            .filter_map(|range| (range.start > i).then_some(range.start))
            .min()
            .unwrap_or(self.text.len());
        let rest = &self.text[i..limit];
        let body = rest
            .strip_prefix("https://")
            .or_else(|| rest.strip_prefix("http://"))?;
        let body_end = body
            .find(|c| is_space_or_tab(c) || matches!(c, ')' | '>' | '"'))
            .unwrap_or(body.len());
        let url_body = body[..body_end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if url_body.is_empty() {
            return None;
        }
        let end = i + rest.len() - body.len() + url_body.len();
        self.emit(TokenKind::LinkUrl, i..end);
        Some(end)
    }
}

fn is_space(c: Option<char>) -> bool {
    c.is_none_or(is_space_or_tab)
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}
