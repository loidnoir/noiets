use std::ops::Range;

use crate::{display_map::DisplayMap, elements};

use markdown::{LineKind, Token};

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

pub(crate) struct LineCx<'a> {
    pub text: &'a str,
    pub start: usize,
}

impl LineCx<'_> {
    pub fn local(&self, range: &Range<usize>) -> Range<usize> {
        range.start - self.start..range.end - self.start
    }
}

pub(crate) struct TokenCx<'a> {
    pub line: &'a LineCx<'a>,
    pub tokens: &'a [Token],
    pub index: usize,
}

impl TokenCx<'_> {
    pub fn token(&self) -> &Token {
        &self.tokens[self.index]
    }

    pub fn prev(&self) -> Option<&Token> {
        self.index.checked_sub(1).and_then(|i| self.tokens.get(i))
    }

    pub fn next(&self) -> Option<&Token> {
        self.tokens.get(self.index + 1)
    }

    pub fn range(&self) -> Range<usize> {
        self.line.local(&self.token().range)
    }

    pub fn value(&self, token: &Token) -> &str {
        &self.line.text[self.line.local(&token.range)]
    }
}

#[derive(Default)]
pub(crate) struct PreviewParts {
    pub hidden: Vec<Range<usize>>,
    pub decoration: BlockDecoration,
    pub chips: Vec<Chip>,
    pub links: Vec<Link>,
}

impl PreviewParts {
    pub fn link(&mut self, range: Range<usize>, kind: LinkKind, target: &str) {
        self.links.push(Link {
            range,
            kind,
            target: target.to_owned(),
        });
    }
}

impl Preview {
    pub fn new(text: &str, start: usize, kind: &LineKind, tokens: &[Token]) -> Self {
        if matches!(
            kind,
            LineKind::TableRow | LineKind::TableDelimiterRow | LineKind::Code { .. }
        ) {
            return Self::default();
        }
        let mut parts = PreviewParts::default();
        let line = LineCx { text, start };
        elements::line_preview(kind, &line, &mut parts);
        for (index, token) in tokens.iter().enumerate() {
            let cx = TokenCx {
                line: &line,
                tokens,
                index,
            };
            if token.kind.hidden_in_preview() {
                parts.hidden.push(cx.range());
            } else {
                elements::token_preview(&cx, &mut parts);
            }
        }
        Self {
            map: DisplayMap::new(parts.hidden),
            decoration: parts.decoration,
            chips: parts.chips,
            links: parts.links,
        }
    }
}
