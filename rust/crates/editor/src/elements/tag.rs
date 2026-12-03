use super::chip::{Chip, ChipKind};
use crate::preview::{Link, LinkKind, PreviewParts, TokenCx};
use crate::{ChipAppearance, EditorPalette, EditorTheme, TagColourProvider};

use crate::presentation::{Ink, Runs, Style};

use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
};

use crate::theme::{TAG_BASE_COUNT, tag_base_colour};
use gpui::{Hsla, Pixels, Rgba, px};
use markdown::{BlockScan, TokenKind, line_tokens};

const DARKEN_FACTOR: f32 = 0.72;
const LIGHTEN_FACTOR: f32 = 0.25;
const COUNT: usize = TAG_BASE_COUNT * 3;

pub struct TagColourStore {
    slots: HashMap<String, usize>,
    used: [bool; COUNT],
}

impl Default for TagColourStore {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            used: [false; COUNT],
        }
    }
}

impl TagColourStore {
    pub fn palette_colour(index: usize) -> Hsla {
        let slot = index % COUNT;
        let mut color = tag_base_colour(slot % TAG_BASE_COUNT);
        let adjust = |c| match slot / TAG_BASE_COUNT {
            1 => c * DARKEN_FACTOR,
            2 => c + (1. - c) * LIGHTEN_FACTOR,
            _ => c,
        };
        color = Rgba {
            r: adjust(color.r),
            g: adjust(color.g),
            b: adjust(color.b),
            ..color
        };
        color.into()
    }

    pub fn prepare<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names
            .into_iter()
            .map(str::to_lowercase)
            .collect::<BTreeSet<_>>()
        {
            self.assign(name);
        }
    }

    pub fn prepare_document(&mut self, text: &str) {
        let scan = BlockScan::scan(text);
        self.prepare(
            scan.lines
                .iter()
                .flat_map(|line| line_tokens(text, line))
                .filter_map(|token| (token.kind == TokenKind::TagName).then(|| &text[token.range])),
        );
    }

    fn assign(&mut self, name: String) -> usize {
        let next = self.slots.len() % COUNT;
        *self.slots.entry(name).or_insert_with(|| {
            let slot = self.used.iter().position(|used| !used).unwrap_or(next);
            self.used[slot] = true;
            slot
        })
    }

    pub fn colour(&mut self, name: &str) -> Hsla {
        Self::palette_colour(self.assign(name.to_lowercase()))
    }
}

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Text;
}

pub(super) fn badge_style(runs: &mut Runs, range: Range<usize>, appearance: TagChipAppearance) {
    runs.apply(range, |style| {
        style.placement = crate::presentation::RunPlacement::CapCentered {
            size_delta: appearance.text_size_delta,
        }
    });
}

pub(super) struct TagSpan<'a> {
    pub range: Range<usize>,
    target: &'a str,
}

impl TagSpan<'_> {
    pub fn link(&self, offset: usize) -> Link {
        Link {
            range: offset + self.range.start..offset + self.range.end,
            kind: LinkKind::Tag,
            target: self.target.to_owned(),
        }
    }

    fn colour_key(&self) -> String {
        self.target.to_lowercase()
    }

    pub fn chip_colour(
        &self,
        palette: EditorPalette,
        appearance: TagChipAppearance,
        provider: Option<&TagColourProvider>,
    ) -> Hsla {
        match provider {
            Some(provider) => chip_colour(&self.colour_key(), palette, appearance, Some(provider)),
            None => chip_colour("", palette, appearance, None),
        }
    }
}

pub(super) fn span<'a>(cx: &'a TokenCx<'_>) -> TagSpan<'a> {
    let range = cx.range();
    let start = cx
        .prev()
        .filter(|prev| prev.kind == TokenKind::TagMarker)
        .map_or(range.start, |prev| prev.range.start - cx.line.start);
    TagSpan {
        range: start..range.end,
        target: cx.value(cx.token()),
    }
}

pub(super) fn token_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    let tag = span(cx);
    parts.chips.push(Chip {
        range: tag.range.clone(),
        kind: ChipKind::Tag(tag.colour_key()),
    });
    parts.links.push(tag.link(0));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagChipAppearance {
    pub geometry: ChipAppearance,
    pub opacity: f32,
    pub text_size_delta: Pixels,
}

impl Default for TagChipAppearance {
    fn default() -> Self {
        Self {
            geometry: ChipAppearance::default(),
            opacity: 0.14,
            text_size_delta: px(-2.),
        }
    }
}

pub(super) fn chip_appearance(theme: &EditorTheme) -> ChipAppearance {
    theme.tag_chip.geometry
}

pub(super) fn chip_colour(
    key: &str,
    palette: EditorPalette,
    appearance: TagChipAppearance,
    provider: Option<&TagColourProvider>,
) -> Hsla {
    Hsla {
        a: appearance.opacity.clamp(0., 1.),
        ..provider.map_or(palette.primary, |provider| provider(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_sorted_case_insensitive_stable_and_wrap() {
        let mut store = TagColourStore::default();
        store.prepare(["Reading", "coding", "CODING"]);
        assert_eq!(store.colour("CODING"), TagColourStore::palette_colour(0));
        assert_eq!(store.colour("reading"), TagColourStore::palette_colour(1));
        let names = (2..48).map(|i| format!("tag-{i:02}")).collect::<Vec<_>>();
        store.prepare(names.iter().rev().map(String::as_str));
        for (i, name) in names.iter().enumerate() {
            assert_eq!(store.colour(name), TagColourStore::palette_colour(i + 2));
        }
        store.prepare(["zz", "yy"]);
        assert_eq!(store.colour("YY"), TagColourStore::palette_colour(48));
        assert_eq!(store.colour("zz"), TagColourStore::palette_colour(49));
    }

    #[test]
    fn palette_variants_match_swift() {
        let base = gpui::rgb(0xde2618);
        for (index, transform) in [
            (0, (1., 0.)),
            (16, (0.72, 0.)),
            (32, (0.75, 0.25)),
            (48, (1., 0.)),
        ] {
            let actual: Rgba = TagColourStore::palette_colour(index).into();
            for (value, expected) in [actual.r, actual.g, actual.b]
                .into_iter()
                .zip([base.r, base.g, base.b])
            {
                assert!((value - (expected * transform.0 + transform.1)).abs() < 0.0001);
            }
        }
    }
}
