use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

use ab_glyph::Font;
use gpui::{DevicePixels, Pixels, RenderImage, Size, SvgRenderer, SvgSize, px, size};
use ratex_font::{FontId, katex_ttf_glyph_char};
use ratex_font_loader::{
    load_fonts_for_items_parsed, outline_cache::get_or_compute_outline_fontvec,
};
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_lexer::lexer::Lexer;
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{Color, MathStyle, display_item::DisplayItem};

const MAX_SOURCE_BYTES: usize = 3072;
const MAX_DRAW_ITEMS: usize = 2048;
const MAX_SVG_BYTES: usize = 4 * 1024 * 1024;
const MAX_EDGE: f32 = 8192.;
const MAX_DEVICE_PIXELS: f32 = 2_097_152.;

#[derive(Clone)]
pub(crate) struct Formula {
    pub image: Arc<RenderImage>,
    pub size: Size<Pixels>,
    pub baseline: Pixels,
}

pub(crate) fn render(
    source: &str,
    display: bool,
    font_size: Pixels,
    color: u32,
    scale: f32,
    svg: &SvgRenderer,
) -> Option<Formula> {
    let font_size = f32::from(font_size);
    if source.len() > MAX_SOURCE_BYTES
        || source.trim().is_empty()
        || !(0. < font_size && font_size <= MAX_EDGE)
        || !scale.is_finite()
        || scale <= 0.
    {
        return None;
    }
    catch_unwind(AssertUnwindSafe(|| {
        typeset(source, display, font_size, color, scale, svg)
    }))
    .ok()
    .flatten()
}

fn typeset(
    source: &str,
    display: bool,
    font_size: f32,
    color: u32,
    scale: f32,
    rasterizer: &SvgRenderer,
) -> Option<Formula> {
    if Lexer::new(source).any(|token| {
        matches!(
            token.text.as_str(),
            r"\def"
                | r"\gdef"
                | r"\edef"
                | r"\xdef"
                | r"\let"
                | r"\futurelet"
                | r"\global"
                | r"\long"
                | r"\newcommand"
                | r"\renewcommand"
                | r"\providecommand"
                | r"\message"
                | r"\errmessage"
                | r"\href"
                | r"\url"
                | r"\htmlStyle"
                | r"\htmlClass"
                | r"\htmlData"
                | r"\htmlId"
                | r"\html@mathml"
                | r"\llap"
                | r"\rlap"
                | r"\clap"
                | r"\mathllap"
                | r"\mathrlap"
                | r"\mathclap"
        )
    }) {
        return None;
    }
    let nodes = ratex_parser::Parser::new(source).parse().ok()?;
    let [r, g, b] = [color >> 16, color >> 8, color].map(|c| (c & 0xff) as f32 / 255.);
    let root = layout(
        &nodes,
        &LayoutOptions {
            style: if display {
                MathStyle::Display
            } else {
                MathStyle::Text
            },
            color: Color::rgb(r, g, b),
            ..Default::default()
        },
    );
    let width = root.width as f32 * font_size;
    let height = (root.height + root.depth) as f32 * font_size;
    let baseline = root.height as f32 * font_size;
    let device_width = (width * scale).ceil();
    let device_height = (height * scale).ceil();
    if !(0. < width && width <= MAX_EDGE && 0. < height && height <= MAX_EDGE)
        || !(0. ..=height).contains(&baseline)
        || !(1. ..=MAX_EDGE).contains(&device_width)
        || !(1. ..=MAX_EDGE).contains(&device_height)
        || device_width * device_height > MAX_DEVICE_PIXELS
    {
        return None;
    }
    validate_layout(&root).ok()?;
    let mut list = to_display_list(&root);
    if list.items.len() > MAX_DRAW_ITEMS {
        return None;
    }
    list.items.retain(|item| {
        !matches!(item, DisplayItem::GlyphPath { char_code, .. }
        if char::from_u32(*char_code).is_some_and(char::is_whitespace))
    });
    if list.items.is_empty() || !embedded_glyphs_only(&list.items) {
        return None;
    }
    let dashes = list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Line {
                width,
                thickness,
                dashed: true,
                ..
            } => Some(width.abs() / thickness),
            _ => None,
        })
        .sum::<f64>();
    if !(0. ..=16_384.).contains(&dashes) {
        return None;
    }
    let mut svg = render_to_svg_with_color_syntax(
        &list,
        &SvgOptions {
            font_size: f64::from(font_size),
            padding: 0.,
            embed_glyphs: true,
            ..Default::default()
        },
        SvgColorSyntax::Rgb,
    );
    if svg.len() > MAX_SVG_BYTES || svg.contains("<text") || svg.contains("<image") {
        return None;
    }
    let root_end = svg.find('>')?;
    let root = svg[..root_end].replace("pt\"", "px\"");
    svg.replace_range(..root_end, &root);
    let parsed = rasterizer.parse_svg(svg.as_bytes()).ok()?;
    let image = rasterizer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(
                DevicePixels(device_width as i32),
                DevicePixels(device_height as i32),
            )),
        )
        .ok()?;
    image
        .as_bytes(0)?
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] != 0)
        .then_some(Formula {
            image,
            size: size(px(width), px(height)),
            baseline: px(baseline),
        })
}

