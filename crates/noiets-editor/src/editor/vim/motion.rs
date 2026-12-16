use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::super::grapheme_step;

pub(super) fn line(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| {
        let lf = at + i;
        lf - usize::from(lf > start && text.as_bytes()[lf - 1] == b'\r')
    });
    start..end
}

pub(super) fn normal(text: &str, at: usize) -> usize {
    let row = line(text, at);
    if at == row.end && !row.is_empty() {
        grapheme_step(text, at, true)
    } else {
        at
    }
}

pub(super) fn target(text: &str, at: usize, key: char, count: usize) -> Option<usize> {
    let n = count.max(1);
    match key {
        'G' => {
            let row = if count == 0 {
                last_line(text)
            } else {
                advance_lines(text, 0, n - 1)
            };
            Some(first_nonblank(text, row))
        }
        '0' => Some(line(text, at).start),
        '^' => Some(first_nonblank(text, line(text, at))),
        '$' => Some(last_character(text, advance_lines(text, at, n - 1))),
        'h' | 'l' => {
            let backwards = key == 'h';
            let row = line(text, at);
            let (at, limit) = if backwards {
                (at, row.start)
            } else {
                let last = last_character(text, row);
                (at.min(last), last)
            };
            Some(repeat(at, n, |pos| {
                if pos == limit {
                    pos
                } else {
                    grapheme_step(text, pos, backwards)
                }
            }))
        }
        'w' | 'W' | 'e' | 'E' | 'b' | 'B' => Some(repeat(at, n, |pos| word_target(text, pos, key))),
        '{' | '}' => Some(repeat(at, n, |pos| paragraph_target(text, pos, key == '{'))),
        '%' => bracket_target(text, at),
        _ => None,
    }
}

pub(super) fn find(text: &str, at: usize, key: char, needle: char, count: usize) -> Option<usize> {
    let backwards = match key {
        'F' | 'T' => true,
        'f' | 't' => false,
        _ => return None,
    };
    let row = line(text, at);
    let mut remaining = count.max(1);
    let mut pos = at;
    loop {
        let next = grapheme_step(text, pos, backwards);
        if next == pos || !row.contains(&next) {
            return None;
        }
        if text[next..].starts_with(needle) {
            remaining -= 1;
            if remaining == 0 {
                return Some(if matches!(key, 't' | 'T') {
                    normal(text, pos)
                } else {
                    next
                });
            }
        }
        pos = next;
    }
}

pub(super) fn object(
    text: &str,
    at: usize,
    key: char,
    around: bool,
    count: usize,
) -> Option<Range<usize>> {
    let at = if at == text.len() {
        normal(text, at)
    } else {
        at
    };
    if at == text.len() {
        return None;
    }
    let count = count.max(1);
    match key {
        'w' | 'W' => word_object(text, at, key == 'W', around, count),
        '\'' | '"' | '`' => quote_object(text, at, key, around || count > 1),
        'p' => paragraph_object(text, at, around, count),
        't' => tag_object(text, at, around, count),
        _ => bracket_object(text, at, key, around, count),
    }
}

fn repeat(mut at: usize, count: usize, mut step: impl FnMut(usize) -> usize) -> usize {
    for _ in 0..count {
        let next = step(at);
        if next == at {
            break;
        }
        at = next;
    }
    at
}

fn last_line(text: &str) -> Range<usize> {
    let at = if text.ends_with('\n') {
        grapheme_step(text, text.len(), true)
    } else {
        text.len()
    };
    line(text, at)
}

fn advance_lines(text: &str, at: usize, mut count: usize) -> Range<usize> {
    let mut row = line(text, at);
    while count > 0 {
        let next = grapheme_step(text, row.end, false);
        if next == text.len() {
            break;
        }
        row = line(text, next);
        count -= 1;
    }
    row
}

fn last_character(text: &str, row: Range<usize>) -> usize {
    if row.is_empty() {
        row.start
    } else {
        grapheme_step(text, row.end, true)
    }
}

