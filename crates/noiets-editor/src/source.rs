use std::{borrow::Cow, ops::Range};

use noiets_core::frontmatter_range;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use unicode_segmentation::GraphemeCursor;

mod continuation;
mod math;
mod syntax;

pub(crate) use continuation::return_edit;
pub(crate) use syntax::SyntaxRole;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Body,
    Heading(u8),
    Quote,
    Code,
    Metadata,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Body,
    Heading,
    Marker,
    Code,
    Syntax(SyntaxRole),
    Quote,
    Bold,
    Italic,
    Link,
    Metadata,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceLine {
    pub range: Range<usize>,
    pub kind: Block,
    pub ends_heading: bool,
    pub prefix: usize,
    pub spans: Vec<Span>,
    pub inline_code: Vec<InlineCode>,
    pub strikes: Vec<(Range<usize>, InlineStrike)>,
    pub math: Vec<Math>,
    pub in_display_math: bool,
    pub images: Vec<Image>,
    pub links: Vec<Link>,
    pub task: Option<Task>,
    pub quote: Option<Quote>,
    pub code: Option<Code>,
    pub rule: Option<Range<usize>>,
    pub list_item: Option<ListItem>,
    item_body: Option<(usize, usize)>,
}

impl SourceLine {
    pub fn bullet(&self) -> Option<&Range<usize>> {
        let item = self.list_item.as_ref()?;
        (self.task.is_none()
            && item.marker.len() == 1
            && !self.quote.as_ref().is_some_and(|quote| {
                quote
                    .markers
                    .iter()
                    .any(|marker| marker.start > item.marker.start)
            }))
        .then_some(&item.marker)
    }

