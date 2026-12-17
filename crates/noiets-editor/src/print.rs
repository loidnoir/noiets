use std::{
    collections::HashMap,
    io::{self, Cursor},
    sync::Arc,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use gpui::{SvgRenderer, px};
use image::{ImageFormat, RgbaImage};
use noiets_core::ImageSource;
use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd, html};

use crate::{Editor, raster, source::has_rule_underline, surface::formula};

mod projection;

#[cfg(all(test, target_os = "macos"))]
mod tests;

pub struct PrintDocument {
    text: String,
    images: Option<ImageSource>,
}

impl Editor {
    pub fn print_document(&self) -> PrintDocument {
        PrintDocument {
            text: self.display_text().into_owned(),
            images: self.vault().image_source(),
        }
    }
}

const MAX_EMBEDDED_BYTES: usize = 32 * 1024 * 1024;

impl PrintDocument {
    pub fn html(self) -> io::Result<String> {
        self.html_with_image_limit(MAX_EMBEDDED_BYTES)
    }

    fn html_with_image_limit(self, limit: usize) -> io::Result<String> {
        let projection::Projection {
            markdown,
            equations,
        } = projection::project(&self.text);
        let mut equations = equations.iter().peekable();
        let mut renderer = None;
        let parser = Parser::new_ext(
            &markdown,
            Options::ENABLE_TABLES
                | Options::ENABLE_TASKLISTS
                | Options::ENABLE_STRIKETHROUGH
                | Options::ENABLE_WIKILINKS,
        );
        let mut events = parser.into_offset_iter();
        let mut links = Vec::new();
        let mut images = HashMap::new();
        let mut remaining = Some(limit);
        let mut result = String::from(HEAD);
        let events = std::iter::from_fn(|| {
            remaining?;
            let (event, range) = events.next()?;
            while equations
                .next_if(|equation| equation.marker.end <= range.start)
                .is_some()
            {}
            let single = |event| [Some(event), None, None];
            Some(match event {
                Event::Html(text) | Event::InlineHtml(text) => single(Event::Text(text)),
                Event::SoftBreak => single(Event::HardBreak),
                Event::Code(_)
                    if equations
                        .peek()
                        .is_some_and(|equation| equation.marker == range) =>
                {
                    let equation = equations.next().unwrap();
                    let svg = renderer.get_or_insert_with(|| SvgRenderer::new(Arc::new(())));
                    match render_equation(equation, svg) {
                        Some((url, formula)) => {
                            remaining = remaining?.checked_sub(url.len());
                            remaining?;
                            single(Event::Html(equation_html(equation, &url, &formula).into()))
                        }
                        None => single(Event::Text(equation.literal.into())),
                    }
                }
                Event::Start(Tag::Heading {
                    level: HeadingLevel::H2,
                    ..
                }) if has_rule_underline(markdown[range.clone()].trim_ascii_end()) => {
                    single(Event::Start(Tag::Paragraph))
                }
                Event::End(TagEnd::Heading(HeadingLevel::H2))
                    if has_rule_underline(markdown[range].trim_ascii_end()) =>
                {
                    [Some(Event::End(TagEnd::Paragraph)), Some(Event::Rule), None]
                }
                Event::Start(Tag::Link {
                    ref dest_url,
                    link_type,
                    ..
                }) => {
                    let allowed = !matches!(link_type, LinkType::Email | LinkType::WikiLink { .. })
                        && safe_link(dest_url);
                    links.push(allowed);
                    [allowed.then_some(event), None, None]
                }
                Event::End(TagEnd::Link) => {
                    [links.pop().unwrap_or(false).then_some(event), None, None]
                }
                Event::Start(Tag::Image {
                    dest_url,
                    title,
                    id,
                    link_type,
                }) => {
                    let path = if matches!(link_type, LinkType::WikiLink { .. }) {
                        dest_url.trim()
                    } else {
                        dest_url.as_ref()
                    };
                    let mut nested = 0;
                    let mut alt = String::new();
                    for (inner, range) in events.by_ref() {
                        match inner {
                            Event::Start(_) => nested += 1,
                            Event::End(TagEnd::Image) if nested == 0 => break,
                            Event::End(_) => nested -= 1,
                            Event::Code(_)
                                if equations
                                    .peek()
                                    .is_some_and(|equation| equation.marker == range) =>
                            {
                                alt.push_str(equations.next().unwrap().literal);
                            }
                            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) => {
                                alt.push_str(&text)
                            }
                            Event::SoftBreak | Event::HardBreak => alt.push(' '),
                            _ => (),
                        }
                    }
                    if matches!(link_type, LinkType::WikiLink { has_pothole: false }) {
                        alt.clear();
                    }
                    match images
                        .entry(path.to_owned())
                        .or_insert_with(|| image_url(self.images.as_ref()?, path))
                    {
                        Some(url) => {
                            remaining = remaining?.checked_sub(url.len());
                            remaining?;
                            [
                                Some(Event::Start(Tag::Image {
                                    dest_url: url.clone().into(),
                                    title,
                                    id,
                                    link_type,
                                })),
                                Some(Event::Text(alt.into())),
                                Some(Event::End(TagEnd::Image)),
                            ]
                        }
                        None => [
                            Some(Event::Html(
                                "<span class=\"missing-image\">Image unavailable".into(),
                            )),
                            (!alt.trim().is_empty())
                                .then(|| Event::Text(format!(": {alt}").into())),
                            Some(Event::Html("</span>".into())),
                        ],
                    }
                }
                _ => single(event),
            })
        })
        .flatten()
        .flatten();
        html::push_html(&mut result, events);
        if remaining.is_none() {
            return Err(io::Error::other(
                "print document exceeds the embedded image size limit",
            ));
        }
        result.push_str("</body>\n</html>\n");
        Ok(result)
    }
}