pub(super) fn first_nonblank(text: &str, row: Range<usize>) -> usize {
    text[row.clone()]
        .grapheme_indices(true)
        .find(|(_, g)| !g.starts_with(char::is_whitespace))
        .map_or_else(|| last_character(text, row.clone()), |(i, _)| row.start + i)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Punctuation,
    Blank,
    Break,
    End,
}

impl Class {
    fn is_word(self) -> bool {
        matches!(self, Self::Word | Self::Punctuation)
    }
}

fn class(text: &str, at: usize, big: bool) -> Class {
    match text[at..].chars().next() {
        None => Class::End,
        Some('\n') => Class::Break,
        Some('\r') if text[at..].starts_with("\r\n") => Class::Break,
        Some(c) if c.is_whitespace() => Class::Blank,
        Some(c) if big || c.is_alphanumeric() || c == '_' => Class::Word,
        _ => Class::Punctuation,
    }
}

fn run_start(text: &str, mut at: usize, big: bool, kind: Class) -> usize {
    while at > 0 {
        let prev = grapheme_step(text, at, true);
        if class(text, prev, big) != kind {
            break;
        }
        at = prev;
    }
    at
}

fn run_end(text: &str, mut at: usize, big: bool, kind: Class) -> usize {
    while at < text.len() && class(text, at, big) == kind {
        at = grapheme_step(text, at, false);
    }
    at
}

fn word_target(text: &str, at: usize, key: char) -> usize {
    let big = key.is_ascii_uppercase();
    let empty_line = |i: usize| i == 0 || text.as_bytes()[i - 1] == b'\n';
    match key.to_ascii_lowercase() {
        'w' => {
            let kind = class(text, at, big);
            let mut pos = if kind.is_word() {
                run_end(text, at, big, kind)
            } else {
                grapheme_step(text, at, false)
            };
            loop {
                match class(text, pos, big) {
                    Class::Blank => (),
                    Class::Break if !empty_line(pos) => (),
                    _ => return pos,
                }
                pos = grapheme_step(text, pos, false);
            }
        }
        'b' => {
            let mut pos = grapheme_step(text, at, true);
            while pos > 0 {
                match class(text, pos, big) {
                    kind if kind.is_word() => return run_start(text, pos, big, kind),
                    Class::Break if empty_line(pos) => break,
                    _ => pos = grapheme_step(text, pos, true),
                }
            }
            pos
        }
        _ => {
            let mut pos = grapheme_step(text, at, false);
            loop {
                let kind = class(text, pos, big);
                if kind == Class::End {
                    return normal(text, at.max(last_character(text, last_line(text))));
                }
                if kind.is_word() {
                    return grapheme_step(text, run_end(text, pos, big, kind), true);
                }
                pos = grapheme_step(text, pos, false);
            }
        }
    }
}

fn word_object(
    text: &str,
    at: usize,
    big: bool,
    around: bool,
    count: usize,
) -> Option<Range<usize>> {
    let kind = class(text, at, big);
    if kind == Class::Break {
        return None;
    }
    let mut start = run_start(text, at, big, kind);
    let mut end = run_end(text, at, big, kind);
    if around && kind == Class::Blank && class(text, end, big).is_word() {
        end = run_end(text, end, big, class(text, end, big));
    }
    for _ in 1..count {
        let mut next = class(text, end, big);
        if around {
            while matches!(next, Class::Blank | Class::Break) {
                end = run_end(text, end, big, next);
                next = class(text, end, big);
            }
        }
        if next == Class::End {
            return None;
        }
        end = run_end(text, end, big, next);
    }
    if around && (kind.is_word() || count > 1) {
        let trailing = run_end(text, end, big, Class::Blank);
        if trailing == end && kind.is_word() {
            start = run_start(text, start, big, Class::Blank);
        }
        end = trailing;
    }
    Some(start..end)
}

