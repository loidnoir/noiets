use std::{borrow::Cow, ops::Range};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::{Math, SPACE, SourceLine, has_rule_underline, line_index};

pub(super) fn project<'a>(
    text: &str,
    markdown: &'a str,
    body: usize,
    lines: &[SourceLine],
    options: Options,
) -> (Option<Cow<'a, str>>, Vec<Math>) {
    if markdown[body..]
        .bytes()
        .filter(|&byte| byte == b'$')
        .nth(1)
        .is_none()
    {
        return (None, Vec::new());
    }
    let mut projected = Cow::Borrowed(markdown);
    let mut plain = None;
    let mut link_changed = false;
    for remaining in (0..3).rev() {
        let mut math = Vec::new();
        let mut rejected = Vec::new();
        let mut nested = 0;
        let mut heading = false;
        for (event, range) in
            Parser::new_ext(&projected[body..], options | Options::ENABLE_MATH).into_offset_iter()
        {
            let width = match event {
                Event::Start(Tag::BlockQuote(_) | Tag::Item) => {
                    nested += 1;
                    continue;
                }
                Event::End(TagEnd::BlockQuote(_) | TagEnd::Item) => {
                    nested -= 1;
                    continue;
                }
                Event::Start(Tag::Heading { .. }) => {
                    heading = !has_rule_underline(projected[body..][range].trim_ascii_end());
                    continue;
                }
                Event::End(TagEnd::Heading(_)) => {
                    heading = false;
                    continue;
                }
                Event::InlineMath(_) => 1,
                Event::DisplayMath(_) => 2,
                _ => continue,
            };
            let range = body + range.start..body + range.end;
            let standalone = nested == 0 && !heading;
            let plain = plain.get_or_insert_with(|| text_regions(&markdown[body..], options));
            let left = text_at(plain, range.start - body);
            let right = text_at(plain, range.end - body - 1);
            if let Some(span) = span(text, lines, range.clone(), width, standalone)
                && let (Some(left), Some(right)) = (left, right)
                && left == right
                && projected[span.content.clone()] == markdown[span.content.clone()]
            {
                math.push(span);
            } else {
                link_changed |= left.flatten().is_some();
                rejected.push(range.start..range.start + width);
            }
        }
        if rejected.is_empty() {
            return ((!link_changed).then_some(projected), math);
        }
        if remaining == 0 {
            return (None, math);
        }
        let source = projected.to_mut();
        for opener in rejected {
            let width = opener.len();
            source.replace_range(opener, &"@@"[..width]);
        }
    }
    unreachable!()
}

struct TextRegion {
    range: Range<usize>,
    link: Option<usize>,
}

fn text_regions(markdown: &str, options: Options) -> Vec<TextRegion> {
    let mut regions = Vec::new();
    let mut links = Vec::new();
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => links.push(range.start),
            Event::End(TagEnd::Link | TagEnd::Image) => {
                links.pop();
            }
            Event::Text(_) => regions.push(TextRegion {
                range,
                link: links.last().copied(),
            }),
            _ => {}
        }
    }
    regions
}

fn text_at(regions: &[TextRegion], byte: usize) -> Option<Option<usize>> {
    regions
        .get(regions.partition_point(|region| region.range.end <= byte))
        .filter(|region| region.range.contains(&byte))
        .map(|region| region.link)
}

fn span(
    text: &str,
    lines: &[SourceLine],
    range: Range<usize>,
    width: usize,
    standalone: bool,
) -> Option<Math> {
    let content = range.start + width..range.end - width;
    let bytes = text.as_bytes();
    if content.is_empty()
        || text[content.clone()].trim().is_empty()
        || range.start.checked_sub(1).is_some_and(|i| bytes[i] == b'$')
        || bytes.get(content.start) == Some(&b'$')
        || bytes.get(range.end) == Some(&b'$')
        || text[content.clone()].ends_with('$') && !escaped(bytes, content.end - 1)
        || width == 1 && currency_boundary(text, &content, range.end)
    {
        return None;
    }
    let first = line_index(lines, range.start);
    let last = line_index(lines, range.end - 1);
    let display = width == 2
        && standalone
        && text[lines[first].range.start..range.start]
            .trim_matches(SPACE)
            .is_empty()
        && text[range.end..lines[last].range.end]
            .trim_matches(SPACE)
            .is_empty();
    (first == last || display).then_some(Math {
        range,
        content,
        display,
    })
}

fn currency_boundary(text: &str, content: &Range<usize>, end: usize) -> bool {
    text[end..].starts_with(|ch: char| {
        ch.is_ascii_digit()
            || text.as_bytes()[content.start].is_ascii_digit()
                && (ch.is_alphabetic()
                    || ch == '\\'
                    || matches!(ch, '(' | '[' | '{')
                        && text[content.clone()].ends_with(['-', '–', '—']))
    })
}

fn escaped(bytes: &[u8], byte: usize) -> bool {
    bytes[..byte]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}
