pub(crate) mod blockquote;
pub(crate) mod chip;
pub(crate) mod code_block;
mod emphasis;
mod frontmatter;
pub(crate) mod heading;
pub(crate) mod highlight;
pub(crate) mod image;
pub(crate) mod inline_code;
mod link;
pub(crate) mod list;
pub(crate) mod math;
mod paragraph;
pub(crate) mod strikethrough;
pub(crate) mod syntax;
pub(crate) mod table;
pub(crate) mod tag;
pub(crate) mod task;
pub(crate) mod thematic_break;
mod wiki_link;

use gpui::{Bounds, Corners, Pixels, Point, Window, px};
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
        LinkText => link::text_preview(cx, parts),
        LinkUrl => link::url_preview(cx, parts),
        WikiLinkTarget => wiki_link::token_preview(cx, parts),
        TagName => tag::token_preview(cx, parts),
        FrontmatterDelimiter
        | FrontmatterContent
        | HeadingMarker { .. }
        | HeadingText { .. }
        | ListMarker { .. }
        | TaskMarker { .. }
        | BlockquoteMarker
        | CodeFenceDelimiter
        | CodeContent { .. }
        | HorizontalRule
        | TablePipe
        | TableDelimiterRow
        | EmphasisMarker
        | Bold
        | Italic
        | BoldItalic
        | Strikethrough
        | Highlight
        | InlineCodeMarker
        | LinkBracket
        | WikiLinkMarker
        | WikiLinkAlias
        | TagMarker
        | MathMarker
        | MathContent { .. } => {}
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DecorationGeometry {
    Rule(Bounds<Pixels>),
    Marker {
        bounds: Bounds<Pixels>,
        radius: Pixels,
        task: Option<bool>,
    },
    Quote(Bounds<Pixels>, Corners<Pixels>),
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
    let padding = theme.code_block.padding();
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
        fence_padding: input
            .code_band
            .is_some_and(|band| band.conceals_row(input.raw)),
    };
    match input.decoration {
        Bullet(_) => metrics.first_indent = list::dash_metrics(shaper).1,
        Task(..) => {
            metrics.task_reserve = task::reserve(shaper, list::dash_metrics(shaper).1);
            metrics.first_indent = metrics.task_reserve;
        }
        Ordered(column, checked) => {
            let stop = list::column_stop(column, checked.is_some(), shaper);
            metrics.task_reserve = stop.trailing_pad;
            metrics.source_column_stop = Some(stop);
        }
        Quote => metrics.indent = list::dash_metrics(shaper).1,
        Rule => metrics.row_height = Some(theme.rule.row_height),
        None => {}
    }
    if input.code_band.is_some() {
        metrics.indent = padding;
        metrics.wrap_inset = padding;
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
) -> Option<DecorationGeometry> {
    let marker = |checked, ordered| {
        let anchors = anchors?;
        Some(list::marker_geometry(
            anchors.marker_x,
            anchors.first_baseline,
            ordered,
            task_reserve,
            checked,
            shaper,
        ))
    };
    match decoration {
        BlockDecoration::Bullet(_) => marker(None, false),
        BlockDecoration::Task(_, checked) => marker(Some(checked), false),
        BlockDecoration::Ordered(_, Some(checked)) => marker(Some(checked), true),
        BlockDecoration::Quote => Some(blockquote::geometry(
            anchors?,
            list::dash_metrics(shaper).0,
            shaper,
        )),
        BlockDecoration::Rule => Some(thematic_break::geometry(shaper.theme.rule)),
        BlockDecoration::Ordered(_, None) | BlockDecoration::None => None,
    }
}

pub(crate) fn place_decoration(
    decoration: DecorationGeometry,
    top: Pixels,
    height: Pixels,
    width: Pixels,
    neighbours: (bool, bool),
) -> DecorationGeometry {
    match decoration {
        DecorationGeometry::Marker {
            bounds,
            radius,
            task,
        } => list::place_marker(bounds, radius, task, top),
        DecorationGeometry::Quote(bounds, corners) => {
            blockquote::place(bounds, corners, top, height, neighbours)
        }
        DecorationGeometry::Rule(bounds) => thematic_break::place(bounds, top, width),
    }
}

pub(crate) fn paint_decoration(
    decoration: DecorationGeometry,
    origin: Point<Pixels>,
    palette: &EditorPalette,
    theme: &EditorTheme,
    window: &mut Window,
) {
    match decoration {
        DecorationGeometry::Marker {
            mut bounds,
            radius,
            task: checked,
        } => {
            bounds.origin += origin;
            match checked {
                Some(checked) => task::paint(
                    bounds,
                    radius,
                    checked,
                    palette,
                    theme.list.checkbox_border,
                    window,
                ),
                None => list::paint(bounds, radius, palette.primary, window),
            }
        }
        DecorationGeometry::Quote(mut bounds, corners) => {
            bounds.origin += origin;
            blockquote::paint(bounds, corners, palette.muted, theme.quote, window);
        }
        DecorationGeometry::Rule(mut bounds) => {
            bounds.origin += origin;
            thematic_break::paint(bounds, palette.muted, theme.rule, window);
        }
    }
}