fn safe_link(destination: &str) -> bool {
    let Some((scheme, address)) = destination.split_once("://") else {
        return false;
    };
    let authority = address.split(['/', '?', '#']).next().unwrap_or_default();
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !authority.is_empty()
        && !authority.contains('@')
        && !destination.contains(|ch: char| ch.is_whitespace() || ch.is_control() || ch == '\\')
}

fn image_url(source: &ImageSource, path: &str) -> Option<String> {
    let bytes = source.read(path).ok()?;
    let (mut image, orientation) = raster::decode(&bytes, None, true)?;
    image.apply_orientation(orientation);
    if image.width() > 1120 || image.height() > 840 {
        image = image.thumbnail(1120, 840);
    }
    png_url(image.into_rgba8())
}

fn render_equation(
    equation: &projection::Equation<'_>,
    svg: &SvgRenderer,
) -> Option<(String, formula::Formula)> {
    let formula = formula::render(equation.tex, equation.display, px(14.67), 0x222222, 2., svg)?;
    let size = formula.image.size(0);
    let mut pixels = formula.image.as_bytes(0)?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
    Some((png_url(image)?, formula))
}

fn equation_html(
    equation: &projection::Equation<'_>,
    url: &str,
    formula: &formula::Formula,
) -> String {
    let class = if equation.display {
        "math-display"
    } else {
        "math-inline"
    };
    let alt = equation
        .tex
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let width = f32::from(formula.size.width).ceil() as u32;
    let height = f32::from(formula.size.height).ceil() as u32;
    let descent = f32::from(formula.size.height - formula.baseline);
    format!(
        r#"<img class="{class}" src="{url}" alt="{alt}" width="{width}" height="{height}" style="vertical-align:-{descent:.2}px" />"#
    )
}

fn png_url(image: RgbaImage) -> Option<String> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png.get_ref())
    ))
}

const HEAD: &str = r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer">
<meta http-equiv="X-DNS-Prefetch-Control" content="off">
<title></title>
<style>
@page { size: A4; }
:root { color-scheme: light; }
html, body { background: #fff; color: #222; }
body { margin: 0; font: 11pt/1.5 -apple-system, system-ui, sans-serif; overflow-wrap: anywhere; }
* { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
p, li { orphans: 2; widows: 2; }
h1, h2, h3, h4, h5, h6 { line-height: 1.2; margin: 1em 0 .4em; page-break-after: avoid; break-after: avoid; }
body > :first-child { margin-top: 0; }
p, ul, ol, blockquote, pre, table { margin: 0 0 .8em; }
ul, ol { padding-left: 1.75em; }
li > ul, li > ol, blockquote > :last-child { margin-bottom: 0; }
li:has(> input[type=checkbox]), li:has(> p > input[type=checkbox]) { list-style: none; }
input[type=checkbox] { margin: 0 .25em 0 0; }
blockquote { color: #444; border-left: 2pt solid #bbb; padding-left: .85em; }
code, pre { font: .92em/1.45 ui-monospace, monospace; }
pre { padding: .75em; background: #f2f2f2; white-space: pre-wrap; overflow-wrap: anywhere; }
pre code { font-size: inherit; }
a { color: #245786; }
hr { border: 0; border-top: 1pt solid #bbb; margin: 1em 0; }
table { width: 100%; border-collapse: collapse; }
thead { display: table-header-group; }
tr { page-break-inside: avoid; break-inside: avoid; }
th, td { border: .5pt solid #ccc; padding: .25em .55em; text-align: left; vertical-align: top; }
th { background: #f2f2f2; }
img { max-width: min(100%, 560px); max-height: 420px; height: auto; object-fit: contain; vertical-align: middle; page-break-inside: avoid; break-inside: avoid; }
.math-display { display: block; margin: .5em auto; }
.missing-image { color: #555; border: .5pt dashed #999; padding: .1em .3em; }
</style>
</head>
<body>
"#;