fn paragraph_target(text: &str, at: usize, backwards: bool) -> usize {
    let mut row = line(text, at);
    let mut saw_content = !row.is_empty();
    loop {
        row = if backwards {
            if row.start == 0 {
                return 0;
            }
            line(text, grapheme_step(text, row.start, true))
        } else {
            let next = grapheme_step(text, row.end, false);
            if next == text.len() {
                return normal(text, at.max(last_character(text, last_line(text))));
            }
            line(text, next)
        };
        if row.is_empty() && saw_content {
            return row.start;
        }
        saw_content |= !row.is_empty();
    }
}

fn paragraph_object(text: &str, at: usize, around: bool, count: usize) -> Option<Range<usize>> {
    let row = line(text, at);
    let blank = row.is_empty();
    let mut start = row.start;
    while start > 0 {
        let prev = line(text, grapheme_step(text, start, true));
        if prev.is_empty() != blank {
            break;
        }
        start = prev.start;
    }
    let mut end = row.start;
    let mut remaining = count;
    let mut current_blank = blank;
    while end < text.len() {
        let row = line(text, end);
        if row.is_empty() != current_blank {
            if !around || current_blank == blank {
                remaining -= 1;
            }
            if remaining == 0 && (!around || blank || !row.is_empty()) {
                break;
            }
            current_blank = row.is_empty();
        }
        end = grapheme_step(text, row.end, false);
    }
    Some(start..end)
}

fn delimiters(key: char) -> Option<(char, char)> {
    Some(match key {
        '(' | ')' | 'b' => ('(', ')'),
        '[' | ']' => ('[', ']'),
        '{' | '}' | 'B' => ('{', '}'),
        '<' | '>' => ('<', '>'),
        _ => return None,
    })
}

