use gpui::{App, Hsla, Pixels, Rgba, TextSystem, WindowAppearance, px, rgb};

use crate::fonts::EditorFonts;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorPalette {
    pub primary: Hsla,
    pub editor_background: Hsla,
    pub editor_text: Hsla,
    pub muted: Hsla,
    pub inline_code: Hsla,
    pub code_background: Hsla,
    pub highlight_background: Hsla,
    pub code_keyword: Hsla,
    pub code_type: Hsla,
    pub code_string: Hsla,
    pub code_comment: Hsla,
    pub code_number: Hsla,
    pub code_property: Hsla,
    pub mode_insert: Hsla,
    pub mode_visual: Hsla,
    pub selection: Hsla,
    pub caret: Hsla,
}

impl EditorPalette {
    fn standard(dark: bool) -> Self {
        let color = |light: Rgba, night: Rgba| if dark { night.into() } else { light.into() };
        let primary = rgb(0x5faaec).into();
        Self {
            primary,
            editor_background: color(srgb(0.972, 0.970, 0.962), gray(0.145)),
            editor_text: color(gray(0.16), gray(0.86)),
            muted: color(gray(0.68), gray(0.45)),
            inline_code: color(srgb(0.72, 0.25, 0.35), srgb(0.90, 0.51, 0.55)),
            code_background: color(gray(0.935), rgb(0x1d1d1d)),
            highlight_background: color(srgb(1., 0.95, 0.60), srgb(0.42, 0.37, 0.12)),
            code_keyword: color(srgb(0.61, 0.15, 0.55), srgb(0.988, 0.365, 0.486)),
            code_type: color(srgb(0.16, 0.42, 0.62), srgb(0.463, 0.800, 0.878)),
            code_string: color(srgb(0.75, 0.28, 0.16), srgb(0.906, 0.776, 0.392)),
            code_comment: color(gray(0.58), srgb(0.498, 0.518, 0.565)),
            code_number: color(srgb(0.15, 0.45, 0.40), srgb(0.702, 0.616, 0.953)),
            code_property: color(srgb(0.16, 0.42, 0.62), srgb(0.620, 0.816, 0.447)),
            mode_insert: rgb(0xcf503a).into(),
            mode_visual: rgb(0x8d53d4).into(),
            selection: color(rgb(0xb3d7ff), rgb(0x3f638b)),
            caret: primary,
        }
    }
}

fn srgb(r: f32, g: f32, b: f32) -> Rgba {
    Rgba { r, g, b, a: 1. }
}

fn gray(white: f32) -> Rgba {
    srgb(white, white, white)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipAppearance {
    pub corner_radius: Pixels,
    pub horizontal_padding: Pixels,
    pub height_inset: Pixels,
}

impl Default for ChipAppearance {
    fn default() -> Self {
        Self {
            corner_radius: px(2.),
            horizontal_padding: px(1.),
            height_inset: px(3.),
        }
    }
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeBlockAppearance {
    pub padding: Pixels,
}

impl Default for CodeBlockAppearance {
    fn default() -> Self {
        Self { padding: px(10.) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditorTheme {
    pub light: EditorPalette,
    pub dark: EditorPalette,
    pub fonts: EditorFonts,
    pub tag_chip: TagChipAppearance,
    pub inline_code_chip: ChipAppearance,
    pub code_block: CodeBlockAppearance,
    pub line_spacing: Pixels,
    pub paragraph_spacing: Pixels,
    pub max_column_width: Pixels,
    pub minimum_horizontal_inset: Pixels,
    pub vertical_inset: Pixels,
}

impl EditorTheme {
    pub fn standard(cx: &App) -> Self {
        Self {
            light: EditorPalette::standard(false),
            dark: EditorPalette::standard(true),
            fonts: EditorFonts::standard(cx.text_system()),
            tag_chip: TagChipAppearance::default(),
            inline_code_chip: ChipAppearance::default(),
            code_block: CodeBlockAppearance::default(),
            line_spacing: px(3.5),
            paragraph_spacing: px(0.),
            max_column_width: px(760.),
            minimum_horizontal_inset: px(28.),
            vertical_inset: px(28.),
        }
    }

    pub fn palette(&self, appearance: WindowAppearance) -> EditorPalette {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => self.light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => self.dark,
        }
    }

    pub fn body_line_height(&self, text_system: &TextSystem) -> Pixels {
        let body = &self.fonts.body;
        let font = text_system.resolve_font(&body.font);
        let size = body.size.max(px(1.));
        let natural =
            (text_system.ascent(font, size) + text_system.descent(font, size).abs()).ceil();
        (natural + self.line_spacing).max(px(1.))
    }

    pub fn horizontal_inset(&self, width: Pixels) -> Pixels {
        self.minimum_horizontal_inset
            .max((width - self.max_column_width) / 2.)
    }
}
