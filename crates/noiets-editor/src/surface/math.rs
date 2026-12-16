use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, IndentAdjustment, LineFragment, LineLayout, Pixels, Point, ShapedLine,
    SvgRenderer, Window, point, px,
};
use noiets_history::Selection;
use unicode_segmentation::UnicodeSegmentation;

use super::{
    Editor, Layout, Row, SourceLine, block_font,
    formula::{self, Formula},
    preview,
};

const PAD: f32 = 2.;

pub(super) struct Renderer {
    previous: Option<Rc<Layout>>,
    pub(super) images: Rc<super::images::Decoded>,
    svg: SvgRenderer,
    editing: Option<Selection>,
    marked: Option<Range<usize>>,
    scale: f32,
}

impl Renderer {
    pub fn new(editor: &Editor, window: &Window, cx: &App) -> Self {
        Self {
            previous: editor.geometry.layout.clone(),
            images: editor.images.decoded.clone(),
            svg: cx.svg_renderer(),
            editing: (window.is_window_active() && editor.focus.is_focused(window))
                .then(|| editor.display_selection()),
            marked: editor.marked_range(),
            scale: window.scale_factor(),
        }
    }

    pub(super) fn read_only(window: &Window, cx: &App) -> Self {
        Self {
            previous: None,
            images: Default::default(),
            svg: cx.svg_renderer(),
            editing: None,
            marked: None,
            scale: window.scale_factor(),
        }
    }

    pub(super) fn reveals(&self, range: &Range<usize>) -> bool {
        self.editing
            .is_some_and(|selection| preview::reveals(true, selection, range))
            || self
                .marked
                .as_ref()
                .is_some_and(|mark| mark.start < range.end && range.start < mark.end)
    }
}

#[derive(Hash, Eq, PartialEq)]
struct Key {
    source: String,
    display: bool,
    size: u32,
    color: u32,
}

#[derive(Default)]
pub(super) struct Previews {
    ranges: Vec<(Range<usize>, bool)>,
    images: HashMap<Key, Option<Formula>>,
    scale: f32,
    bytes: usize,
}

impl Previews {
    pub fn matches(&self, renderer: &Renderer) -> bool {
        self.ranges.is_empty()
            || self.scale == renderer.scale
                && self
                    .ranges
                    .iter()
                    .all(|(range, raw)| renderer.reveals(range) == *raw)
    }

