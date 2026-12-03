use gpui::{App, Hsla, Pixels, Rgba, TextSystem, WindowAppearance, px, rgb};

use crate::{
    ChipAppearance, CodeBlockAppearance, ImageAppearance, ListAppearance, ParagraphAppearance,
    QuoteAppearance, RuleAppearance, StrikethroughAppearance, TableAppearance, TagChipAppearance,
    fonts::EditorFonts,
};

const ACCENT_LIGHT: u32 = 0x325cc0;
const ACCENT_DARK: u32 = 0x8ebeec;
const EDITOR_BACKGROUND_LIGHT: u32 = 0xf7f7f7;
const EDITOR_BACKGROUND_DARK: u32 = 0x101010;
const EDITOR_TEXT_LIGHT: u32 = 0x000000;
const EDITOR_TEXT_DARK: u32 = 0xb0b0b0;
const MUTED_LIGHT: u32 = 0x696969;
const MUTED_DARK: u32 = 0x777777;
const MATH_LIGHT: u32 = 0x7a3e9d;
const MATH_DARK: u32 = 0xd9ba73;
const CODE_BACKGROUND_LIGHT: u32 = 0xe2eeee;
const CODE_BACKGROUND_DARK: u32 = 0x272727;
const HIGHLIGHT_BACKGROUND_LIGHT: u32 = 0xd3e2cd;
const HIGHLIGHT_BACKGROUND_DARK: u32 = 0x28362d;
const CODE_KEYWORD_LIGHT: u32 = 0x525252;
const CODE_KEYWORD_DARK: u32 = 0x777777;
const CODE_TYPE_LIGHT: u32 = 0x708b8d;
const CODE_TYPE_DARK: u32 = 0x777777;
const CODE_STRING_LIGHT: u32 = 0x448c27;
const CODE_STRING_DARK: u32 = 0xffffff;
const CODE_COMMENT_LIGHT: u32 = 0x696969;
const CODE_COMMENT_DARK: u32 = 0x50585d;
const CODE_NUMBER_LIGHT: u32 = 0x7a3e9d;
const CODE_NUMBER_DARK: u32 = 0xd9ba73;
const CODE_PROPERTY_LIGHT: u32 = 0x325cc0;
const CODE_PROPERTY_DARK: u32 = 0xffffff;
const SELECTION_LIGHT: u32 = 0xbfd9d9;
const SELECTION_DARK: u32 = 0x474747;
const MODE_INSERT_LIGHT: u32 = 0xd13e23;
const MODE_INSERT_DARK: u32 = 0xff7676;
const MODE_VISUAL_LIGHT: u32 = 0x7a3e9d;
const MODE_VISUAL_DARK: u32 = 0x458ee6;
const TAG_BASE_HUES: [u32; 16] = [
    0xde2618, 0xd14917, 0xd9c50f, 0xb0c41a, 0x8dd10f, 0x0fd13c, 0x1ad986, 0x0dd6bb, 0x0dc1e0,
    0x0d8ce0, 0x1857d6, 0x6019e3, 0x8814db, 0xd52ef2, 0xe629b6, 0xe82771,
];
pub(crate) const TAG_BASE_COUNT: usize = TAG_BASE_HUES.len();

pub(crate) fn tag_base_colour(index: usize) -> Rgba {
    rgb(TAG_BASE_HUES[index])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorPalette {
    pub primary: Hsla,
    pub editor_background: Hsla,
    pub editor_text: Hsla,
    pub muted: Hsla,
    pub math: Hsla,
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
        let color = |light, night| rgb(if dark { night } else { light }).into();
        let primary = color(ACCENT_LIGHT, ACCENT_DARK);
        Self {
            primary,
            editor_background: color(EDITOR_BACKGROUND_LIGHT, EDITOR_BACKGROUND_DARK),
            editor_text: color(EDITOR_TEXT_LIGHT, EDITOR_TEXT_DARK),
            muted: color(MUTED_LIGHT, MUTED_DARK),
            math: color(MATH_LIGHT, MATH_DARK),
            code_background: color(CODE_BACKGROUND_LIGHT, CODE_BACKGROUND_DARK),
            highlight_background: color(HIGHLIGHT_BACKGROUND_LIGHT, HIGHLIGHT_BACKGROUND_DARK),
            code_keyword: color(CODE_KEYWORD_LIGHT, CODE_KEYWORD_DARK),
            code_type: color(CODE_TYPE_LIGHT, CODE_TYPE_DARK),
            code_string: color(CODE_STRING_LIGHT, CODE_STRING_DARK),
            code_comment: color(CODE_COMMENT_LIGHT, CODE_COMMENT_DARK),
            code_number: color(CODE_NUMBER_LIGHT, CODE_NUMBER_DARK),
            code_property: color(CODE_PROPERTY_LIGHT, CODE_PROPERTY_DARK),
            selection: color(SELECTION_LIGHT, SELECTION_DARK),
            mode_insert: color(MODE_INSERT_LIGHT, MODE_INSERT_DARK),
            mode_visual: color(MODE_VISUAL_LIGHT, MODE_VISUAL_DARK),
            caret: primary,
        }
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
    pub list: ListAppearance,
    pub quote: QuoteAppearance,
    pub rule: RuleAppearance,
    pub table: TableAppearance,
    pub image: ImageAppearance,
    pub math: crate::MathAppearance,
    pub mermaid: crate::MermaidAppearance,
    pub strikethrough: StrikethroughAppearance,
    pub underline: crate::UnderlineAppearance,
    pub task: crate::TaskAppearance,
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
            list: ListAppearance::default(),
            quote: QuoteAppearance::default(),
            rule: RuleAppearance::default(),
            table: TableAppearance::default(),
            image: ImageAppearance::default(),
            math: crate::MathAppearance::default(),
            mermaid: crate::MermaidAppearance::default(),
            strikethrough: StrikethroughAppearance::default(),
            underline: crate::UnderlineAppearance::default(),
            task: crate::TaskAppearance::default(),
            line_spacing: px(3.5),
            paragraph_spacing: ParagraphAppearance::default().spacing,
            max_column_width: px(760.),
            minimum_horizontal_inset: px(28.),
            vertical_inset: px(28.),
        }
    }

    pub(crate) fn with_nonnegative_layout_heights(&self) -> Option<Self> {
        let zero = px(0.);
        let needs_clamp = self.rule.row_height < zero
            || self.table.row_height < zero
            || self.table.delimiter_height < zero
            || self.image.vertical_margin < zero
            || self.image.max_width < zero
            || self.image.max_height < zero
            || self.paragraph_spacing < zero
            || self.code_block.gap < zero
            || self
                .fonts
                .headings
                .iter()
                .any(|role| role.spacing_before < zero || role.spacing_after < zero);
        needs_clamp.then(|| {
            let mut theme = self.clone();
            theme.rule.row_height = theme.rule.row_height.max(zero);
            theme.table.row_height = theme.table.row_height.max(zero);
            theme.table.delimiter_height = theme.table.delimiter_height.max(zero);
            theme.image.vertical_margin = theme.image.vertical_margin.max(zero);
            theme.image.max_width = theme.image.max_width.max(zero);
            theme.image.max_height = theme.image.max_height.max(zero);
            theme.paragraph_spacing = theme.paragraph_spacing.max(zero);
            theme.code_block.gap = theme.code_block.gap.max(zero);
            for role in &mut theme.fonts.headings {
                role.spacing_before = role.spacing_before.max(zero);
                role.spacing_after = role.spacing_after.max(zero);
            }
            theme
        })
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
