use std::borrow::Cow;

use gpui::{App, Global, Hsla, Window, WindowAppearance, rgb};

use crate::source::SyntaxRole;

pub const PROSE: &str = ".SystemUIFont";
pub const MONO: &str = ".AppleSystemUIFontMonospaced";
pub const QUOTE: &str = "Libron";

pub struct Metrics;

impl Metrics {
    pub const WIDTH: f32 = 1026.;
    pub const GUTTER: f32 = 24.;
    pub const TOP: f32 = 40.;
    pub const FONT: f32 = 15.;
    pub const LINE: f32 = 22.;
    pub const HEADER_BOTTOM: f32 = 6.;
    pub const HEADING_GAP: f32 = 12.;
    pub const HEADING_BOTTOM: f32 = Self::HEADING_GAP / 3.;
    pub const HEADING_LEADING: f32 = 4.;
    pub const TABLE_MIN_WIDTH: f32 = 68.;
    pub const TABLE_ROW: f32 = 30.;
    pub const TABLE_SEPARATOR: f32 = 16.;
    pub const LABEL: f32 = 13.;
    pub const TITLEBAR: f32 = 48.;

    pub fn heading_size(level: u8) -> f32 {
        match level {
            1 => 24.,
            2 => 20.,
            3 => 18.,
            _ => 16.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub comment: u32,
    pub keyword: u32,
    pub function: u32,
    pub variable: u32,
    pub string: u32,
    pub number: u32,
    pub r#type: u32,
    pub operator: u32,
    pub punctuation: u32,
}

impl SyntaxPalette {
    pub(crate) fn color(self, role: SyntaxRole) -> u32 {
        match role {
            SyntaxRole::Comment => self.comment,
            SyntaxRole::Keyword => self.keyword,
            SyntaxRole::Function => self.function,
            SyntaxRole::Variable => self.variable,
            SyntaxRole::String => self.string,
            SyntaxRole::Number => self.number,
            SyntaxRole::Type => self.r#type,
            SyntaxRole::Operator => self.operator,
            SyntaxRole::Punctuation => self.punctuation,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    pub text: u32,
    pub muted: u32,
    pub marker: u32,
    pub heading: u32,
    pub layout: u32,
    pub category: [u32; 8],
    pub code: u32,
    pub code_block: u32,
    pub glass_overlay: Option<Hsla>,
    pub table_bg: u32,
    pub syntax: SyntaxPalette,
    pub quote: u32,
    pub selection: u32,
}

pub const KODA_GLADE: Palette = Palette {
    bg: 0xf4f4f4,
    text: 0x31333a,
    muted: 0x52555e,
    marker: 0xacaeb6,
    heading: 0x173c67,
    layout: 0x417cc0,
    category: [
        0x7e1a11, 0x603a00, 0x204b0b, 0x004b3a, 0x114374, 0x39318f, 0x651d82, 0x7d104c,
    ],
    code: 0x7a3e9d,
    code_block: 0x7a3e9d,
    glass_overlay: None,
    table_bg: 0xececec,
    syntax: SyntaxPalette {
        comment: 0x52555e,
        keyword: 0x525252,
        function: 0x173c67,
        variable: 0x31333a,
        string: 0x448c27,
        number: 0x7a3e9d,
        r#type: 0x708b8d,
        operator: 0x708b8d,
        punctuation: 0x708b8d,
    },
    quote: 0x52555e,
    selection: 0xececec,
};

pub const KODA_MOSS: Palette = Palette {
    bg: 0x222222,
    text: 0xc1c4cc,
    muted: 0x6e7075,
    marker: 0x636569,
    heading: 0x417cc0,
    layout: 0x3467a3,
    category: [
        0xffaea0, 0xf2cb84, 0x9bdb8e, 0x80d8c3, 0x9ec7ff, 0xb6b4ff, 0xd9aef4, 0xffabcf,
    ],
    code: 0xdfdf8e,
    code_block: 0xc1c4cc,
    glass_overlay: None,
    table_bg: 0x1d1d1d,
    syntax: SyntaxPalette {
        comment: 0x6e7075,
        keyword: 0x999999,
        function: 0x417cc0,
        variable: 0xc1c4cc,
        string: 0x95cb82,
        number: 0xdfdf8e,
        r#type: 0x708b8d,
        operator: 0x708b8d,
        punctuation: 0x708b8d,
    },
    quote: 0x6e7075,
    selection: 0x30464a,
};

impl Global for Palette {}

impl Palette {
    pub fn current(window: &Window, cx: &App) -> Self {
        cx.try_global::<Self>()
            .copied()
            .unwrap_or_else(|| Self::for_appearance(window.appearance()))
    }

    pub(crate) fn for_editor(self, blurred: bool) -> Self {
        let tint = match (blurred, self) {
            (true, KODA_GLADE) => rgb(0xffffff),
            (true, KODA_MOSS) => rgb(self.bg).blend(rgb(self.text).opacity(0.10)),
            _ => return self,
        };
        Self {
            quote: self.text,
            glass_overlay: Some(tint.opacity(0.8).into()),
            ..self
        }
    }

    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => KODA_GLADE,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => KODA_MOSS,
        }
    }
}

pub fn register_fonts(cx: &App) -> gpui::Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!("../../../assets/fonts/Libron-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/Libron-Italic.ttf")),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/Libron-Bold.ttf")),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/Libron-BoldItalic.ttf"
        )),
    ])
}