    fn items_on_line(&self) -> impl Iterator<Item = &ListItem> {
        std::iter::successors(self.list_item.as_ref(), |item| {
            item.enclosing_on_line.as_deref()
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct InlineCode {
    pub range: Range<usize>,
    pub ticks: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Math {
    pub range: Range<usize>,
    pub content: Range<usize>,
    pub display: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Image {
    pub range: Range<usize>,
    pub destination: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub range: Range<usize>,
    pub label: Range<usize>,
    pub destination: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ListItem {
    pub marker: Range<usize>,
    pub parent: Option<usize>,
    list_range: Range<usize>,
    end_line: usize,
    enclosing_on_line: Option<Box<ListItem>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Task {
    pub group: Range<usize>,
    pub done: bool,
    pub marker: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Quote {
    pub group: Range<usize>,
    pub markers: Vec<Range<usize>>,
    pub align_continuation: bool,
}

impl Quote {
    pub fn content_start(&self, text: &str) -> Option<usize> {
        self.markers
            .last()
            .map(|marker| after_quote(text, marker.end))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Code {
    pub group: Range<usize>,
    pub fence: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Span {
    pub range: Range<usize>,
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineStrike {
    Text,
    Marker,
}

const SPACE: [char; 2] = [' ', '\t'];

pub(crate) fn header_range(text: &str) -> Option<Range<usize>> {
    frontmatter_range(text)
}

pub(crate) fn lines(text: &str) -> Vec<SourceLine> {
    parse_lines(text, false)
}

pub(crate) fn highlighted_lines(text: &str) -> Vec<SourceLine> {
    parse_lines(text, true)
}

fn parse_lines(text: &str, highlight: bool) -> Vec<SourceLine> {
    let body = header_range(text).map_or(0, |range| range.end);
    let mut start = 0;
    let mut lines: Vec<_> = text
        .split('\n')
        .map(|raw| {
            let newline = start + raw.len() < text.len();
            let visible = if newline {
                raw.strip_suffix('\r').unwrap_or(raw)
            } else {
                raw
            };
            let range = start..start + visible.len();
            let kind = if start < body {
                Block::Metadata
            } else {
                Block::Body
            };
            start += raw.len() + usize::from(newline);
            SourceLine {
                range,
                kind,
                ends_heading: false,
                prefix: 0,
                spans: Vec::new(),
                inline_code: Vec::new(),
                strikes: Vec::new(),
                math: Vec::new(),
                in_display_math: false,
                images: Vec::new(),
                links: Vec::new(),
                task: None,
                quote: None,
                code: None,
                rule: None,
                list_item: None,
                item_body: None,
            }
        })
        .collect();
    let mut containers: Vec<Container> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut lists = Vec::new();
    let mut quote_depth = 0;
    let mut roles = vec![None; text.len()];
    let mut inline = Inline {
        roles: &mut roles,
        active: Vec::new(),
        end: 0,
        content_end: 0,
    };
    let mut fence = None;
    let mut syntax_fence = None;
    let mut strikes = Vec::new();
    let mut strike_depth = 0;
    let mut strike_end = 0;
    let mut literal_ranges = Vec::new();
    let markdown = markdown_source(text);
    let mut options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let (projected, math) = math::project(text, &markdown, body, &lines, options);
    let markdown = if let Some(source) = projected.as_deref().filter(|_| !math.is_empty()) {
        options.insert(Options::ENABLE_MATH);
        source
    } else {
        &markdown
    };
    let mut math_events = math.iter();
    let mut link_depth = 0;
    let mut pending_link = None;
    for (event, range) in Parser::new_ext(&markdown[body..], options).into_offset_iter() {
        let range = body + range.start..body + range.end;
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let covered = cover(&lines, &range);
                let heading = markdown[range.clone()].trim_ascii_end();
                let end = range.start + heading.len();
                if has_rule_underline(heading) {
                    let start = end - trailing_run(heading, b'-');
                    mark_rule(&mut lines, inline.roles, start..range.end);
                    continue;
                }
                if heading.contains('\n') {
                    let byte = markdown.as_bytes()[end - 1];
                    let close = end - trailing_run(heading, byte);
                    inline.roles[close..end].fill(Some(Role::Marker));
                } else {
                    let open = range.start + level as usize;
                    inline.roles[range.start..open].fill(Some(Role::Marker));
                    let close = end - trailing_run(&markdown[open..end], b'#');
                    if close > open && markdown.as_bytes()[close - 1].is_ascii_whitespace() {
                        inline.roles[close..end].fill(Some(Role::Marker));
                    }
                }
                lines[covered.end - 1].ends_heading = true;
                for line in &mut lines[covered] {
                    line.kind = Block::Heading(level as u8);
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let covered = cover(&lines, &range);
                let marker = range.start - lines[covered.start].range.start;
                open.push(containers.len());
                quote_depth += 1;
                containers.push(Container::new(covered, Indent::Quote(marker)));
            }
            Event::Start(Tag::List(_)) => lists.push(range),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                let mut covered = cover(&lines, &range);
                if range.start >= lines[covered.start].range.end
                    && lines.get(covered.start + 1).is_some_and(|next| {
                        next.range.start < range.end && text[next.range.clone()].starts_with('\t')
                    })
                {
                    covered.start += 1;
                }
                let parent = open.last().and_then(|&index| {
                    let container = &containers[index];
                    match container.indent {
                        Indent::Item { marker, .. } if container.lines.start < covered.start => {
                            Some(lines[container.lines.start].range.start + marker)
                        }
                        _ => None,
                    }
                });
                let line = &mut lines[covered.start];
                let visible = &text[line.range.clone()];
                let mut item = range.start.saturating_sub(line.range.start);
                let mut parsed = None;
                if visible.contains('\t') {
                    let mut cursor = ContainerPrefix::default();
                    for &parent in &open {
                        cursor.consume(visible, &containers[parent], covered.start);
                    }
                    item = cursor.byte;
                    parsed = Some(cursor.open_item(visible));
                }
                let (prefix, width) = item_prefix(visible, item);
                let (marker, width) = parsed.unwrap_or_else(|| {
                    (
                        visible.len() - visible[item..].trim_start_matches(SPACE).len(),
                        width,
                    )
                });
                line.prefix = item + prefix;
                let end = marker + list_marker_len(&visible[marker..]);
                if end <= line.range.len() {
                    line.list_item = Some(ListItem {
                        marker: marker..end,
                        parent,
                        list_range: lists.last().unwrap().clone(),
                        end_line: covered.end,
                        enclosing_on_line: line.list_item.take().map(Box::new),
                    });
                }
                open.push(containers.len());
                containers.push(Container::new(covered, Indent::Item { width, marker }));
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                open.pop();
                quote_depth -= 1;
            }
            Event::End(TagEnd::Item) => {
                open.pop();
            }
            Event::TaskListMarker(done) => {
                let item = &mut containers[*open.last().unwrap()];
                let Indent::Item { marker, .. } = item.indent else {
                    unreachable!()
                };
                let line = &mut lines[item.lines.start];
                let end = range.end - line.range.start;
                let visible = &text[line.range.clone()];
                let list_end = marker + list_marker_len(&visible[marker..]);
                let column = columns(0, &visible[..list_end]);
                if columns(column, &visible[list_end..end - 3]) - column > 4 {
                    continue;
                }
                line.prefix = visible.len() - visible[end..].trim_start_matches(SPACE).len();
                item.task = Some(Task {
                    group: line.range.clone(),
                    done,
                    marker: Some(marker..end),
                });
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let byte = text.as_bytes()[range.start];
                let size = leading_run(&text[range.clone()], byte);
                inline.roles[range.start..range.start + size].fill(Some(Role::Marker));
                fence = Some((byte, size));
                if highlight {
                    syntax_fence = syntax::Fence::new(&info, range.clone());
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(fence) = syntax_fence.take() {
                    fence.highlight(text, inline.roles);
                }
                let mut covered = cover(&lines, &range);
                let first = covered.start;
                let last_fence = fence.and_then(|(byte, size)| {
                    let end = range.start + markdown[range.clone()].trim_ascii_end().len();
                    let close = end - trailing_run(&markdown[range.start..end], byte);
                    (end - close >= size
                        && close >= inline.content_end
                        && close > lines[first].range.end)
                        .then_some(close..end)
                });
                if let Some(marker) = &last_fence {
                    inline.roles[marker.clone()].fill(Some(Role::Marker));
                } else if fence.is_some()
                    && quote_depth == 0
                    && range.end == text.len()
                    && lines
                        .get(covered.end)
                        .is_some_and(|line| line.range.start == text.len())
                {
                    covered.end += 1;
                }
                let group = physical_group(&lines, &covered);
                let last = covered.end - 1;
                let opening = fence
                    .take()
                    .map(|(_, size)| range.start..range.start + size);
                for (index, line) in lines[covered].iter_mut().enumerate() {
                    let marker = if index == 0 {
                        opening.as_ref()
                    } else if first + index == last {
                        last_fence.as_ref()
                    } else {
                        None
                    };
                    line.kind = Block::Code;
                    line.code = Some(Code {
                        group: group.clone(),
                        fence: marker.map(|marker| {
                            marker.start - line.range.start..marker.end - line.range.start
                        }),
                    });
                }
            }
            Event::Start(Tag::Emphasis) => inline.open(range.start, 1, Role::Italic),
            Event::End(TagEnd::Emphasis) => inline.close(range.end - 1, range.end),
            Event::Start(Tag::Strong) => inline.open(range.start, 2, Role::Bold),
            Event::End(TagEnd::Strong) => inline.close(range.end - 2, range.end),
            Event::Start(Tag::Strikethrough) | Event::End(TagEnd::Strikethrough) => {
                let opening = matches!(event, Event::Start(_));
                if !opening {
                    inline.content_end = range.end;
                }
                if !text[range.clone()].starts_with("~~") {
                    continue;
                }
                let start = if opening { range.start } else { range.end - 2 };
                if strike_depth > 0 && strike_end < start {
                    strikes.push((strike_end..start, InlineStrike::Text));
                }
                strike_end = start + 2;
                strikes.push((start..strike_end, InlineStrike::Marker));
                if opening {
                    strike_depth += 1;
                } else {
                    strike_depth -= 1;
                }
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                if link_depth == 0 {
                    pending_link = Some((link_type, dest_url));
                }
                link_depth += 1;
                inline.open(range.start, 1, Role::Link);
            }
            Event::Start(Tag::Image {
                dest_url,
                link_type,
                ..
            }) => {
                if link_depth == 0 && !dest_url.is_empty() && dest_url.len() <= 4096 {
                    let index = line_index(&lines, range.start);
                    let line = &mut lines[index];
                    let mut range = range.clone();
                    if link_type == LinkType::Collapsed && text[range.end..].starts_with("[]") {
                        range.end += 2;
                    }
                    if range.end <= line.range.end
                        && [range.start, range.end].into_iter().all(|offset| {
                            GraphemeCursor::new(offset, text.len(), true)
                                .is_boundary(text, 0)
                                .unwrap_or(false)
                        })
                    {
                        line.images.push(Image {
                            range,
                            destination: dest_url.into_string(),
                        });
                    }
                }
                pending_link = None;
                link_depth += 1;
                inline.open(range.start, 2, Role::Link);
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                link_depth -= 1;
                let label_end = inline.end.max(inline.content_end).min(range.end);
                inline.close(label_end, range.end);
                if link_depth == 0
                    && let Some((link_type, dest_url)) = pending_link.take()
                {
                    let index = line_index(&lines, range.start);
                    let line = &mut lines[index];
                    let mut range = range;
                    if link_type == LinkType::Collapsed && text[range.end..].starts_with("[]") {
                        range.end += 2;
                    }
                    if range.end <= line.range.end
                        && let Some(label) = link_label(text, &range, label_end, link_type)
                    {
                        line.links.push(Link {
                            range,
                            label,
                            destination: if link_type == LinkType::Email {
                                format!("mailto:{dest_url}")
                            } else {
                                dest_url.into_string()
                            },
                        });
                    }
                }
            }
            Event::Code(_) => {
                let source = &text[range.clone()];
                if source.contains('\n') {
                    literal_ranges.push(range.clone());
                }
                let size = leading_run(source, b'`');
                let covered = cover(&lines, &range);
                for line in &mut lines[covered] {
                    line.inline_code.push(InlineCode {
                        range: range.clone(),
                        ticks: size,
                    });
                }
                inline.open(range.start, size, Role::Code);
                inline.close(range.end - size, range.end);
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {
                let span = math_events.next().unwrap();
                debug_assert_eq!(span.range, range);
                inline.mark(range.start, span.content.start);
                inline.mark(span.content.end, range.end);
                inline.content_end = range.end;
            }
            Event::Text(value) => {
                inline.content_end = range.end;
                if let Some(fence) = &mut syntax_fence {
                    fence.push(range, &value);
                }
            }
            Event::Start(Tag::HtmlBlock) => literal_ranges.push(range),
            Event::Html(_) | Event::InlineHtml(_) | Event::SoftBreak | Event::HardBreak => {
                inline.content_end = range.end;
            }
            Event::Rule => mark_rule(&mut lines, inline.roles, range),
            _ => {}
        }
    }
    for span in math {
        if !options.contains(Options::ENABLE_MATH) {
            roles[span.range.start..span.content.start].fill(Some(Role::Marker));
            roles[span.content.end..span.range.end].fill(Some(Role::Marker));
        }
        let covered = cover(&lines, &span.range);
        if span.display {
            for line in &mut lines[covered.clone()] {
                line.in_display_math = true;
            }
        }
        lines[covered.start].math.push(span);
    }
    let mut containers = containers.into_iter().peekable();
    let mut strikes = strikes.as_slice();
    let mut active: Vec<Container> = Vec::new();
    let mut run_start = body;
    let mut quote_start = None;
    let mut quote_item = None;
    for (index, line) in lines.iter_mut().enumerate() {
        if let Some(item) = &mut line.list_item {
            item.parent = item.parent.filter(|&parent| parent >= run_start);
        } else {
            run_start = line.range.end;
        }
        while active
            .last()
            .is_some_and(|container| container.lines.end <= index)
        {
            active.pop();
        }
        while let Some(container) = containers.next_if(|container| container.lines.start == index) {
            active.push(container);
        }
        let visible = &text[line.range.clone()];
        if line.kind == Block::Body
            && line.images.is_empty()
            && line.math.is_empty()
            && line.links.is_empty()
            && let Some(path) = visible
                .trim()
                .strip_prefix("![[")
                .and_then(|s| s.strip_suffix("]]"))
            && !path.trim().is_empty()
            && path.len() <= 4096
            && !path.contains(['[', ']'])
        {
            line.images.push(Image {
                range: line.range.clone(),
                destination: path.trim().to_owned(),
            });
        }
        if let Some(container) = active.last()
            && let Some(key) = container.item_key()
            && (key.0 == index || !visible.trim_matches(SPACE).is_empty())
        {
            line.item_body = Some(key);
        }
        let parsed_quote = active
            .iter()
            .any(|container| matches!(container.indent, Indent::Quote(_)));
        let item = active
            .iter()
            .rfind(|container| matches!(container.indent, Indent::Item { .. }));
        let mut markers = Vec::new();
        if parsed_quote {
            let mut enclosing_item = None;
            let mut cursor = ContainerPrefix::default();
            for container in &active {
                match cursor.consume(visible, container, index) {
                    Some(Some(marker)) => {
                        markers.push(marker..marker + 1);
                        quote_item = enclosing_item;
                    }
                    Some(None) => enclosing_item = container.item_key(),
                    None => break,
                }
            }
        }
        let continues_quote = quote_start.is_some()
            && line.rule.is_none()
            && (parsed_quote || !matches!(line.kind, Block::Heading(_)))
            && !visible.trim_matches(SPACE).is_empty();
        if !markers.is_empty() || continues_quote {
            let start = *quote_start.get_or_insert(line.range.start);
            let inside_quote =
                parsed_quote || item.is_some_and(|item| item.item_key() == quote_item);
            if line.kind == Block::Body && (inside_quote || item.is_none()) {
                line.kind = Block::Quote;
            }
            let align_continuation =
                markers.is_empty() && (item.is_none() || inside_quote && line.list_item.is_none());
            line.quote = Some(Quote {
                group: start..line.range.end,
                markers,
                align_continuation,
            });
        } else {
            quote_start = None;
            quote_item = None;
        }
        if let Some(item) = item
            && let Some(task) = &item.task
        {
            line.task = Some(Task {
                group: task.group.clone(),
                done: task.done,
                marker: if index == item.lines.start {
                    task.marker.clone()
                } else {
                    None
                },
            });
        }
        let markers = line
            .quote
            .as_ref()
            .map_or(&[][..], |quote| quote.markers.as_slice());
        if line.prefix == 0 {
            line.prefix = continuation_prefix(visible, &active, markers);
        }
        if let Some(content) = line
            .quote
            .as_ref()
            .and_then(|quote| quote.content_start(visible))
        {
            line.prefix = line.prefix.max(content);
        }
        let content_start = line.range.start + line.prefix;
        strikes = &strikes[strikes.partition_point(|(range, _)| range.end <= content_start)..];
        for (range, kind) in strikes
            .iter()
            .take_while(|(range, _)| range.start < line.range.end)
        {
            let start = range.start.max(content_start) - line.range.start;
            let end = range.end.min(line.range.end) - line.range.start;
            if start < end {
                line.strikes.push((start..end, *kind));
            }
        }
        let styles = &mut roles[line.range.clone()];
        styles[..line.prefix].fill(Some(Role::Marker));
        let fallback = match line.kind {
            Block::Body => Role::Body,
            Block::Heading(_) => Role::Heading,
            Block::Quote => Role::Quote,
            Block::Code => Role::Code,
            Block::Metadata => Role::Metadata,
        };
        let mut start = 0;
        for run in styles.chunk_by(|a, b| a.unwrap_or(fallback) == b.unwrap_or(fallback)) {
            let end = start + run.len();
            line.spans.push(Span {
                range: start..end,
                role: run[0].unwrap_or(fallback),
            });
            start = end;
        }
    }
    let mut quote_end = None;
    for line in lines.iter_mut().rev() {
        if let Some(quote) = &mut line.quote {
            quote.group.end = *quote_end.get_or_insert(quote.group.end);
        } else {
            quote_end = None;
        }
    }
    independent_bullets(text, &mut lines, highlight, &literal_ranges);
    lines
}

fn independent_bullets(
    text: &str,
    lines: &mut [SourceLine],
    highlight: bool,
    mut literal_ranges: &[Range<usize>],
) {
    let mut code_run = None;
    let mut fenced_run = false;
    let mut previous_independent = false;
    for index in 0..lines.len() {
        let line = &lines[index];
        let visible = &text[line.range.clone()];
        if let Some(code) = &line.code {
            if code.group.start == line.range.start {
                fenced_run = false;
                code_run =
                    (code.fence.is_none() && line.list_item.is_none()).then_some((index, true));
            }
        } else {
            code_run = None;
        }
        literal_ranges = &literal_ranges
            [literal_ranges.partition_point(|range| range.end <= line.range.start)..];
        let mut candidate = None;
        if line.list_item.is_none()
            && (line.kind == Block::Body
                || line.kind == Block::Quote
                    && line.quote.as_ref().is_some_and(|q| !q.markers.is_empty())
                || code_run.is_some_and(|(_, allowed)| allowed))
            && !literal_ranges
                .first()
                .is_some_and(|range| range.start < line.range.end)
            && let Some(bullet) = independent_bullet(visible, line, index, highlight)
        {
            if bullet
                .code
                .as_ref()
                .is_some_and(|code| code.fence.is_some())
            {
                fenced_run = true;
            } else {
                candidate = Some(bullet);
            }
        }
        let independent = candidate.is_some();
        if let Some(mut bullet) = candidate {
            if let Some((start, allowed)) = &mut code_run {
                if *start < index {
                    let end = lines[index - 1].range.end;
                    for line in &mut lines[*start..index] {
                        line.code.as_mut().unwrap().group.end = end;
                    }
                }
                *start = index + 1;
                *allowed = true;
            }
            keep_resolved_links(&mut lines[index], &mut bullet);
            lines[index] = bullet;
        } else if let Some((start, allowed)) = &mut code_run {
            *allowed = !fenced_run && visible.trim_matches(SPACE).is_empty();
            let start = lines[*start].range.start;
            lines[index].code.as_mut().unwrap().group.start = start;
        }
        if (independent || previous_independent)
            && index > 0
            && let (previous, [line, ..]) = lines.split_at_mut(index)
            && let Some(parent) = &previous[index - 1].list_item
            && let Some(item) = &mut line.list_item
        {
            let prefix = &visible[..item.marker.start];
            let parent_start = previous[index - 1].range.start;
            let parent_prefix = &text[parent_start..parent_start + parent.marker.start];
            if prefix.trim_matches(SPACE).is_empty()
                && parent_prefix.trim_matches(SPACE).is_empty()
                && columns(0, prefix) > columns(0, parent_prefix)
            {
                item.parent = Some(parent_start + parent.marker.start);
            }
        }
        previous_independent = independent;
    }
}

fn independent_bullet(
    text: &str,
    original: &SourceLine,
    index: usize,
    highlight: bool,
) -> Option<SourceLine> {
    let quote = original
        .quote
        .as_ref()
        .filter(|quote| !quote.markers.is_empty());
    let content = quote
        .and_then(|quote| quote.content_start(text))
        .unwrap_or(0);
    let body = text[content..].trim_start_matches(SPACE);
    let indent = text.len() - body.len();
    if !matches!(
        body.as_bytes(),
        [b'-' | b'+' | b'*'] | [b'-' | b'+' | b'*', b' ' | b'\t', ..]
    ) {
        return None;
    }
    let column = columns(0, &text[..indent]);
    if column - columns(0, &text[..content]) < 4 {
        return None;
    }
    let start = original.range.start;
    let skipped = indent - column % 4;
    let mut line = parse_lines(&text[skipped..], highlight).pop()?;
    line.list_item.as_ref()?;
    line.item_body = line.item_body.map(|(_, marker)| (index, marker + skipped));
    let absolute = |range: &mut Range<usize>| {
        range.start += start + skipped;
        range.end += start + skipped;
    };
    let relative = |range: &mut Range<usize>| {
        range.start += skipped;
        range.end += skipped;
    };
    line.range = start..start + text.len();
    line.prefix += skipped;
    line.spans[0].range.end += skipped;
    for span in &mut line.spans[1..] {
        relative(&mut span.range);
    }
    for (range, _) in &mut line.strikes {
        relative(range);
    }
    for code in &mut line.inline_code {
        absolute(&mut code.range);
    }
    for math in &mut line.math {
        absolute(&mut math.range);
        absolute(&mut math.content);
    }
    for image in &mut line.images {
        absolute(&mut image.range);
    }
    for link in &mut line.links {
        absolute(&mut link.range);
        absolute(&mut link.label);
    }
    if let Some(task) = &mut line.task {
        task.group = line.range.clone();
        task.marker.iter_mut().for_each(relative);
    }
    if let Some(quote) = &mut line.quote {
        quote.group = line.range.clone();
        quote.markers.iter_mut().for_each(relative);
    }
    if let Some(code) = &mut line.code {
        code.group = line.range.clone();
        code.fence.iter_mut().for_each(relative);
    }
    line.rule.iter_mut().for_each(relative);
    if let Some(outer) = quote {
        let mut quote = outer.clone();
        if let Some(inner) = line.quote.take() {
            quote.markers.extend(inner.markers);
        }
        line.quote = Some(quote);
        if line.kind == Block::Body {
            line.kind = Block::Quote;
            for span in &mut line.spans {
                if span.role == Role::Body {
                    span.role = Role::Quote;
                }
            }
        }
    }
    let mut item = line.list_item.as_mut();
    while let Some(current) = item {
        relative(&mut current.marker);
        absolute(&mut current.list_range);
        current.end_line = index + 1;
        item = current.enclosing_on_line.as_deref_mut();
    }
    Some(line)
}

fn keep_resolved_links(original: &mut SourceLine, bullet: &mut SourceLine) {
    if bullet.kind == Block::Code || original.links.is_empty() {
        return;
    }
    let start = bullet.range.start;
    for link in original.links.drain(..) {
        let range = link.range.start - start..link.range.end - start;
        let overlaps =
            |other: &Range<usize>| other.start < link.range.end && other.end > link.range.start;
        if range.start < bullet.prefix
            || bullet.links.iter().any(|link| overlaps(&link.range))
            || bullet.images.iter().any(|image| overlaps(&image.range))
        {
            continue;
        }
        let first = bullet
            .spans
            .partition_point(|span| span.range.end <= range.start);
        let last = bullet
            .spans
            .partition_point(|span| span.range.start < range.end);
        if bullet.spans[first..last]
            .iter()
            .any(|span| span.role == Role::Code)
        {
            continue;
        }
        let mut before = bullet.spans[first].clone();
        before.range.end = range.start;
        let mut after = bullet.spans[last - 1].clone();
        after.range.start = range.end;
        let first_old = original
            .spans
            .partition_point(|span| span.range.end <= range.start);
        let styled = original.spans[first_old..]
            .iter()
            .take_while(|span| span.range.start < range.end)
            .map(|span| Span {
                range: span.range.start.max(range.start)..span.range.end.min(range.end),
                role: span.role,
            });
        bullet.spans.splice(
            first..last,
            std::iter::once(before)
                .chain(styled)
                .chain(std::iter::once(after))
                .filter(|span| !span.range.is_empty()),
        );
        bullet.links.push(link);
    }
    bullet.links.sort_unstable_by_key(|link| link.range.start);
}

fn link_label(
    text: &str,
    range: &Range<usize>,
    end: usize,
    link_type: LinkType,
) -> Option<Range<usize>> {
    let (open, close) = match link_type {
        LinkType::Inline => ('[', "]("),
        LinkType::Reference => ('[', "]["),
        LinkType::Collapsed => ('[', "][]"),
        LinkType::Shortcut => ('[', "]"),
        LinkType::Autolink | LinkType::Email => ('<', ">"),
        _ => return None,
    };
    let start = range.start + 1;
    (start < end
        && text[range.clone()].starts_with(open)
        && text[end..range.end].starts_with(close)
        && !text[start..end].trim().is_empty())
    .then_some(start..end)
}

fn markdown_source(text: &str) -> Cow<'_, str> {
    let mut lone_returns = text
        .match_indices('\r')
        .map(|(index, _)| index)
        .filter(|&index| text.as_bytes().get(index + 1) != Some(&b'\n'));
    let Some(first) = lone_returns.next() else {
        return Cow::Borrowed(text);
    };
    let mut projected = text.to_owned();
    for index in std::iter::once(first).chain(lone_returns) {
        projected.replace_range(index..index + 1, "\x7f");
    }
    Cow::Owned(projected)
}

struct Inline<'a> {
    roles: &'a mut [Option<Role>],
    active: Vec<Role>,
    end: usize,
    content_end: usize,
}

impl Inline<'_> {
    fn open(&mut self, start: usize, size: usize, role: Role) {
        self.mark(start, start + size);
        self.active.push(role);
    }

    fn close(&mut self, start: usize, end: usize) {
        self.mark(start, end);
        self.active.pop();
    }

    fn mark(&mut self, start: usize, end: usize) {
        if let Some(&role) = self.active.last() {
            self.roles[self.end..start].fill(Some(role));
        }
        self.roles[start..end].fill(Some(Role::Marker));
        self.end = end;
    }
}

fn line_index(lines: &[SourceLine], byte: usize) -> usize {
    lines.partition_point(|line| line.range.start <= byte) - 1
}

fn cover(lines: &[SourceLine], bytes: &Range<usize>) -> Range<usize> {
    line_index(lines, bytes.start)..lines.partition_point(|line| line.range.start < bytes.end)
}

pub(crate) fn has_rule_underline(heading: &str) -> bool {
    heading.ends_with("---") && heading.contains('\n')
}

fn mark_rule(lines: &mut [SourceLine], roles: &mut [Option<Role>], range: Range<usize>) {
    let index = line_index(lines, range.start);
    let line = &mut lines[index];
    let end = range.end.min(line.range.end);
    line.rule = Some(range.start - line.range.start..end - line.range.start);
    roles[range.start..end].fill(Some(Role::Marker));
}

fn leading_run(text: &str, byte: u8) -> usize {
    text.bytes().take_while(|&ch| ch == byte).count()
}

fn trailing_run(text: &str, byte: u8) -> usize {
    text.bytes().rev().take_while(|&ch| ch == byte).count()
}

fn physical_group(lines: &[SourceLine], covered: &Range<usize>) -> Range<usize> {
    lines[covered.start].range.start..lines[covered.end - 1].range.end
}

struct Container {
    lines: Range<usize>,
    indent: Indent,
    task: Option<Task>,
}

impl Container {
    fn new(covered: Range<usize>, indent: Indent) -> Self {
        Self {
            lines: covered,
            indent,
            task: None,
        }
    }

    fn item_key(&self) -> Option<(usize, usize)> {
        match self.indent {
            Indent::Item { marker, .. } => Some((self.lines.start, marker)),
            Indent::Quote(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Indent {
    Item { width: usize, marker: usize },
    Quote(usize),
}

#[derive(Clone, Copy, Default)]
struct ContainerPrefix {
    byte: usize,
    column: usize,
    physical_column: usize,
}

impl ContainerPrefix {
    fn spaces(&mut self, text: &str, width: usize) -> usize {
        let start = self.column;
        let end = start + width;
        while self.physical_column < end {
            let Some(&byte @ (b' ' | b'\t')) = text.as_bytes().get(self.byte) else {
                break;
            };
            self.physical_column = advance_column(self.physical_column, byte);
            self.byte += 1;
        }
        self.column = end.min(self.physical_column);
        self.column - start
    }

    fn punctuation(&mut self, len: usize) {
        self.byte += len;
        self.column += len;
        self.physical_column += len;
    }

    fn open_item(&mut self, text: &str) -> (usize, usize) {
        let start = self.column;
        self.spaces(text, 3);
        let marker = self.byte;
        self.punctuation(list_marker_len(&text[marker..]));
        let base = self.column - start + 1;
        self.spaces(text, 1);
        if text[self.byte..].trim_start_matches(SPACE).is_empty() {
            return (marker, base);
        }
        let minimum = *self;
        let padding = self.spaces(text, 4);
        if padding == 4 {
            *self = minimum;
            (marker, base)
        } else {
            (marker, base + padding)
        }
    }

    fn consume(
        &mut self,
        text: &str,
        container: &Container,
        index: usize,
    ) -> Option<Option<usize>> {
        let first = index == container.lines.start;
        match container.indent {
            Indent::Item { .. } if first => {
                self.open_item(text);
                Some(None)
            }
            Indent::Item { width, .. } => (self.spaces(text, width) == width).then_some(None),
            Indent::Quote(opening) => {
                self.spaces(text, 3);
                let marker = self.byte;
                if (first && marker != opening) || text.as_bytes().get(marker) != Some(&b'>') {
                    return None;
                }
                self.punctuation(1);
                self.spaces(text, 1);
                Some(Some(marker))
            }
        }
    }
}

fn advance_column(column: usize, byte: u8) -> usize {
    column + if byte == b'\t' { 4 - column % 4 } else { 1 }
}

fn columns(start: usize, text: &str) -> usize {
    text.bytes().fold(start, advance_column)
}

fn indent_prefix(text: &str, mut column: usize, width: usize) -> Option<usize> {
    let end = column + width;
    for (index, byte) in text
        .bytes()
        .enumerate()
        .take_while(|&(_, byte)| matches!(byte, b' ' | b'\t'))
    {
        column = advance_column(column, byte);
        if column >= end {
            return (column == end).then_some(index + 1);
        }
    }
    None
}

fn item_prefix(line: &str, start: usize) -> (usize, usize) {
    let text = &line[start..];
    let item = text.trim_start_matches(SPACE);
    let size = text.len() - item.len() + list_marker_len(item);
    let rest = &text[size..];
    let content = rest.trim_start_matches(SPACE);
    let spaces = rest.len() - content.len();
    let column = if text[..size + spaces].contains('\t') {
        columns(0, &line[..start])
    } else {
        0
    };
    let after_marker = columns(column, &text[..size]);
    let padding = columns(after_marker, &rest[..spaces]) - after_marker;
    let width = if !content.is_empty() && (1..=4).contains(&padding) {
        padding
    } else {
        1
    };
    (
        size + indent_prefix(rest, after_marker, width).unwrap_or(0),
        after_marker - column + width,
    )
}

fn list_marker_len(item: &str) -> usize {
    item.bytes().take_while(u8::is_ascii_digit).count() + 1
}

fn continuation_prefix(text: &str, active: &[Container], markers: &[Range<usize>]) -> usize {
    let mut prefix = 0;
    let mut column = 0;
    let mut markers = markers.iter();
    for container in active {
        let end = match container.indent {
            Indent::Item { width, .. } => {
                indent_prefix(&text[prefix..], column, width).map(|consumed| prefix + consumed)
            }
            Indent::Quote(_) => markers.next().map(|marker| after_quote(text, marker.end)),
        };
        let Some(end) = end else { break };
        column = columns(column, &text[prefix..end]);
        prefix = end;
    }
    prefix
}

fn after_quote(text: &str, marker_end: usize) -> usize {
    marker_end + usize::from(text[marker_end..].starts_with(SPACE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled<'a>(text: &'a str, line: &SourceLine) -> Vec<(&'a str, Role)> {
        let text = &text[line.range.clone()];
        let mut end = 0;
        let spans = line
            .spans
            .iter()
            .map(|span| {
                assert_eq!(span.range.start, end);
                assert!(span.range.start < span.range.end);
                end = span.range.end;
                (&text[span.range.clone()], span.role)
            })
            .collect();
        assert_eq!(end, text.len());
        spans
    }

    #[test]
    fn keeps_utf8_bytes_crlf_and_the_trailing_empty_line() {
        let text = "## Élan ##\r\n雪 **世界**\r\n";
        let view = lines(text);
        assert_eq!(view.len(), 3);
        assert_eq!(view[0].range, 0..11);
        assert_eq!(view[0].kind, Block::Heading(2));
        assert_eq!(view[1].range, 13..27);
        assert_eq!(view[2].range, text.len()..text.len());
        assert_eq!(view[2].kind, Block::Body);
        assert_eq!(
            styled(text, &view[0]),
            [
                ("##", Role::Marker),
                (" Élan ", Role::Heading),
                ("##", Role::Marker)
            ]
        );
        assert_eq!(
            styled(text, &view[1]),
            [
                ("雪 ", Role::Body),
                ("**", Role::Marker),
                ("世界", Role::Bold),
                ("**", Role::Marker)
            ]
        );
        assert!(styled(text, &view[2]).is_empty());
        assert_eq!(lines("").len(), 1);
        assert_eq!(lines("end\r")[0].range, 0..4);
    }

    fn math_slices<'a>(text: &'a str, line: &SourceLine) -> Vec<(&'a str, &'a str, bool)> {
        line.math
            .iter()
            .map(|math| {
                (
                    &text[math.range.clone()],
                    &text[math.content.clone()],
                    math.display,
                )
            })
            .collect()
    }

    #[test]
    fn math_uses_source_bytes_and_belongs_to_its_opening_line() {
        let text = "é $λ$ and $$雪$$.\r\n\r\n  $$ x + y $$  \r\n\r\n $$  \r\n  α + β\r\n$$ \r\n";
        let view = lines(text);
        assert_eq!(
            math_slices(text, &view[0]),
            [("$λ$", "λ", false), ("$$雪$$", "雪", false)]
        );
        assert_eq!(view[0].math[0].range, 3..7);
        assert_eq!(view[0].math[0].content, 4..6);
        assert_eq!(
            math_slices(text, &view[2]),
            [("$$ x + y $$", " x + y ", true)]
        );
        assert_eq!(
            math_slices(text, &view[4]),
            [("$$  \r\n  α + β\r\n$$", "  \r\n  α + β\r\n", true)]
        );
        assert!(view[5..].iter().all(|line| line.math.is_empty()));
        assert_eq!(
            styled(text, &view[0]),
            [
                ("é ", Role::Body),
                ("$", Role::Marker),
                ("λ", Role::Body),
                ("$", Role::Marker),
                (" and ", Role::Body),
                ("$$", Role::Marker),
                ("雪", Role::Body),
                ("$$", Role::Marker),
                (".", Role::Body),
            ]
        );
        assert_eq!(
            styled(text, &view[6]),
            [("$$", Role::Marker), (" ", Role::Body)]
        );
    }

    #[test]
    fn math_keeps_literal_dollars_and_existing_inline_styles() {
        let text = concat!(
            "---\ntitle: $metadata$\n---\n",
            "`$code$` and \\$escaped\\$\n\n",
            "$unmatched `code$` and [$5](url)\n\n",
            "```tex\n$$\n$code$\n$$\n```\n\n    $indented$\n\n",
            "$5 and $10, or $5–$10. **bold**, [link](url), and [~~strike~~](url); [$x$](url).\n\n",
            "$$ $$ $$$$ $ $ $unmatched\n\n\\$$escaped$$ and $$$triple$$$\n",
        );
        let view = lines(text);
        let math: Vec<_> = view
            .iter()
            .flat_map(|line| math_slices(text, line))
            .collect();
        assert_eq!(math, [("$x$", "x", false)]);
        let line = view.iter().find(|line| !line.math.is_empty()).unwrap();
        let styles = styled(text, line);
        assert!(styles.contains(&("bold", Role::Bold)));
        assert!(styles.contains(&("link", Role::Link)));
        assert!(styles.contains(&("x", Role::Link)));
        assert_eq!(line.strikes.len(), 3);
        assert_eq!(
            link_slices(text, line),
            [
                ("[link](url)", "link", "url"),
                ("[~~strike~~](url)", "~~strike~~", "url"),
                ("[$x$](url)", "$x$", "url"),
            ]
        );
    }

    #[test]
    fn rejected_math_keeps_inline_and_reference_links() {
        let text = "$unmatched [label$](url)\n\n[cost $5-$10] and $x$\n\n[cost $5-$10]: url";
        let view = lines(text);
        assert!(view[0].math.is_empty());
        assert!(styled(text, &view[0]).contains(&("label$", Role::Link)));
        assert_eq!(math_slices(text, &view[2]), [("$x$", "x", false)]);
        assert!(styled(text, &view[2]).contains(&("cost $5-$10", Role::Link)));
        assert_eq!(
            link_slices(text, &view[0]),
            [("[label$](url)", "label$", "url")]
        );
        assert_eq!(
            link_slices(text, &view[2]),
            [("[cost $5-$10]", "cost $5-$10", "url")]
        );
    }

    #[test]
    fn display_math_does_not_cross_markdown_boundaries() {
        for between in [
            "\n\nprose\n",
            "\n- item\n",
            "\n> quote\n",
            "\n```\ncode\n```\n",
        ] {
            let text = format!("$$\n{between}$$\n");
            assert!(
                lines(&text).iter().all(|line| line.math.is_empty()),
                "{text:?}"
            );
        }
        let text = "before $$\n*x*\n$$ after\n\n$x\ny$";
        let view = lines(text);
        assert!(view.iter().all(|line| line.math.is_empty()));
        assert!(styled(text, &view[1]).contains(&("x", Role::Italic)));

        let text = "$$unmatched\n$$x$$\n\n$5-$2+2$";
        let view = lines(text);
        assert!(view[0].math.is_empty());
        assert_eq!(math_slices(text, &view[1]), [("$$x$$", "x", true)]);
        assert_eq!(math_slices(text, &view[3]), [("$2+2$", "2+2", false)]);
    }

    #[test]
    fn dashes_after_prose_are_a_rule_without_a_blank_line() {
        let text = "First line\r\nThe final results.\r\n----\r\n# Implementation Plan";
        let view = lines(text);
        assert!(
            view[..3]
                .iter()
                .all(|line| line.kind == Block::Body && !line.ends_heading)
        );
        assert_eq!(styled(text, &view[1]), [("The final results.", Role::Body)]);
        assert_eq!(view[2].rule, Some(0..4));
        assert_eq!(view[3].kind, Block::Heading(1));
        assert_eq!(lines("Title\n===")[0].kind, Block::Heading(1));
        assert_eq!(lines("## Heading ---")[0].kind, Block::Heading(2));
    }

    #[test]
    fn standalone_display_before_rule_is_not_a_setext_heading() {
        let text = "$$\nx^2+y^2=z^2\n$$\n---\n\nHeading $x$\n---\n\n$$z$$\n--";
        let view = lines(text);
        assert_eq!(
            math_slices(text, &view[0]),
            [("$$\nx^2+y^2=z^2\n$$", "\nx^2+y^2=z^2\n", true)]
        );
        assert!(view[..4].iter().all(|line| line.kind == Block::Body));
        assert_eq!(view[3].rule, Some(0..3));
        assert_eq!(styled(text, &view[3]), [("---", Role::Marker)]);
        assert_eq!(view[5].kind, Block::Body);
        assert!(!view[6].ends_heading);
        assert_eq!(view[6].rule, Some(0..3));
        assert_eq!(math_slices(text, &view[5]), [("$x$", "x", false)]);
        assert_eq!(view[8].kind, Block::Heading(2));
        assert!(view[9].rule.is_none());

        let text = "Intro\n$$\nx^2\n$$\n---";
        let view = lines(text);
        assert_eq!(
            math_slices(text, &view[1]),
            [("$$\nx^2\n$$", "\nx^2\n", true)]
        );
        assert_eq!(view[4].rule, Some(0..3));
    }

    #[test]
    fn currency_leaves_the_next_grouped_formula_intact() {
        let text = "$5-$(x+1)$ and $2+2$(units)";
        let view = lines(text);
        assert_eq!(
            math_slices(text, &view[0]),
            [("$(x+1)$", "(x+1)", false), ("$2+2$", "2+2", false)]
        );
        assert_eq!(styled(text, &view[0])[0], ("$5-", Role::Body));
    }

    #[test]
    fn display_math_between_prose_preserves_tex_and_crlf() {
        let text = concat!(
            "For $ax^2 + bx + c = 0$ with $a \\ne 0$, the roots are\r\n",
            "$$\r\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\r\n$$\r\n",
            "The discriminant is $\\Delta = b^2 - 4ac$.\r\n\r\n",
            "$$\n\\begin{aligned}\na &= b \\\\\nc &= d\n\\end{aligned}\n$$",
        );
        let view = lines(text);
        assert_eq!(view[0].math.len(), 2);
        assert_eq!(
            math_slices(text, &view[1]),
            [(
                "$$\r\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\r\n$$",
                "\r\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\r\n",
                true,
            )]
        );
        assert!(view[2..4].iter().all(|line| line.math.is_empty()));
        assert_eq!(view[4].math.len(), 1);
        assert_eq!(
            math_slices(text, &view[6]),
            [(
                "$$\n\\begin{aligned}\na &= b \\\\\nc &= d\n\\end{aligned}\n$$",
                "\n\\begin{aligned}\na &= b \\\\\nc &= d\n\\end{aligned}\n",
                true,
            )]
        );
    }

    #[test]
    fn malformed_dollars_do_not_prevent_math_elsewhere() {
        let text = format!("{}\n\n$5–$10 or ($x$) and $2 + 2$", "$$ $$$$ ".repeat(1000));
        let view = lines(&text);
        assert!(view[0].math.is_empty());
        assert_eq!(
            math_slices(&text, &view[2]),
            [("$x$", "x", false), ("$2 + 2$", "2 + 2", false)]
        );
    }

    #[test]
    fn inline_strike_uses_only_matched_double_tildes() {
        let text = concat!(
            "---\r\ntitle: ~~metadata~~\r\n---\r\n",
            "~single~\n\n~mixed~~\n\n~~unmatched\n\nplain ~~~triple~~~\n\n",
            "\\~~escaped~~\n\n`~~inline code~~`\n\n",
            "```md\n~~fenced~~\n```\n\n    ~~indented~~\n\n",
            "é \\~~~字\\~~~ after",
        );
        let view = lines(text);
        assert!(
            view[..view.len() - 1]
                .iter()
                .all(|line| line.strikes.is_empty())
        );
        let line = view.last().unwrap();
        let source = &text[line.range.clone()];
        assert_eq!(
            line.strikes
                .iter()
                .map(|(range, kind)| (&source[range.clone()], *kind))
                .collect::<Vec<_>>(),
            [
                ("~~", InlineStrike::Marker),
                ("字\\~", InlineStrike::Text),
                ("~~", InlineStrike::Marker)
            ]
        );
    }

    #[test]
    fn keeps_lone_carriage_returns_in_their_physical_line() {
        let text = "é\r-\t[x] item\r\n- [x] real\r\n";
        let view = lines(text);
        assert_eq!(view.len(), 3);
        assert_eq!(view[0].range, 0.."é\r-\t[x] item".len());
        assert_eq!(view[0].prefix, 0);
        assert!(view[0].task.is_none());
        assert_eq!(styled(text, &view[0]), [("é\r-\t[x] item", Role::Body)]);
        assert_eq!(view[1].task.as_ref().unwrap().marker, Some(0..5));
        assert!(view[2].range.is_empty());

        let text = "# heading\rtext\n";
        let view = lines(text);
        assert_eq!(
            styled(text, &view[0]),
            [("#", Role::Marker), (" heading\rtext", Role::Heading)]
        );
    }

    #[test]
    fn records_hanging_prefixes_for_nested_list_and_quote_markers() {
        let text = "- outer\n  1. first\n  12. inner\n      - deep\n\n> > + quoted\n> continuation\n\n#No \ninline # hash";
        let view = lines(text);
        assert_eq!(view[0].prefix, 2);
        assert_eq!(view[1].prefix, 5);
        assert_eq!(view[2].prefix, 6);
        assert_eq!(view[3].prefix, 8);
        assert_eq!(view[5].prefix, 6);
        assert_eq!(view[5].kind, Block::Quote);
        assert_eq!(view[6].prefix, 2);
        assert_eq!(view[8].kind, Block::Body);
        assert_eq!(view[9].prefix, 0);
        assert_eq!(
            styled(text, &view[2]),
            [("  12. ", Role::Marker), ("inner", Role::Body)]
        );
        assert_eq!(
            styled(text, &view[5]),
            [("> > + ", Role::Marker), ("quoted", Role::Quote)]
        );
    }

    #[test]
    fn guides_use_adjacent_parsed_item_ancestry_and_distinct_markers() {
        let text = "---\ntags:\n  - root\n    - child\n---\n- flat\n+ parent\n  1. [x] child\n     * grandchild\n  2. sibling\n\n  - distant\n    + local child\n    prose\n    - unrelated\n\n> - quoted\n>   + quoted child\n\n```md\n- literal\n  - literal\n```";
        let view = lines(text);
        let item = |index: usize| {
            let line = &view[index];
            let item = line.list_item.as_ref().unwrap();
            (&text[line.range.clone()][item.marker.clone()], item.parent)
        };
        let key = |index: usize| {
            let line = &view[index];
            Some(line.range.start + line.list_item.as_ref().unwrap().marker.start)
        };
        assert_eq!(item(5), ("-", None));
        assert_eq!(item(6), ("+", None));
        assert_eq!(item(7), ("1.", key(6)));
        assert_eq!(item(8), ("*", key(7)));
        assert_eq!(item(9), ("2.", key(6)));
        assert_eq!(item(11), ("-", None));
        assert_eq!(item(12), ("+", key(11)));
        assert_eq!(item(14), ("-", None));
        assert_eq!(item(16), ("-", None));
        assert_eq!(item(17), ("+", key(16)));
        for index in [2, 3, 10, 13, 20, 21] {
            assert!(view[index].list_item.is_none(), "line {index}");
        }
    }

    #[test]
    fn parses_independently_indented_bullets_with_inline_styles_and_tasks() {
        let text = concat!(
            "\t\t- **世界**\r\n",
            "\t\t\t+ [x] [link](url)\r\n",
            "\t\t* peer\r\n",
            "prose\r\n",
            "    * *styled*\r\n\r\n",
            "        + after blank",
        );
        let view = lines(text);
        assert_eq!(view[0].bullet(), Some(&(2..3)));
        assert_eq!(view[0].kind, Block::Body);
        assert_eq!(
            styled(text, &view[0]),
            [
                ("\t\t- **", Role::Marker),
                ("世界", Role::Bold),
                ("**", Role::Marker)
            ]
        );
        let task = view[1].task.as_ref().unwrap();
        assert!(task.done);
        assert_eq!(task.group, view[1].range);
        assert_eq!(task.marker, Some(3..8));
        assert_eq!(
            link_slices(text, &view[1]),
            [("[link](url)", "link", "url")]
        );
        assert_eq!(view[1].list_item.as_ref().unwrap().parent, Some(2));
        assert_eq!(view[2].bullet(), Some(&(2..3)));
        assert_eq!(view[2].list_item.as_ref().unwrap().parent, None);
        assert_eq!(view[4].bullet(), Some(&(4..5)));
        assert!(styled(text, &view[4]).contains(&("styled", Role::Italic)));
        assert_eq!(view[6].bullet(), Some(&(8..9)));
        assert_eq!(view[6].list_item.as_ref().unwrap().parent, None);

        for (index, inserted) in [(1, "\r\n\t\t\t+ [ ] "), (6, "\r\n        + ")] {
            let end = view[index].range.end;
            let (edits, caret) = return_edit(text, end..end, "");
            assert_eq!(edits, [(end..end, inserted.to_owned())]);
            assert_eq!(caret, end + inserted.len());
        }
    }

    #[test]
    fn independent_bullets_leave_multiline_inline_code_literal() {
        let view = lines("intro\n    - before `one\n      two`");
        assert_eq!(view[1].inline_code.len(), 1);
        assert_eq!(view[1].inline_code[0].range, view[2].inline_code[0].range);
        let text = "before `one\n    - literal`";
        let view = lines(text);
        assert!(view[1].list_item.is_none());
        assert_eq!(
            styled(text, &view[1]),
            [("    - literal", Role::Code), ("`", Role::Marker)]
        );
    }

    #[test]
    fn independent_bullets_leave_an_indented_fence_literal() {
        for (prefix, blank) in [("", ""), ("\t- bullet\n", "\n")] {
            let text = format!("{prefix}\t- ```md\n{blank}\t    - literal\n\t  ```");
            let view = lines(&text);
            let opening = usize::from(!prefix.is_empty());
            if opening != 0 {
                assert_eq!(view[0].bullet(), Some(&(1..2)));
            }
            for line in &view[opening..] {
                assert_eq!(line.kind, Block::Code);
                assert!(line.list_item.is_none());
                assert_eq!(line.code.as_ref().unwrap().group, prefix.len()..text.len());
            }
            let end = view[view.len() - 2].range.end;
            assert_eq!(
                return_edit(&text, end..end, "").0,
                [(end..end, "\n\t    ".into())]
            );
        }
    }

    #[test]
    fn independent_bullets_keep_resolved_document_links() {
        let text = "prose\n    - [雪][ref] [local](a) [second][ref]\n\n[ref]: /url";
        let view = lines(text);
        assert_eq!(view[1].bullet(), Some(&(4..5)));
        assert_eq!(
            link_slices(text, &view[1]),
            [
                ("[雪][ref]", "雪", "/url"),
                ("[local](a)", "local", "a"),
                ("[second][ref]", "second", "/url")
            ]
        );
        assert!(styled(text, &view[1]).contains(&("雪", Role::Link)));
    }

    #[test]
    fn independent_bullets_work_in_explicit_quotes() {
        let text = "> \t\t- item";
        let view = lines(text);
        assert_eq!(view[0].bullet(), Some(&(4..5)));
        let markers = &view[0].quote.as_ref().unwrap().markers;
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0], 0..1);
        assert_eq!(
            styled(text, &view[0]),
            [("> \t\t- ", Role::Marker), ("item", Role::Quote)]
        );
        let end = text.len();
        assert_eq!(
            return_edit(text, end..end, "").0,
            [(end..end, "\n> \t\t- ".into())]
        );
    }

    #[test]
    fn independent_bullets_keep_literal_and_rule_contexts() {
        let text = concat!(
            "---\ntitle: |\n    - metadata\n---\n",
            "```md\n\t+ fenced\n```\n\n",
            "    literal **code**\n    - still code\n\n",
            "  * * *\n\n",
            "    - - -\n\n",
            "    +no space\n\n",
            "    - real bullet\n",
            "    literal after bullet\n\n",
            "    - after blank\n\n",
            "<pre>\n    * html\n</pre>\n\n",
            "\t- > quoted",
        );
        let view = lines(text);
        assert_eq!(view[2].kind, Block::Metadata);
        assert_eq!(view[5].kind, Block::Code);
        assert_eq!(view[8].kind, Block::Code);
        assert_eq!(view[9].kind, Block::Code);
        assert_eq!(view[11].rule, Some(2..7));
        assert_eq!(view[13].kind, Block::Code);
        assert_eq!(view[15].kind, Block::Code);
        for index in [2, 5, 8, 9, 11, 13, 15, 18, 23] {
            assert!(view[index].list_item.is_none(), "line {index}");
        }
        assert_eq!(view[17].bullet(), Some(&(4..5)));
        assert_eq!(
            view[18].code.as_ref().unwrap().group,
            view[18].range.start..view[19].range.end,
        );
        assert_eq!(view[20].bullet(), Some(&(4..5)));
        assert_eq!(view[26].list_item.as_ref().unwrap().marker, 1..2);
        let markers = &view[26].quote.as_ref().unwrap().markers;
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0], 3..4);
    }

    #[test]
    fn keeps_authored_list_markers_before_code_but_not_markers_inside_it() {
        let view =
            lines("- parent\n  -     literal\n        - not an item\n\n````\n- not an item\n````");
        assert_eq!(view[1].kind, Block::Code);
        assert_eq!(view[1].bullet(), Some(&(2..3)));
        assert_eq!(view[1].list_item.as_ref().unwrap().parent, Some(0));
        assert!(view[2].list_item.is_none());
        assert!(view[5].list_item.is_none());
    }

    #[test]
    fn keeps_only_physical_list_indents_on_continuation_lines() {
        let text = "- one\n\n  second paragraph that wraps…\nlazy continuation\n\n  1. nested\n\n     nested paragraph\n      extra space\n  outer indent only\n\n         indented code\n\noutside paragraph\n\n    outside code";
        let view = lines(text);
        for (index, prefix) in [
            (1, 0),
            (2, 2),
            (3, 0),
            (7, 5),
            (8, 5),
            (9, 2),
            (11, 5),
            (15, 0),
        ] {
            assert_eq!(view[index].prefix, prefix, "line {index}");
        }
        assert_eq!(
            styled(text, &view[8]),
            [("     ", Role::Marker), (" extra space", Role::Body)]
        );
        assert_eq!(view[11].kind, Block::Code);
        assert_eq!(
            styled(text, &view[11]),
            [("     ", Role::Marker), ("    indented code", Role::Code)]
        );
        assert_eq!(styled(text, &view[15]), [("    outside code", Role::Code)]);
    }

    #[test]
    fn keeps_quote_and_list_indents_in_source_order() {
        let text = "> - one\n>\n>   inside quoted list\n\n- > quote\n  > inside list quote";
        let view = lines(text);
        assert_eq!(view[2].prefix, 4);
        assert_eq!(view[5].prefix, 4);
        assert_eq!(
            styled(text, &view[2]),
            [(">   ", Role::Marker), ("inside quoted list", Role::Quote)]
        );
        assert_eq!(
            styled(text, &view[5]),
            [("  > ", Role::Marker), ("inside list quote", Role::Quote)]
        );
    }

    #[test]
    fn counts_tabs_as_source_bytes_not_columns() {
        let text = "-\titem\n\n\tcontinued\n\n\t    code";
        let view = lines(text);
        assert_eq!(view[2].prefix, 1);
        assert_eq!(
            styled(text, &view[4]),
            [("\t", Role::Marker), ("    code", Role::Code)]
        );
        assert_eq!(lines("- item\n\tcontinued")[1].prefix, 0);
    }

    #[test]
    fn leaves_literal_quote_chars_in_lazy_continuations() {
        let text = "> > nested\n>     > literal";
        let view = lines(text);
        assert_eq!(view[1].prefix, 2);
        assert_eq!(
            styled(text, &view[1]),
            [("> ", Role::Marker), ("    > literal", Role::Quote)]
        );
    }

    #[test]
    fn styles_inline_markdown_without_hiding_punctuation() {
        let text = "*ital* `a*b` [é](https://example.org) \\*plain*\n\nTitle\n====";
        let view = lines(text);
        assert_eq!(
            styled(text, &view[0]),
            [
                ("*", Role::Marker),
                ("ital", Role::Italic),
                ("*", Role::Marker),
                (" ", Role::Body),
                ("`", Role::Marker),
                ("a*b", Role::Code),
                ("`", Role::Marker),
                (" ", Role::Body),
                ("[", Role::Marker),
                ("é", Role::Link),
                ("](https://example.org)", Role::Marker),
                (" \\*plain*", Role::Body),
            ]
        );
        assert_eq!(view[2].kind, Block::Heading(1));
        assert_eq!(styled(text, &view[3]), [("====", Role::Marker)]);
    }

    fn link_slices<'a>(text: &'a str, line: &'a SourceLine) -> Vec<(&'a str, &'a str, &'a str)> {
        line.links
            .iter()
            .map(|link| {
                assert!(link.range.start >= line.range.start && link.range.end <= line.range.end);
                (
                    &text[link.range.clone()],
                    &text[link.label.clone()],
                    link.destination.as_str(),
                )
            })
            .collect()
    }

    #[test]
    fn image_references_respect_source_boundaries_and_literal_blocks() {
        let text = concat!(
            "---\ncover: ![](hidden.png)\n---\n",
            "![photo][]\r\n\n",
            "[photo]: photo.png\n\n",
            "`![](raw.png)`\n\n```\n![[raw.png]]\n```\n\n",
            "\u{0d4e}![](split.png)\n",
            "![](split.png)\u{301}\n"
        );
        let images = lines(text)
            .into_iter()
            .flat_map(|l| l.images)
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 1, "{images:?}");
        assert_eq!(&text[images[0].range.clone()], "![photo][]");
        assert_eq!(images[0].destination, "photo.png");
    }

    #[test]
    fn extracts_inline_links_from_absolute_source_bytes() {
        let text = concat!(
            "---\r\ntitle: 雪\r\n---\r\n",
            "> - 雪 [the listening route](<../../../../Listening Route.md>) ",
            r#"[a \] [nested] *é* `x]`](a\(b\)&amp;c "quoted \"title\"")"#,
            "\r\n",
        );
        let view = lines(text);
        assert_eq!(
            link_slices(text, &view[3]),
            [
                (
                    "[the listening route](<../../../../Listening Route.md>)",
                    "the listening route",
                    "../../../../Listening Route.md",
                ),
                (
                    r#"[a \] [nested] *é* `x]`](a\(b\)&amp;c "quoted \"title\"")"#,
                    r"a \] [nested] *é* `x]`",
                    "a(b)&c",
                ),
            ]
        );
        let start = text.find("[the listening route]").unwrap();
        assert_eq!(view[3].links[0].label, start + 1..start + 20);
        assert!(styled(text, &view[3]).contains(&("the listening route", Role::Link)));
    }

    #[test]
    fn resolves_references_and_autolinks() {
        let text = concat!(
            "[label [nested]][ ID ], [collapsed][], [shortcut], ",
            "<https://example.org/雪>, <me@example.org>.\n\n",
            "[id]: <a space.md> \"title\"\n",
            "[collapsed]: b.md\n",
            "[shortcut]: c.md\n",
        );
        let view = lines(text);
        assert_eq!(
            link_slices(text, &view[0]),
            [
                ("[label [nested]][ ID ]", "label [nested]", "a space.md"),
                ("[collapsed][]", "collapsed", "b.md"),
                ("[shortcut]", "shortcut", "c.md"),
                (
                    "<https://example.org/雪>",
                    "https://example.org/雪",
                    "https://example.org/雪",
                ),
                (
                    "<me@example.org>",
                    "me@example.org",
                    "mailto:me@example.org"
                ),
            ]
        );
        assert!(view[1..].iter().all(|line| line.links.is_empty()));
    }

    #[test]
    fn leaves_unsupported_and_non_link_syntax_in_source() {
        let text = concat!(
            "---\ntitle: '[metadata](url)'\n---\n",
            "`[inline code](url)` ![image [inner](url)](image) ",
            "[outer ![image](image)](url) [broken]( [missing] [](url)\n\n",
            "> [multiline\n> label](url) [title](url\n> \"subtitle\") [ok](url)\n\n",
            "```\n[fenced](url)\n```\n\n    [indented](url)\n",
        );
        let view = lines(text);
        let links: Vec<_> = view
            .iter()
            .flat_map(|line| link_slices(text, line))
            .collect();
        assert_eq!(links, [("[ok](url)", "ok", "url")]);
    }

    #[test]
    fn styles_fences_and_leaves_code_literal() {
        let text = "> ~~~ rust\n> **字**\n> ~~~~~\n\n# title\n\n```\n# not a heading";
        let view = lines(text);
        assert_eq!(view[0].kind, Block::Code);
        assert_eq!(view[0].prefix, 2);
        assert_eq!(
            styled(text, &view[0]),
            [("> ~~~", Role::Marker), (" rust", Role::Code)]
        );
        assert_eq!(
            styled(text, &view[1]),
            [("> ", Role::Marker), ("**字**", Role::Code)]
        );
        assert_eq!(styled(text, &view[2]), [("> ~~~~~", Role::Marker)]);
        assert_eq!(view[4].kind, Block::Heading(1));
        assert_eq!(view[7].kind, Block::Code);
    }

    #[test]
    fn projects_only_real_task_markers_and_owned_continuations() {
        let text = ">   12. [X]\t  世界\r\n>       continued\r\n>       - plain child\r\n>         child continuation\r\n>   13. [ ] todo\r\n>   14. [x]literal\r\n\r\n`- [x] literal`";
        let view = lines(text);
        let task = view[0].task.as_ref().unwrap();
        assert!(task.done);
        assert_eq!(task.group, view[0].range);
        assert_eq!(task.marker, Some(4..11));
        assert_eq!(view[0].prefix, 14);
        assert_eq!(
            styled(text, &view[0]),
            [(">   12. [X]\t  ", Role::Marker), ("世界", Role::Quote)]
        );
        let continuation = view[1].task.as_ref().unwrap();
        assert!(continuation.done);
        assert_eq!(continuation.group, task.group);
        assert_eq!(continuation.marker, None);
        assert!(view[2].task.is_none());
        assert!(view[3].task.is_none());
        let todo = view[4].task.as_ref().unwrap();
        assert!(!todo.done);
        assert_eq!(todo.group, view[4].range);
        assert_eq!(todo.marker, Some(4..11));
        assert!(view[5].task.is_none());
        assert!(view[7].task.is_none());

        let text = ">\t- [x] hi\n>     > quote\n>\t  > more";
        let view = lines(text);
        assert_eq!(view[0].task.as_ref().unwrap().marker, Some(2..7));
        assert_eq!(view[0].prefix, 8);
        assert_eq!(view[1].quote.as_ref().unwrap().markers, [0..1, 6..7]);
        assert_eq!(view[2].quote.as_ref().unwrap().markers, [0..1, 4..5]);

        let view = lines("- outer\r\n\t- [x] nested");
        assert!(view[0].task.is_none());
        let nested = view[1].task.as_ref().unwrap();
        assert_eq!(nested.group, view[1].range);
        assert_eq!(nested.marker, Some(1..6));

        let view = lines("-\t\t[x] literal\n-\t[x] task");
        assert!(view[0].task.is_none());
        assert_eq!(view[1].task.as_ref().unwrap().marker, Some(0..5));
    }

    #[test]
    fn projects_outer_quote_groups_and_only_physical_delimiters() {
        let text = "> > + 雪 > prose\n> >   continued\nlazy continuation\n>     > literal\n>\n>     > code\n\nplain";
        let view = lines(text);
        for (index, markers) in [
            (0, &[0, 2][..]),
            (1, &[0, 2]),
            (2, &[]),
            (3, &[0]),
            (4, &[0]),
            (5, &[0]),
        ] {
            let quote = view[index].quote.as_ref().unwrap();
            assert_eq!(quote.group, view[0].range.start..view[5].range.end);
            assert!(
                quote
                    .markers
                    .iter()
                    .cloned()
                    .eq(markers.iter().map(|&i| i..i + 1)),
                "line {index}"
            );
        }
        assert!(view[6].quote.is_none());
        assert!(view[7].quote.is_none());

        let view = lines("> > `first\n>     > last`");
        assert_eq!(view[1].prefix, 2);
        assert_eq!(
            view[1].quote.as_ref().unwrap().markers,
            std::slice::from_ref(&(0..1))
        );
        let text = "- [x] item\n  > quote\n\t> more";
        let view = lines(text);
        assert_eq!(
            view[2].quote.as_ref().unwrap().markers,
            std::slice::from_ref(&(1..2))
        );
        assert!(view[2].task.as_ref().unwrap().done);
        assert_eq!(view[2].prefix, 3);
        assert_eq!(
            styled(text, &view[2]),
            [("\t> ", Role::Marker), ("more", Role::Quote)]
        );
    }

    #[test]
    fn visual_quote_continues_in_its_outer_list_item() {
        let text = "- > # Heading\n  prose\n- Another item";
        let view = lines(text);
        assert_eq!(view[0].kind, Block::Heading(1));
        assert_eq!(view[1].kind, Block::Quote);
        assert_eq!(
            styled(text, &view[1]),
            [("  ", Role::Marker), ("prose", Role::Quote)]
        );
        assert!(view[1].quote.as_ref().unwrap().align_continuation);
        assert!(!view[2].quote.as_ref().unwrap().align_continuation);
        assert_eq!(view[2].kind, Block::Body);
        assert!(view[2].list_item.is_some());
    }

    #[test]
    fn unquoted_headings_end_the_visual_quote_until_a_new_marker() {
        let text = "---\nkey: |\n  > yaml\n---\n```\n> literal\n```\n>First\ncontinuation\n# Heading\n- bullet\n  - child\n```\n> literal\n```\n> Last\n   \noutside";
        let view = lines(text);
        let first = view[7].range.start..view[8].range.end;
        for (index, line) in view.iter().enumerate() {
            let quote = line.quote.as_ref();
            assert_eq!(
                quote.map(|quote| &quote.group),
                match index {
                    7 | 8 => Some(&first),
                    15 => Some(&view[15].range),
                    _ => None,
                },
                "line {index}"
            );
            if let Some(quote) = quote {
                assert_eq!(quote.markers.len(), usize::from(matches!(index, 7 | 15)));
            }
        }
        let quoted_heading = "> First\nsecond\n> ===";
        for line in lines(quoted_heading) {
            assert_eq!(line.kind, Block::Heading(1));
            assert_eq!(line.quote.unwrap().group, 0..quoted_heading.len());
        }
        assert_eq!(view[9].kind, Block::Heading(1));
        assert!(view[11].list_item.as_ref().unwrap().parent.is_some());
        assert!(view[13].code.is_some());
    }

    #[test]
    fn unquoted_dividers_end_the_quote_before_subsequent_prose() {
        for rule in ["---", "***", "___"] {
            let text = format!(">At the pier\r\nNobody moves\r\n{rule}\r\nOutside\r\n> Back");
            let view = lines(&text);
            assert!(view[2].rule.is_some());
            assert_eq!(view[0].quote.as_ref().unwrap().group.end, view[1].range.end);
            assert!(view[2].quote.is_none() && view[3].quote.is_none());
            assert_eq!(view[3].kind, Block::Body);
            assert_eq!(view[4].quote.as_ref().unwrap().group, view[4].range);
        }
    }

    #[test]
    fn projects_code_groups_and_fence_punctuation_without_ghost_lines() {
        let text = "> ~~~ rust\r\n> > literal\r\n>\r\n> ~~~~~  \r\n> after\r\n\r\n    indented\r\n\r\n    next\r\n\r\n```lang\r\n    ```\r\n\r\n";
        let view = lines(text);
        for (index, fence) in [(0, Some(2..5)), (1, None), (2, None), (3, Some(2..7))] {
            let code = view[index].code.as_ref().unwrap();
            assert_eq!(code.group, view[0].range.start..view[3].range.end);
            assert_eq!(code.fence, fence, "line {index}");
            assert_eq!(
                view[index].quote.as_ref().unwrap().markers,
                std::slice::from_ref(&(0..1))
            );
        }
        for index in [4, 5, 9] {
            assert!(view[index].code.is_none(), "line {index}");
        }
        for index in 6..=8 {
            let code = view[index].code.as_ref().unwrap();
            assert_eq!(code.group, view[6].range.start..view[8].range.end);
            assert_eq!(code.fence, None);
        }
        for (index, fence) in [(10, Some(0..3)), (11, None), (12, None), (13, None)] {
            let code = view[index].code.as_ref().unwrap();
            assert_eq!(code.group, view[10].range.start..text.len());
            assert_eq!(code.fence, fence, "line {index}");
        }

        let view = lines("> ```\r\n> still open\r\noutside");
        assert_eq!(view[1].code.as_ref().unwrap().group, 0..view[1].range.end);
        assert!(view[2].code.is_none());
        let view = lines("```\r\n```\r\n");
        assert_eq!(view[1].code.as_ref().unwrap().fence, Some(0..3));
        assert!(view[2].code.is_none());
    }

    #[test]
    fn shares_header_boundaries_and_keeps_delimiters_as_metadata() {
        let head = "\u{feff}---\r\ntags: [work, 'écrire']\r\n...\r\n";
        let text = format!("{head}# Body");
        assert_eq!(header_range(&text), Some(0..head.len()));
        let view = lines(&text);
        for line in &view[..3] {
            assert_eq!(line.kind, Block::Metadata);
            assert_eq!(
                styled(&text, line),
                [(&text[line.range.clone()], Role::Metadata)]
            );
        }
        assert_eq!(view[3].kind, Block::Heading(1));
        assert_eq!(header_range("---\n---"), Some(0..7));
        assert_eq!(header_range("---\nno closing fence"), None);
        assert_eq!(header_range("body\n---\nkey: value\n---"), None);
        let view = lines("---\n---\n");
        assert_eq!(view[2].kind, Block::Body);
    }
}