fn balanced<'a>(
    graphemes: impl Iterator<Item = (usize, &'a str)>,
    open: char,
    close: char,
    mut count: usize,
) -> Option<usize> {
    let mut depth = 0;
    for (i, g) in graphemes {
        if g.starts_with(open) {
            depth += 1;
        } else if g.starts_with(close) {
            if depth > 0 {
                depth -= 1;
            } else {
                count -= 1;
                if count == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

fn bracket_target(text: &str, at: usize) -> Option<usize> {
    let (offset, key) = text[at..line(text, at).end]
        .grapheme_indices(true)
        .filter_map(|(i, g)| Some((i, g.chars().next()?)))
        .find(|(_, c)| matches!(c, '(' | ')' | '[' | ']' | '{' | '}'))?;
    let (open, close) = delimiters(key)?;
    let pos = at + offset;
    if key == open {
        let start = grapheme_step(text, pos, false);
        balanced(text[start..].grapheme_indices(true), open, close, 1).map(|i| start + i)
    } else {
        balanced(text[..pos].grapheme_indices(true).rev(), close, open, 1)
    }
}

fn bracket_object(
    text: &str,
    at: usize,
    key: char,
    around: bool,
    count: usize,
) -> Option<Range<usize>> {
    let (open, close) = delimiters(key)?;
    let before = if text[at..].starts_with(open) {
        grapheme_step(text, at, false)
    } else {
        at
    };
    let start = balanced(
        text[..before].grapheme_indices(true).rev(),
        close,
        open,
        count,
    )?;
    let inner = grapheme_step(text, start, false);
    let end = inner + balanced(text[inner..].grapheme_indices(true), open, close, 1)?;
    Some(if around {
        start..grapheme_step(text, end, false)
    } else {
        inner..end
    })
}

fn enclosed(open: Range<usize>, close: Range<usize>, around: bool) -> Range<usize> {
    if around {
        open.start..close.end
    } else {
        open.end..close.start
    }
}

fn quote_object(text: &str, at: usize, quote: char, around: bool) -> Option<Range<usize>> {
    let row = line(text, at);
    let mut open = None;
    let mut escaped = false;
    for (offset, g) in text[row.clone()].grapheme_indices(true) {
        let pos = row.start + offset;
        if g.starts_with(quote) && !escaped {
            let mark = pos..pos + g.len();
            if let Some(open) = open.take() {
                if at <= pos {
                    return Some(enclosed(open, mark, around));
                }
            } else {
                open = Some(mark);
            }
        }
        escaped = g == "\\" && !escaped;
    }
    None
}

fn tag_object(text: &str, at: usize, around: bool, mut count: usize) -> Option<Range<usize>> {
    let mut stack: Vec<(&str, Range<usize>)> = Vec::new();
    let mut angle = None;
    for (i, g) in text.grapheme_indices(true) {
        if g.starts_with('<') {
            if i > at && stack.is_empty() {
                break;
            }
            angle = Some(i);
        } else if g.starts_with('>')
            && let Some(start) = angle.take()
        {
            let end = i + g.len();
            let token = &text[start + 1..i];
            let closing = token.starts_with('/');
            let name = token.strip_prefix('/').unwrap_or(token);
            if token.ends_with('/') || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let name = name
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .next()?;
            if closing {
                while let Some((other, open)) = stack.pop() {
                    if other == name {
                        if open.start <= at && at < end {
                            count -= 1;
                            if count == 0 {
                                return Some(enclosed(open, start..end, around));
                            }
                        }
                        break;
                    }
                }
            } else {
                stack.push((name, start..end));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_motions_keep_graphemes_and_crlf_intact() {
        let text = "\te\u{301}👩‍💻\r\n\r\n  日\n";
        let emoji = text.find('👩').unwrap();
        let eol = text.find('\r').unwrap();
        let blank = eol + 2;
        let last = text.find('日').unwrap();
        assert_eq!(line(text, eol), 0..eol);
        assert_eq!(line(text, blank), blank..blank);
        assert_eq!(line(text, text.len()), text.len()..text.len());
        assert_eq!(normal(text, eol), emoji);
        assert_eq!(normal(text, blank), blank);
        assert_eq!(normal("e\u{301}", 3), 0);
        assert_eq!(target(text, emoji, '0', 1), Some(0));
        assert_eq!(target(text, emoji, '^', 1), Some(1));
        assert_eq!(target(text, emoji, 'h', 1), Some(1));
        assert_eq!(target(text, 0, 'l', 9), Some(emoji));
        assert_eq!(target(text, emoji, '$', 1), Some(emoji));
        assert_eq!(target(text, emoji, '$', 2), Some(blank));
        assert_eq!(target(text, emoji, 'G', 0), Some(last));
        assert_eq!(target(text, emoji, 'G', 2), Some(blank));
    }

    #[test]
    fn words_split_punctuation_and_stop_on_empty_lines() {
        let text = "e\u{301}—猫 \r\n\r\n次の語";
        let dash = text.find('—').unwrap();
        let cat = text.find('猫').unwrap();
        let blank = text.find('\r').unwrap() + 2;
        let next = text.find('次').unwrap();
        let end = text.find('語').unwrap();
        assert_eq!(target(text, 0, 'w', 1), Some(dash));
        assert_eq!(target(text, 0, 'w', 2), Some(cat));
        assert_eq!(target(text, 0, 'W', 1), Some(blank));
        assert_eq!(target(text, 0, 'W', 2), Some(next));
        assert_eq!(target(text, next, 'b', 2), Some(cat));
        assert_eq!(target(text, next, 'B', 2), Some(0));
        assert_eq!(target(text, 0, 'E', 1), Some(cat));
        assert_eq!(target(text, cat, 'e', 1), Some(end));
        assert_eq!(target(text, end, 'w', 1), Some(text.len()));
    }

    #[test]
    fn find_counts_matches_without_crossing_a_line() {
        let text = "x👩‍💻e\u{301}👩‍💻x\r\nx";
        let accent = text.find('e').unwrap();
        let emoji = accent + "e\u{301}".len();
        let x = text.rfind("x\r\n").unwrap();
        assert_eq!(find(text, 0, 'f', '👩', 2), Some(emoji));
        assert_eq!(find(text, 0, 't', '👩', 2), Some(accent));
        assert_eq!(find(text, x, 'F', 'e', 1), Some(accent));
        assert_eq!(find(text, x, 'T', 'e', 1), Some(emoji));
        assert_eq!(find(text, 0, 'f', 'x', 2), None);
    }

    #[test]
    fn word_and_quote_objects_return_grapheme_aligned_spans() {
        let text = "e\u{301}—猫\t次";
        let cat = text.find('猫').unwrap();
        assert_eq!(object(text, 0, 'w', false, 1), Some(0..3));
        assert_eq!(object(text, 0, 'w', false, 2), Some(0..cat));
        assert_eq!(object(text, cat, 'W', true, 1), Some(0..cat + 4));
        assert_eq!(
            object(text, cat + 4, 'w', true, 1),
            Some(cat + 3..text.len())
        );

        let text = "one  two, three";
        assert_eq!(object(text, 3, 'w', true, 2), Some(3..10));

        let text = "say \"猫\\\"e\u{301}\"; \"next\"";
        let close = text.find("\";").unwrap();
        assert_eq!(object(text, 0, '"', false, 1), Some(5..close));
        assert_eq!(object(text, close, '"', true, 1), Some(4..close + 1));
        assert_eq!(object(text, close, '"', false, 2), Some(4..close + 1));
        assert_eq!(object("\"\"", 0, '"', false, 1), Some(1..1));
        assert_eq!(object("\"one\r\ntwo\"", 0, '"', false, 1), None);
    }

    #[test]
    fn pairs_and_tags_choose_the_innermost_enclosing_match() {
        let text = "call {あ\r\n(👩‍💻) }";
        let open = text.find('(').unwrap();
        let close = text.find(')').unwrap();
        let outer = text.find('{').unwrap();
        assert_eq!(target(text, 0, '%', 1), Some(text.len() - 1));
        assert_eq!(target(text, close, '%', 1), Some(open));
        assert_eq!(object(text, close, 'b', false, 1), Some(open + 1..close));
        assert_eq!(object("((x))", 2, '(', true, 2), Some(0..5));
        assert_eq!(object(text, outer, 'B', true, 1), Some(outer..text.len()));
        assert_eq!(object("[abc", 1, '[', false, 1), None);

        let text = "<x data-id='1'><x>猫<br/></x></x>";
        let inner = text.find("<x>").unwrap();
        let close = text.find("</x>").unwrap();
        let cat = text.find('猫').unwrap();
        assert_eq!(object(text, cat, 't', false, 1), Some(cat..close));
        assert_eq!(object(text, close, 't', true, 1), Some(inner..close + 4));
        assert_eq!(object(text, cat, 't', true, 2), Some(0..text.len()));
        assert_eq!(object("<x>猫</y>", 3, 't', true, 1), None);
    }

    #[test]
    fn paragraphs_include_complete_line_breaks() {
        let text = "one\r\ntwo\r\n\r\nthree\r\n\r\nfour";
        let three = text.find("three").unwrap();
        let four = text.find("four").unwrap();
        let first_blank = three - 2;
        let second_blank = four - 2;
        assert_eq!(target(text, 0, '}', 2), Some(second_blank));
        assert_eq!(target(text, three, '{', 1), Some(first_blank));
        assert_eq!(target(text, second_blank, '{', 2), Some(0));
        assert_eq!(
            object(text, three, 'p', false, 1),
            Some(three..second_blank)
        );
        assert_eq!(object(text, three, 'p', true, 1), Some(three..four));
        assert_eq!(object(text, 0, 'p', false, 2), Some(0..three));
    }
}