fn embedded_glyphs_only(items: &[DisplayItem]) -> bool {
    let glyphs = || {
        items.iter().filter_map(|item| match item {
            DisplayItem::GlyphPath {
                font, char_code, ..
            } => Some((FontId::parse(font), *char_code)),
            _ => None,
        })
    };
    if glyphs().any(|(id, _)| {
        matches!(
            id,
            None | Some(FontId::CjkRegular | FontId::CjkFallback | FontId::EmojiFallback)
        )
    }) {
        return false;
    }
    let Ok(fonts) = load_fonts_for_items_parsed("", items) else {
        return false;
    };
    glyphs().all(|(id, code)| {
        let Some((&id, font, source)) = fonts
            .iter_with_source()
            .find(|(font, ..)| Some(**font) == id)
        else {
            return false;
        };
        let glyph = font.glyph_id(katex_ttf_glyph_char(id, code));
        glyph.0 != 0
            && get_or_compute_outline_fontvec(id, font, source, glyph)
                .is_some_and(|curves| !curves.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    #[test]
    fn formula_renders_and_rejects_unsupported_input() {
        let svg = SvgRenderer::new(Arc::new(()));
        let render = |source, display| super::render(source, display, px(16.), 0x336699, 2., &svg);
        let source = r"\frac{1}{x_2}+\sqrt{\alpha}";
        let inline = render(source, false).unwrap();
        let display = render(source, true).unwrap();
        assert!(inline.size.width > px(0.));
        assert!(inline.baseline > px(0.) && inline.baseline <= inline.size.height);
        assert!(display.size.height > inline.size.height);
        assert!(
            inline
                .image
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .contains(&[0x99, 0x66, 0x33, 0xff])
        );
        for source in [
            r"\sum_{i=0}^n i^2 \neq 0",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt\pi}{2}",
            r"\sqrt{\sqrt{1+x}}",
            r"\text{foo bar}+\beta",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        ] {
            assert!(render(source, false).is_some(), "{source}");
        }
        for source in [
            " ",
            "{}",
            r"\frac{1}",
            r"\notacommand{x}",
            r"\def\foo{x}\foo",
            r"\newcommand{\a}{\a}\a",
            r"\includegraphics{image.png}",
            r"\href{https://example.com}{x}",
            r"\phantom{x}",
            r"x\rlap{Y}",
            r"\text{外}",
            r"\rule{500em}{500em}",
            &"x".repeat(MAX_SOURCE_BYTES + 1),
            &format!("{}x{}", "{".repeat(64), "}".repeat(64)),
            &format!("{}x{}", r"\sqrt{".repeat(300), "}".repeat(300)),
            &format!("{}x", r"\sqrt".repeat(600)),
            &format!("{}x", r"\dots".repeat(300)),
            &format!("{}x{}", r"\pmb{".repeat(16), "}".repeat(16)),
        ] {
            assert!(render(source, false).is_none(), "{source}");
        }
        assert!(super::render("x", false, px(16.), 0, f32::INFINITY, &svg).is_none());
        assert!(super::render(r"\rule{40em}{40em}", false, px(16.), 0, 3., &svg).is_none());
    }
}