    pub fn line(
        &mut self,
        renderer: &Renderer,
        line: &SourceLine,
        text: &str,
        size: Pixels,
        color: u32,
    ) -> Vec<Equation> {
        self.scale = renderer.scale;
        let previous = renderer
            .previous
            .as_ref()
            .map(|layout| &layout.math)
            .filter(|math| math.scale == self.scale);
        let mut equations = Vec::new();
        for math in &line.math {
            let group = if math.display {
                let suffix = &text[math.range.end..];
                line.range.start..text.len() - suffix.trim_start_matches([' ', '\t']).len()
            } else {
                math.range.clone()
            };
            let raw = renderer.reveals(&group);
            self.ranges.push((group, raw));
            let font_size = if math.display { size + px(3.) } else { size };
            let key = Key {
                source: text[math.content.clone()].trim().to_owned(),
                display: math.display,
                size: f32::from(font_size).to_bits(),
                color,
            };
            let image = if let Some(image) = self.images.get(&key) {
                image.clone()
            } else {
                if self.images.len() >= 512 || self.bytes >= 32 * 1024 * 1024 {
                    continue;
                }
                let image = match previous.and_then(|p| p.images.get(&key)) {
                    Some(image) => image.clone(),
                    None if raw => continue,
                    None => formula::render(
                        &key.source,
                        math.display,
                        font_size,
                        color,
                        self.scale,
                        &renderer.svg,
                    ),
                };
                if let Some(formula) = &image {
                    self.bytes += formula.image.as_bytes(0).map_or(0, <[u8]>::len);
                }
                self.images.insert(key, image.clone());
                image
            };
            if let Some(formula) = image.filter(|_| !raw) {
                equations.push(Equation {
                    range: math.range.clone(),
                    placement: if math.display {
                        Placement::DisplayMath
                    } else {
                        Placement::Inline
                    },
                    formula,
                });
            }
        }
        equations
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum Placement {
    Inline,
    DisplayMath,
    BlockImage,
}

pub(super) struct Equation {
    pub range: Range<usize>,
    pub(super) placement: Placement,
    pub(super) formula: Formula,
}

impl Equation {
    pub(super) fn is_block(&self) -> bool {
        self.placement != Placement::Inline
    }

    fn padding(&self) -> Pixels {
        if self.placement == Placement::BlockImage {
            px(0.)
        } else {
            px(PAD)
        }
    }

    pub(super) fn width(&self) -> Pixels {
        self.formula.size.width + self.padding() * 2.
    }

    pub fn fit(&mut self, width: Pixels) {
        let ratio = ((width - self.padding() * 2.).max(px(1.)) / self.formula.size.width).min(1.);
        self.formula.size.width *= ratio;
        self.formula.size.height *= ratio;
        self.formula.baseline *= ratio;
    }

    pub fn display_row(
        mut self,
        range: Range<usize>,
        newline: bool,
        width: Pixels,
        y: Pixels,
    ) -> Row {
        self.fit(width);
        Row {
            range,
            x: if self.placement == Placement::DisplayMath {
                (width - self.width()) / 2.
            } else {
                px(0.)
            },
            y,
            height: self.formula.size.height + px(20.),
            newline,
            math: vec![self],
            ..Default::default()
        }
    }

    pub fn display_index(&self, x: Pixels) -> usize {
        if x < self.width() / 2. {
            self.range.start
        } else {
            self.range.end
        }
    }

    pub fn display_x(&self, byte: usize) -> Pixels {
        if byte <= self.range.start {
            px(0.)
        } else {
            self.width()
        }
    }

    pub fn paint(&self, row: &Row, origin: Point<Pixels>, window: &mut Window) {
        let offset = if self.is_block() {
            point(self.padding(), (row.height - self.formula.size.height) / 2.)
        } else {
            let baseline = (row.height + row.body.ascent - row.body.descent) / 2.;
            point(
                row.body.x_for_index(self.range.start - row.body_start()) + self.padding(),
                baseline - self.formula.baseline,
            )
        };
        let bounds = Bounds::new(origin + offset, self.formula.size);
        let _ = window.paint_image(
            bounds,
            bounds,
            Default::default(),
            self.formula.image.clone(),
            0,
            false,
        );
    }
}

pub(super) fn wrap(
    line: &SourceLine,
    equations: &[Equation],
    body: &ShapedLine,
    width: Pixels,
    window: &Window,
) -> Vec<usize> {
    let start = line.range.end - body.len();
    let mut fragments = Vec::new();
    let mut glyphs = body.runs.iter().flat_map(|run| &run.glyphs).peekable();
    let mut equations = equations.iter().peekable();
    let mut links = line.links.iter().peekable();
    let mut from = 0;
    for (byte, grapheme) in body.text.grapheme_indices(true) {
        if byte < from {
            continue;
        }
        let absolute = start + byte;
        if links
            .peek()
            .is_some_and(|link| (link.range.start..link.label.start).contains(&absolute))
        {
            continue;
        }
        let equation = equations.next_if(|e| e.range.start == absolute);
        let end = equation.map_or(absolute + grapheme.len(), |e| e.range.end);
        let end = links
            .next_if(|link| end == link.label.end)
            .map_or(end, |link| link.range.end);
        let len = end - start - from;
        from = end - start;
        let x = glyphs.peek().map_or(body.width(), |g| g.position.x);
        while glyphs.next_if(|g| g.index < from).is_some() {}
        let next = glyphs.peek().map_or(body.width(), |g| g.position.x);
        fragments.push(match equation {
            Some(e) => LineFragment::element(e.width(), len),
            None if grapheme == " " && len == 1 => LineFragment::text(grapheme),
            None => LineFragment::element(next - x, len),
        });
    }
    window
        .text_system()
        .line_wrapper(block_font(line.kind), body.font_size)
        .wrap_line(&fragments, width, IndentAdjustment::NoIndent)
        .map(|boundary| boundary.ix)
        .collect()
}

pub(super) fn reserve(row: &mut Row) {
    let start = row.body_start();
    let body = &mut row.body;
    let mut runs = body.runs.clone();
    let center = (body.ascent - body.descent) / 2.;
    let mut delta = px(0.);
    for equation in &row.math {
        let range = equation.range.start - start..equation.range.end - start;
        let advance = body.x_for_index(range.end) - body.x_for_index(range.start);
        let shift = equation.width() - advance;
        for run in &mut runs {
            run.glyphs.retain_mut(|glyph| {
                if glyph.index >= range.end {
                    glyph.position.x += shift;
                }
                glyph.index <= range.start || glyph.index >= range.end
            });
        }
        delta += shift;
        let top = equation.formula.baseline - center;
        let bottom = equation.formula.size.height - top;
        row.height = row.height.max((top.max(bottom) + px(2.)) * 2.);
    }
    **body = Arc::new(LineLayout {
        font_size: body.font_size,
        width: body.width() + delta,
        ascent: body.ascent,
        descent: body.descent,
        runs,
        len: body.len(),
    });
}
