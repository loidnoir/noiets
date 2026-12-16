pub(crate) mod blockquote;
pub(crate) mod chip;
pub(crate) mod code_block;
mod emphasis;
mod frontmatter;
pub(crate) mod generated;
pub(crate) mod heading;
pub(crate) mod highlight;
pub(crate) mod image;
pub(crate) mod inline_code;
mod link;
pub(crate) mod list;
pub(crate) mod math;
pub(crate) mod mermaid;

use generated::{GeneratedImage, GeneratedKey, GeneratedLine, GeneratedSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Generator {
    Math(math::MathStyle),
    Mermaid,
}

pub(crate) fn block_member(opening: &LineKind, next: &LineKind) -> Option<bool> {
    use LineKind::*;
    match (opening, next) {
        (FenceDelimiter { .. }, Code { .. }) | (MathDelimiter, MathBlockContent)
        | (TableRow | TableDelimiterRow, TableRow | TableDelimiterRow) => Some(false),
        (FenceDelimiter { .. }, FenceDelimiter { .. }) | (MathDelimiter, MathDelimiter) => Some(true),
        _ => None,
    }
}

pub(crate) fn generated_block(text: &str, lines: &[markdown::Line]) -> Option<GeneratedLine> {
    math::display_block(text, lines)
        .or_else(|| mermaid::source(text, lines).map(|recipe| GeneratedLine::Display { recipe, owner: 0 }))
        .or_else(|| match lines { [line] => math::inline_or_single(text, line), _ => None })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElementInk { Math }

pub(crate) fn generated_code(kind: &LineKind) -> bool {
    mermaid::is_opening(kind)
}

pub(crate) fn raw_generated_fallback(text: &str, line: &markdown::Line) -> bool {
    math::raw_fallback(text, line)
}

pub(crate) fn ink_colour(
    ink: crate::presentation::Ink,
    palette: &crate::EditorPalette,
) -> gpui::Hsla {
    use crate::presentation::Ink;
    match ink {
        Ink::Text => palette.editor_text,
        Ink::Muted => palette.muted,
        Ink::Accent => palette.primary,
        Ink::Element(ElementInk::Math) => math::colour(palette),
        Ink::Syntax(kind) => syntax::colour(kind, palette),
    }
}

pub(crate) fn generated_key(
    source: &GeneratedSource,
    theme: &crate::EditorTheme,
    palette: crate::EditorPalette,
    scale: f32,
    width: Pixels,
) -> GeneratedKey {
    match source.producer {
        Generator::Math(style) => math::key(source, style, theme, palette, scale),
        Generator::Mermaid => mermaid::key(source, theme, palette, scale, width),
    }
}

pub(crate) fn render_generated(
    key: &GeneratedKey,
    svg: &gpui::SvgRenderer,
) -> Option<GeneratedImage> {
    match key.recipe.producer {
        Generator::Math(_) => math::render::render(key, svg).ok(),
        Generator::Mermaid => mermaid::render::render(key),
    }
}

pub(crate) fn generated_display(
    line: &GeneratedLine,
    row: usize,
    width: Pixels,
    style: &crate::layout::LayoutStyle<'_>,
    mut key_for: impl FnMut(&GeneratedSource) -> GeneratedKey,
) -> Option<crate::layout::Replacement> {
    let (recipe, draws) = match line {
        GeneratedLine::Display { recipe, owner } => (recipe, *owner == row),
        GeneratedLine::Empty => return Some(math::padding()),
        GeneratedLine::Inline(_) => return None,
    };
    let image = style.images.generated(&key_for(recipe))?;
    match recipe.producer {
        Generator::Math(_) => Some(math::display(draws, image, style.theme.math)),
        Generator::Mermaid => Some(mermaid::display(draws, image, width, style.theme.mermaid, style.palette)),
    }
}

pub(crate) fn generated_inline(
    line: &GeneratedLine,
    style: &crate::layout::LayoutStyle<'_>,
    mut key_for: impl FnMut(&GeneratedSource) -> GeneratedKey,
) -> Vec<crate::shaped::InlineBox> {
    let GeneratedLine::Inline(spans) = line else {
        return Vec::new();
    };
    spans
        .iter()
        .filter_map(|span| {
            let image = style.images.generated(&key_for(&span.recipe))?;
            match span.recipe.producer {
                Generator::Math(_) => Some(math::inline(span, image, style.theme.math)),
                Generator::Mermaid => None,
            }
        })
        .collect()
}
pub(crate) mod paragraph;
pub(crate) mod strikethrough;
pub(crate) mod syntax;
pub(crate) mod table;
pub(crate) mod tag;
pub(crate) mod task;
pub(crate) mod thematic_break;
pub(crate) mod underline;
mod wiki_link;

use gpui::{App, Bounds, Corners, Pixels, Point, Window, px};
use markdown::{LineKind, TokenKind};

use crate::{
    EditorPalette, EditorTheme,
    presentation::{ColumnStop, Face, Runs, Style},
    preview::{BlockDecoration, LineCx, PreviewParts, TokenCx},
    shaped::BlockShaper,
};

pub(crate) fn line_style(kind: &LineKind) -> Style {
    match kind {
        LineKind::Heading { level, .. } => heading::line_style(*level),
        LineKind::Blockquote { .. } => blockquote::line_style(),
        LineKind::Code { .. } | LineKind::FenceDelimiter { .. } => code_block::line_style(),
        LineKind::TableRow | LineKind::TableDelimiterRow => table::line_style(),
        LineKind::FrontmatterContent | LineKind::FrontmatterDelimiter => frontmatter::line_style(),
        LineKind::Blank
        | LineKind::MathDelimiter
        | LineKind::MathBlockContent
        | LineKind::ListItem { .. }
        | LineKind::HorizontalRule
        | LineKind::Paragraph => paragraph::line_style(),
    }
}

pub(crate) fn token_style(kind: &TokenKind, style: &mut Style) {
    use TokenKind::*;
    match kind {
        Bold => emphasis::token_style(style, true, false),
        Italic => emphasis::token_style(style, false, true),
        BoldItalic => emphasis::token_style(style, true, true),
        EmphasisMarker => emphasis::marker_style(style),
        Strikethrough => strikethrough::token_style(style),
        Highlight => highlight::token_style(style),
        InlineCode | InlineCodeMarker => inline_code::token_style(style),
        LinkText | LinkUrl => link::token_style(style),
        LinkBracket => link::marker_style(style),
        WikiLinkTarget | WikiLinkAlias => wiki_link::token_style(style),
        WikiLinkMarker => wiki_link::marker_style(style),
        TagMarker | TagName => tag::token_style(style),
        CodeContent { .. } => code_block::token_style(style),
        CodeFenceDelimiter => code_block::marker_style(style),
        MathContent { .. } => math::token_style(style),
        MathMarker => math::marker_style(style),
        ListMarker { ordered } => list::token_style(style, *ordered),
        TaskMarker { checked } => task::token_style(style, *checked),
        Underline => underline::token_style(style, false),
        UnderlineItalic => underline::token_style(style, true),
        HeadingText { .. } => {}
        HeadingMarker { .. } => heading::marker_style(style),
        BlockquoteMarker => blockquote::marker_style(style),
        FrontmatterDelimiter | FrontmatterContent => frontmatter::token_style(style),
        HorizontalRule => thematic_break::token_style(style),
        TablePipe | TableDelimiterRow => table::token_style(style),
    }
}

pub(crate) fn line_overrides(kind: &LineKind, start: usize, len: usize, runs: &mut Runs) {
    match kind {
        LineKind::ListItem {
            task: Some(task),
            content_start,
            ..
        } => task::line_overrides(task, *content_start, start, len, runs),
        LineKind::ListItem { task: None, .. }
        | LineKind::Blank
        | LineKind::Heading { .. }
        | LineKind::FenceDelimiter { .. }
        | LineKind::Code { .. }
        | LineKind::MathDelimiter
        | LineKind::MathBlockContent
        | LineKind::FrontmatterDelimiter
        | LineKind::FrontmatterContent
        | LineKind::Blockquote { .. }
        | LineKind::HorizontalRule
        | LineKind::TableDelimiterRow
        | LineKind::TableRow
        | LineKind::Paragraph => {}
    }
}

pub(crate) fn line_preview(kind: &LineKind, cx: &LineCx<'_>, parts: &mut PreviewParts) {
    match kind {
        LineKind::ListItem {
            marker_range,
            ordered,
            task,
            ..
        } => list::line_preview(marker_range, *ordered, task.as_ref(), cx, parts),
        LineKind::Blockquote { marker_range, .. } => {
            blockquote::line_preview(marker_range, cx, parts)
        }
        LineKind::HorizontalRule => thematic_break::line_preview(cx.text.len(), parts),
        LineKind::FenceDelimiter { .. } => code_block::line_preview(cx.text, parts),
        LineKind::Blank
        | LineKind::Heading { .. }
        | LineKind::Code { .. }
        | LineKind::MathDelimiter
        | LineKind::MathBlockContent
        | LineKind::FrontmatterDelimiter
        | LineKind::FrontmatterContent
        | LineKind::TableDelimiterRow
        | LineKind::TableRow
        | LineKind::Paragraph => {}
    }
}

pub(crate) fn token_preview(cx: &TokenCx<'_>, parts: &mut PreviewParts) {
    use TokenKind::*;
    match cx.token().kind {
        InlineCode => inline_code::token_preview(cx, parts),
        InlineCodeMarker => inline_code::marker_preview(cx, parts),
        LinkBracket => link::marker_preview(cx, parts),
        LinkText => link::text_preview(cx, parts),
        LinkUrl => link::url_preview(cx, parts),
        WikiLinkMarker => wiki_link::marker_preview(cx, parts),
        WikiLinkTarget => wiki_link::token_preview(cx, parts),
        HeadingMarker { .. } => heading::marker_preview(cx, parts),
        EmphasisMarker => emphasis::marker_preview(cx, parts),
        MathMarker => math::marker_preview(cx, parts),
        TagName => tag::token_preview(cx, parts),
        FrontmatterDelimiter
        | FrontmatterContent
        | HeadingText { .. }
        | ListMarker { .. }
        | TaskMarker { .. }
        | BlockquoteMarker
        | CodeFenceDelimiter
        | CodeContent { .. }
        | HorizontalRule
        | TablePipe
        | TableDelimiterRow
        | Bold
        | Italic
        | BoldItalic
        | Underline
        | UnderlineItalic
        | Strikethrough
        | Highlight
        | WikiLinkAlias
        | TagMarker
        | MathContent { .. } => {}
    }
}

pub(crate) enum DecorationGeometry<G = Box<task::DoneGlyph>> {
    Rule(Bounds<Pixels>),
    Marker {
        bounds: Bounds<Pixels>,
        radius: Pixels,
        task: Option<bool>,
    },
    Quote(Bounds<Pixels>, Corners<Pixels>),
    DoneGlyph {
        center: Point<Pixels>,
        glyph: G,
    },
}

pub(crate) struct MetricsInput {
    pub face: Face,
    pub code_band: Option<code_block::CodeBand>,
    pub decoration: BlockDecoration,
    pub raw: bool,
}

pub(crate) struct BlockMetrics {
    pub before: Pixels,
    pub after: Pixels,
    pub indent: Pixels,
    pub first_indent: Pixels,
    pub wrap_inset: Pixels,
    pub source_column_stop: Option<ColumnStop>,
    pub task_reserve: Pixels,
    pub fence_padding: bool,
    pub row_height: Option<Pixels>,
}

pub(crate) fn block_metrics(input: &MetricsInput, shaper: &BlockShaper<'_>) -> BlockMetrics {
    use BlockDecoration::*;
    let theme = shaper.theme;
    let (before, after) = match input.face {
        Face::Heading(level) => heading::spacing(theme, level),
        _ if let Some(band) = input.code_band => band.spacing(theme.code_block),
        _ => paragraph::spacing(theme),
    };
    let mut metrics = BlockMetrics {
        before,
        after,
        indent: px(0.),
        first_indent: px(0.),
        wrap_inset: px(0.),
        task_reserve: px(0.),
        row_height: Option::None,
        source_column_stop: Option::None,
        fence_padding: false,
    };
    match input.decoration {
        Bullet(_) => list::bullet_metrics(&mut metrics, shaper),
        Task(..) => task::block_metrics(&mut metrics, shaper),
        Ordered(column, checked) => {
            list::ordered_metrics(&mut metrics, column, checked.is_some(), shaper)
        }
        Quote => blockquote::block_metrics(&mut metrics, shaper),
        Rule => thematic_break::block_metrics(&mut metrics, theme.rule),
        None => {}
    }
    if let Some(band) = input.code_band {
        band.block_metrics(&mut metrics, theme.code_block, input.raw);
    }
    metrics
}

#[derive(Clone, Copy)]
pub(crate) struct RowAnchors {
    pub first_baseline: Pixels,
    pub marker_x: Pixels,
    pub row_count: usize,
    pub row_height: Pixels,
}

pub(crate) fn marker_anchor(decoration: BlockDecoration) -> Option<usize> {
    match decoration {
        BlockDecoration::Bullet(at)
        | BlockDecoration::Task(at, _)
        | BlockDecoration::Ordered(at, Some(_)) => Some(at),
        BlockDecoration::Ordered(_, None)
        | BlockDecoration::Quote
        | BlockDecoration::Rule
        | BlockDecoration::None => None,
    }
}

pub(crate) fn decoration_geometry(
    decoration: BlockDecoration,
    anchors: Option<RowAnchors>,
    shaper: &BlockShaper<'_>,
    task_reserve: Pixels,
    base: Face,
) -> Option<DecorationGeometry> {
    let marker = |checked, ordered| {
        let anchors = anchors?;
        let (mut bounds, mut radius) = list::marker_geometry(
            anchors.marker_x,
            anchors.first_baseline,
            ordered,
            task_reserve,
            shaper,
        );
        if checked == Some(true) {
            let start =
                (anchors.marker_x - if ordered { task_reserve } else { px(0.) }).max(px(0.));
            let end = start + list::dash_metrics(shaper).1.max(px(0.));
            if let Some(glyph) =
                task::DoneGlyph::shape(shaper, crate::shaped::role(shaper.theme, base))
                && let Some(center) = glyph.center_in(bounds.center(), start..end)
            {
                return Some(DecorationGeometry::DoneGlyph {
                    center,
                    glyph: Box::new(glyph),
                });
            }
            radius = radius.min((end - start) / 2.).max(px(0.));
            bounds.origin.x = (bounds.center().x - radius).clamp(start, end - radius * 2.);
            bounds.size = gpui::size(radius * 2., radius * 2.);
        }
        Some(DecorationGeometry::Marker {
            bounds,
            radius,
            task: checked,
        })
    };
    match decoration {
        BlockDecoration::Bullet(_) => marker(None, false),
        BlockDecoration::Task(_, checked) => marker(Some(checked), false),
        BlockDecoration::Ordered(_, Some(checked)) => marker(Some(checked), true),
        BlockDecoration::Quote => Some(blockquote::geometry(anchors?, shaper)),
        BlockDecoration::Rule => Some(thematic_break::geometry(shaper.theme.rule)),
        BlockDecoration::Ordered(_, None) | BlockDecoration::None => None,
    }
}

pub(crate) fn place_decoration(
    decoration: &DecorationGeometry,
    top: Pixels,
    height: Pixels,
    width: Pixels,
    neighbours: (bool, bool),
) -> DecorationGeometry<&task::DoneGlyph> {
    match decoration {
        DecorationGeometry::Marker {
            bounds,
            radius,
            task,
        } => {
            let mut bounds = *bounds;
            bounds.origin.y += top;
            DecorationGeometry::Marker {
                bounds,
                radius: *radius,
                task: *task,
            }
        }
        DecorationGeometry::Quote(bounds, corners) => {
            blockquote::place(*bounds, *corners, top, height, neighbours)
        }
        DecorationGeometry::Rule(bounds) => thematic_break::place(*bounds, top, width),
        DecorationGeometry::DoneGlyph { center, glyph } => DecorationGeometry::DoneGlyph {
            center: gpui::point(center.x, center.y + top),
            glyph,
        },
    }
}

pub(crate) fn paint_decoration(
    decoration: DecorationGeometry<&task::DoneGlyph>,
    origin: Point<Pixels>,
    palette: &EditorPalette,
    theme: &EditorTheme,
    window: &mut Window,
    cx: &mut App,
) {
    match decoration {
        DecorationGeometry::DoneGlyph { center, glyph } => glyph.paint(center + origin, window, cx),
        DecorationGeometry::Marker {
            mut bounds,
            radius,
            task: checked,
        } => {
            bounds.origin += origin;
            match checked {
                Some(checked) => task::paint(bounds, radius, checked, palette, theme.list, window),
                None => list::paint(bounds, radius, palette, window),
            }
        }
        DecorationGeometry::Quote(mut bounds, corners) => {
            bounds.origin += origin;
            blockquote::paint(bounds, corners, palette, theme.quote, window);
        }
        DecorationGeometry::Rule(mut bounds) => {
            bounds.origin += origin;
            thematic_break::paint(bounds, palette, theme.rule, window);
        }
    }
}
