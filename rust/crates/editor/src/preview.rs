use std::ops::Range;

use markdown::{LineKind, Token, TokenKind};

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewOptions {
    pub live_preview_enabled: bool,
    pub always_preview: bool,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            live_preview_enabled: true,
            always_preview: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Url,
    Wiki,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    OpenLink {
        kind: LinkKind,
        target: String,
    },
    OpenImage {
        reference: String,
        source: crate::ImageSource,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub range: Range<usize>,
    pub kind: LinkKind,
    pub target: String,
}

pub(crate) struct Chip {
    pub range: Range<usize>,
    pub tag: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BlockDecoration {
    #[default]
    None,
    Bullet(usize),
    Task(usize, bool),
    Ordered(usize, Option<bool>),
    Quote,
    Rule,
}

#[derive(Default)]
pub(crate) struct Preview {
    pub map: DisplayMap,
    pub decoration: BlockDecoration,
    pub chips: Vec<Chip>,
    pub links: Vec<Link>,
}

impl Preview {
    pub fn new(text: &str, start: usize, kind: &LineKind, tokens: &[Token]) -> Self {
        use TokenKind::*;
        if matches!(
            kind,
            LineKind::TableRow | LineKind::TableDelimiterRow | LineKind::Code { .. }
        ) {
            return Self::default();
        }
        let mut preview = Self::default();
        let mut hidden = Vec::new();
        let local = |range: &Range<usize>| range.start - start..range.end - start;
        match kind {
            LineKind::ListItem {
                marker_range,
                ordered,
                task,
                ..
            } => {
                let marker = local(marker_range);
                if let Some(task) = task {
                    let collapse_from = if *ordered { marker.end } else { marker.start };
                    hidden.push(collapse_from..task.range.end - start);
                    preview.decoration = if *ordered {
                        BlockDecoration::Ordered(marker.end, Some(task.checked))
                    } else {
                        BlockDecoration::Task(marker.start, task.checked)
                    };
                } else if *ordered {
                    preview.decoration = BlockDecoration::Ordered(marker.end, None);
                } else {
                    preview.decoration = BlockDecoration::Bullet(marker.start);
                    hidden.push(marker);
                }
            }
            LineKind::Blockquote { marker_range, .. } => {
                hidden.push(local(marker_range));
                preview.decoration = BlockDecoration::Quote;
            }
            LineKind::HorizontalRule => {
                hidden.push(0..text.len());
                preview.decoration = BlockDecoration::Rule;
            }
            LineKind::FenceDelimiter { .. } => {
                let concealed = text.char_indices().nth(3).map_or(text.len(), |(at, _)| at);
                hidden.push(0..concealed);
            }
            _ => {}
        }
        let value = |token: &Token| &text[local(&token.range)];
        for (index, token) in tokens.iter().enumerate() {
            let range = local(&token.range);
            if token.kind.hidden_in_preview() {
                hidden.push(range);
                continue;
            }
            let prev = index.checked_sub(1).and_then(|i| tokens.get(i));
            let next = tokens.get(index + 1);
            let mut link = |range, kind, target: &str| {
                preview.links.push(Link {
                    range,
                    kind,
                    target: target.to_owned(),
                })
            };
            match token.kind {
                InlineCode => preview.chips.push(Chip { range, tag: None }),
                LinkText => {
                    let closer = tokens[index + 1..].iter().position(|bracket| {
                        bracket.kind == LinkBracket
                            && bracket.range.start == token.range.end
                            && value(bracket) == "]("
                    });
                    if let Some(url) = closer
                        .and_then(|i| tokens.get(index + i + 2))
                        .filter(|token| token.kind == LinkUrl)
                    {
                        link(range, LinkKind::Url, value(url));
                    }
                }
                LinkUrl
                    if prev.is_some_and(|bracket| {
                        bracket.kind == LinkBracket
                            && bracket.range.end == token.range.start
                            && value(bracket) == "]("
                    }) =>
                {
                    hidden.push(range)
                }
                LinkUrl => link(range, LinkKind::Url, value(token)),
                WikiLinkTarget => {
                    if next
                        .is_some_and(|marker| marker.kind == WikiLinkMarker && value(marker) == "|")
                    {
                        hidden.push(range);
                        if let Some(alias) = tokens
                            .get(index + 2)
                            .filter(|alias| alias.kind == WikiLinkAlias)
                        {
                            link(local(&alias.range), LinkKind::Wiki, value(token));
                        }
                    } else {
                        link(range, LinkKind::Wiki, value(token));
                    }
                }
                TagName => {
                    let start = prev
                        .filter(|prev| prev.kind == TagMarker)
                        .map_or(range.start, |prev| prev.range.start - start);
                    let range = start..range.end;
                    let name = value(token);
                    preview.chips.push(Chip {
                        range: range.clone(),
                        tag: Some(name.to_lowercase()),
                    });
                    link(range, LinkKind::Tag, name);
                }
                _ => {}
            }
        }
        preview.map = DisplayMap::new(hidden);
        preview
    }
}

#[derive(Default)]
pub(crate) struct DisplayMap {
    hidden: Vec<Range<usize>>,
    removed: Vec<usize>,
    display_edges: Vec<usize>,
}

impl DisplayMap {
    pub fn collapsed(len: usize) -> Self {
        Self::new(std::iter::once(0..len).collect())
    }
    fn new(mut ranges: Vec<Range<usize>>) -> Self {
        ranges.sort_unstable_by_key(|range| range.start);
        let mut hidden = Vec::<Range<usize>>::new();
        for range in ranges.into_iter().filter(|range| !range.is_empty()) {
            if let Some(last) = hidden.last_mut().filter(|last| last.end >= range.start) {
                last.end = last.end.max(range.end);
            } else {
                hidden.push(range);
            }
        }
        let mut total = 0;
        let mut display_edges = Vec::new();
        let removed = hidden
            .iter()
            .map(|range| {
                display_edges.push(range.start - total);
                total += range.len();
                total
            })
            .collect();
        Self {
            hidden,
            removed,
            display_edges,
        }
    }

    #[cfg(test)]
    pub fn hidden(&self) -> &[Range<usize>] {
        &self.hidden
    }

    fn removed_before(&self, index: usize) -> usize {
        index.checked_sub(1).map_or(0, |i| self.removed[i])
    }

    pub fn to_display(&self, source: usize) -> usize {
        let index = self.hidden.partition_point(|range| range.end <= source);
        let in_hidden = self
            .hidden
            .get(index)
            .map_or(0, |range| source.saturating_sub(range.start));
        source - self.removed_before(index) - in_hidden
    }

    pub fn to_source(&self, display: usize, forward: bool) -> usize {
        let index = self
            .display_edges
            .partition_point(|&edge| edge < display || (forward && edge == display));
        display + self.removed_before(index)
    }

    pub fn hides_interior(&self, source: usize) -> bool {
        let index = self.hidden.partition_point(|range| range.end <= source);
        self.hidden
            .get(index)
            .is_some_and(|range| range.start < source)
    }

    pub fn snap(&self, source: usize, forward: bool) -> usize {
        self.to_source(self.to_display(source), forward)
    }

    pub fn visible_text(&self, source: &str) -> String {
        let mut text = String::with_capacity(self.to_display(source.len()));
        let mut from = 0;
        for hidden in &self.hidden {
            text.push_str(&source[from..hidden.start]);
            from = hidden.end;
        }
        text.push_str(&source[from..]);
        text
    }
}
