use std::panic::{AssertUnwindSafe, catch_unwind};

use gpui::{DevicePixels, SvgRenderer, SvgSize, px, size};
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{Color, MathStyle as EngineStyle};

use super::{GeneratedImage, GeneratedKey, Generator, MAX_SOURCE_BYTES, MathStyle};

const MAX_SVG_BYTES: usize = 4 * 1024 * 1024;
const MAX_DRAW_ITEMS: usize = 2048;
const MAX_DEVICE_EDGE: f32 = 8192.;
const MAX_DEVICE_PIXELS: f32 = 2_097_152.;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RenderError {
    Limit,
    Invalid,
    Panic,
}

pub(super) fn run_bounded<T>(
    source: &str,
    run: impl FnOnce() -> Result<T, RenderError>,
) -> Result<T, RenderError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(RenderError::Limit);
    }
    catch_unwind(AssertUnwindSafe(run)).map_err(|_| RenderError::Panic)?
}

pub(crate) fn render(key: &GeneratedKey, svg: &SvgRenderer) -> Result<GeneratedImage, RenderError> {
    run_bounded(&key.source, || typeset(key, svg))
}

fn typeset(key: &GeneratedKey, rasterizer: &SvgRenderer) -> Result<GeneratedImage, RenderError> {
    let Generator::Math(style) = key.producer else {
        return Err(RenderError::Invalid);
    };
    let font_size = f32::from_bits(key.font) as f64;
    let scale = f32::from_bits(key.scale);
    let [r, g, b, a] = key.color.map(f32::from_bits);
    if !font_size.is_finite() || font_size <= 0. || !scale.is_finite() || scale <= 0. {
        return Err(RenderError::Invalid);
    }
    let nodes = ratex_parser::parse(&key.source).map_err(|_| RenderError::Invalid)?;
    let root = layout(
        &nodes,
        &LayoutOptions {
            style: match style {
                MathStyle::Display => EngineStyle::Display,
                MathStyle::Inline | MathStyle::InlineDouble => EngineStyle::Text,
            },
            color: Color::new(r, g, b, a),
            ..Default::default()
        },
    );
    let width = (root.width * font_size) as f32;
    let height = ((root.height + root.depth) * font_size) as f32;
    let baseline = (root.height * font_size) as f32;
    if !(width.is_finite()
        && height.is_finite()
        && width > 0.
        && height > 0.
        && (0_f32..=height).contains(&baseline))
    {
        return Err(RenderError::Invalid);
    }
    let [max_width, max_height] = key.fit.map(f32::from_bits);
    let fit = if style == MathStyle::Display {
        (max_width / width).min(max_height / height).min(1.)
    } else {
        1.
    };
    let width = width * fit;
    let height = height * fit;
    let device_width = (width * scale).ceil();
    let device_height = (height * scale).ceil();
    if !(1_f32..=MAX_DEVICE_EDGE).contains(&device_width)
        || !(1_f32..=MAX_DEVICE_EDGE).contains(&device_height)
        || device_width * device_height > MAX_DEVICE_PIXELS
    {
        return Err(RenderError::Limit);
    }
    validate_layout(&root).map_err(|_| RenderError::Limit)?;
    let list = to_display_list(&root);
    if list.items.len() > MAX_DRAW_ITEMS {
        return Err(RenderError::Limit);
    }
    let mut svg = render_to_svg_with_color_syntax(
        &list,
        &SvgOptions {
            font_size,
            padding: 0.,
            embed_glyphs: true,
            ..Default::default()
        },
        SvgColorSyntax::Rgb,
    );
    if svg.len() > MAX_SVG_BYTES {
        return Err(RenderError::Limit);
    }
    let root_end = svg.find('>').ok_or(RenderError::Invalid)?;
    let root = svg[..root_end].replace("pt\"", "px\"");
    svg.replace_range(..root_end, &root);
    let parsed = rasterizer
        .parse_svg(svg.as_bytes())
        .map_err(|_| RenderError::Invalid)?;
    let image = rasterizer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(
                DevicePixels(device_width as i32),
                DevicePixels(device_height as i32),
            )),
        )
        .map_err(|_| RenderError::Invalid)?;
    if !image
        .as_bytes(0)
        .is_some_and(|bytes| bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0))
    {
        return Err(RenderError::Invalid);
    }
    Ok(GeneratedImage {
        image,
        size: size(px(width), px(height)),
        baseline: px(baseline * fit),
    })
}
