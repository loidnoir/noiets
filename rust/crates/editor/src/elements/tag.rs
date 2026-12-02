use crate::ChipAppearance;
use crate::preview::{Chip, LinkKind, PreviewParts, TokenCx};

use crate::presentation::{Ink, Style};

use std::collections::{BTreeSet, HashMap};

use gpui::{Hsla, Rgba, rgb};
use markdown::{BlockScan, TokenKind, line_tokens};

const BASE: [u32; 16] = [
    0xde2618, 0xd14917, 0xd9c50f, 0xb0c41a, 0x8dd10f, 0x0fd13c, 0x1ad986, 0x0dd6bb, 0x0dc1e0,
    0x0d8ce0, 0x1857d6, 0x6019e3, 0x8814db, 0xd52ef2, 0xe629b6, 0xe82771,
];
const COUNT: usize = BASE.len() * 3;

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
        let mut color = rgb(BASE[slot % BASE.len()]);
        let adjust = |c| match slot / BASE.len() {
            1 => c * 0.72,
            2 => c + (1. - c) * 0.25,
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
        let base = rgb(0xde2618);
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

pub(super) fn token_style(style: &mut Style) {
    style.ink = Ink::Text;
}

pub(super) fn token_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    let range = cx.range();
    let start = cx
        .prev()
        .filter(|prev| prev.kind == TokenKind::TagMarker)
        .map_or(range.start, |prev| prev.range.start - cx.line.start);
    let range = start..range.end;
    let name = cx.value(cx.token());
    parts.chips.push(Chip {
        range: range.clone(),
        tag: Some(name.to_lowercase()),
    });
    parts.link(range, LinkKind::Tag, name);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagChipAppearance {
    pub geometry: ChipAppearance,
    pub opacity: f32,
}

impl Default for TagChipAppearance {
    fn default() -> Self {
        Self {
            geometry: ChipAppearance::default(),
            opacity: 0.14,
        }
    }
}

pub(crate) fn chip_colour(color: Option<Hsla>, primary: Hsla, opacity: f32) -> Hsla {
    Hsla {
        a: opacity.clamp(0., 1.),
        ..color.unwrap_or(primary)
    }
}
