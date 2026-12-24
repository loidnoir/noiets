use std::{ops::Range, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, DecorationRun, LineLayout, Pixels, Point, ShapedLine, SharedString, Size,
    StrikethroughStyle, TextAlign, TextRun, Window, fill, font, point, px, rgb, size,
};
use noiets_history::Selection;

use super::{Metrics, PROSE, Palette, Row, SourceLine};
use crate::source::{InlineCode, InlineStrike};

pub(super) const QUOTE_RAIL_WIDTH: f32 = 3.;

const BULLET_INDENT: Pixels = px(16.);

pub(super) fn reserve_list_slot(
    prefix: &mut ShapedLine,
    line: &SourceLine,
    runs: &[TextRun],
    window: &Window,
) -> Option<Pixels> {
    if let Some(task) = line.task.as_ref().and_then(|task| task.marker.as_ref()) {
        let raw = prefix.text.get(task.clone())?;
        let first = raw.as_bytes()[0];
        let checked = task.end - 2;
        let check = prefix.text.as_bytes()[checked];
        if matches!(first, b'-' | b'+' | b'*') && (first != b'-' || check != b'x') {
            let mut canonical = prefix.text.to_string();
            canonical.replace_range(task.start..task.start + 1, "-");
            canonical.replace_range(checked..checked + 1, "x");
            let canonical =
                window
                    .text_system()
                    .shape_line(canonical.into(), prefix.font_size, runs, None);
            let bracket = task.end - 3;
            let marker_dx = canonical.x_for_index(bracket) - prefix.x_for_index(bracket);
            if marker_dx != px(0.) {
                shift_glyphs(prefix, bracket, marker_dx);
            }
            let slot_dx = canonical.x_for_index(task.end) - prefix.x_for_index(task.end);
            if slot_dx != px(0.) {
                shift_glyphs(prefix, task.end, slot_dx);
            }
            let label_dx = canonical.width() - prefix.width();
            if label_dx != px(0.) {
                shift_glyphs(prefix, prefix.len(), label_dx);
            }
        }
        return None;
    }
    Some(prefix.x_for_index(line.bullet()?.start) + BULLET_INDENT)
}

fn shift_glyphs(line: &mut ShapedLine, start: usize, dx: Pixels) {
    let mut runs = line.runs.clone();
    for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
        if glyph.index >= start {
            glyph.position.x += dx;
        }
    }
    **line = Arc::new(LineLayout {
        font_size: line.font_size,
        width: line.width() + dx,
        ascent: line.ascent,
        descent: line.descent,
        runs,
        len: line.len(),
    });
}

pub(super) fn reveals(focused: bool, selection: Selection, group: &Range<usize>) -> bool {
    let start = selection.anchor.min(selection.head);
    let end = selection.anchor.max(selection.head);
    focused
        && if start == end {
            group.start <= start && start <= group.end
        } else {
            group.start < group.end && start < group.end && group.start < end
        }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    List,
    Quote,
    Code,
    Rule,
    Table,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    Hide(Group),
    Language,
    Strike(InlineStrike),
}

impl Effect {
    fn group(self) -> Option<Group> {
        match self {
            Self::Hide(group) => Some(group),
            Self::Language => Some(Group::Code),
            Self::Strike(_) => None,
        }
    }
}

const GROUP_COUNT: usize = Group::Table as usize + 1;
type Groups = [Option<Range<usize>>; GROUP_COUNT];

#[derive(Default)]
pub(super) struct LinePreview {
    groups: Rc<Groups>,
    inline_code: Vec<InlineCode>,
    effects: Vec<(Range<usize>, Effect)>,
    task_strike_start: Option<usize>,
    marker: Option<(Marker, Range<usize>)>,
    task_space: Option<usize>,
    label_fence: Option<usize>,
    quote_x: Option<Pixels>,
    rule_start: Option<usize>,
}

impl LinePreview {
    pub(super) fn new(
        line: &SourceLine,
        task_space: Option<usize>,
        quote_x: Option<Pixels>,
    ) -> Option<Self> {
        let task = line.task.as_ref();
        let quote = line.quote.as_ref();
        let code = line.code.as_ref();
        let bullet = line.bullet();
        let rule = line.rule.as_ref();
        if task.is_none()
            && quote.is_none()
            && code.is_none()
            && bullet.is_none()
            && rule.is_none()
            && line.strikes.is_empty()
            && line.inline_code.is_empty()
        {
            return None;
        }
        let mut effects = Vec::new();
        let marker = task
            .and_then(|task| {
                let kind = if task.done {
                    Marker::Done
                } else {
                    Marker::Open
                };
                Some((kind, task.marker.clone()?))
            })
            .or_else(|| Some((Marker::Bullet, bullet?.clone())));
        if let Some((_, range)) = &marker {
            effects.push((range.clone(), Effect::Hide(Group::List)));
        }
        if let Some(quote) = quote {
            effects.extend(
                quote
                    .markers
                    .iter()
                    .cloned()
                    .map(|range| (range, Effect::Hide(Group::Quote))),
            );
        }
        if let Some(fence) = code.and_then(|code| code.fence.clone()) {
            effects.push((fence.end..line.range.len(), Effect::Language));
            effects.push((fence, Effect::Hide(Group::Code)));
        }
        if let Some(rule) = rule {
            effects.push((rule.clone(), Effect::Hide(Group::Rule)));
        }
        effects.extend(
            line.strikes
                .iter()
                .map(|(range, kind)| (range.clone(), Effect::Strike(*kind))),
        );
        effects.retain(|(range, _)| !range.is_empty());
        effects.sort_unstable_by_key(|(range, _)| range.start);
        Some(Self {
            groups: Rc::new([
                task.map(|task| task.group.clone())
                    .or_else(|| bullet.map(|_| line.range.clone())),
                quote.map(|quote| quote.group.clone()),
                code.map(|code| code.group.clone()),
                rule.map(|_| line.range.clone()),
                None,
            ]),
            effects,
            inline_code: line.inline_code.clone(),
            task_strike_start: task.filter(|task| task.done).map(|_| line.prefix),
            marker,
            task_space,
            label_fence: code
                .and_then(|code| code.fence.as_ref())
                .filter(|fence| fence.end < line.range.len())
                .map(|fence| line.range.start + fence.start),
            quote_x,
            rule_start: rule.map(|rule| line.range.start + rule.start),
        })
    }

    pub(super) fn table(line: &SourceLine, table: &crate::table::Table, index: usize) -> Self {
        let mut groups = Groups::default();
        groups[Group::Table as usize] =
            Some(table.rows[0].range.start..table.rows.last().unwrap().range.end);
        let hide = Effect::Hide(Group::Table);
        let effects = if index == 1 {
            vec![(0..line.range.len(), hide)]
        } else {
            let mut effects: Vec<_> = table.rows[index]
                .pipes
                .iter()
                .map(|pipe| {
                    let start = pipe - line.range.start;
                    (start..start + 1, hide)
                })
                .collect();
            let pipes = &table.rows[index].pipes;
            for (range, kind) in &line.strikes {
                let start = range.start + line.range.start;
                let end = range.end + line.range.start;
                let next = pipes.partition_point(|&pipe| pipe < start);
                if pipes.get(next).is_none_or(|&pipe| pipe >= end) {
                    effects.push((range.clone(), Effect::Strike(*kind)));
                }
            }
            effects.sort_unstable_by_key(|(range, _)| range.start);
            effects
        };
        let cells = &table.rows[index].cells;
        let inline_code = line
            .inline_code
            .iter()
            .filter(|code| {
                let i = cells.partition_point(|cell| cell.end <= code.range.start);
                index != 1
                    && cells.get(i).is_some_and(|cell| {
                        cell.start <= code.range.start && code.range.end <= cell.end
                    })
            })
            .cloned()
            .collect();
        Self {
            groups: Rc::new(groups),
            inline_code,
            effects,
            ..Self::default()
        }
    }

    pub(super) fn cache_symbol(&self, symbols: &mut Symbols, colors: Palette, window: &Window) {
        if let Some((kind, _)) = self.marker.as_ref() {
            symbols.0[*kind as usize].get_or_insert_with(|| Symbol::new(*kind, colors, window));
        }
    }

    pub(super) fn row(
        &self,
        row: &Row,
        line_start: usize,
        prefix: &[TextRun],
        body: &[TextRun],
        colors: Palette,
        symbols: &Symbols,
    ) -> RowPreview {
        let marker = self.marker.as_ref().and_then(|(kind, range)| {
            let start = line_start + range.start;
            let end = line_start + range.end;
            if start < row.range.start || end > row.range.end {
                return None;
            }
            let left = row.x_at(start);
            let available = if *kind == Marker::Bullet {
                (end <= row.body_start()).then_some(BULLET_INDENT)?
            } else {
                row.x_at(end) - left
            };
            let width = symbols.0[*kind as usize].as_ref()?.ink_size.width;
            (available >= width + px(4.) && width > px(0.)).then_some((
                *kind,
                left + width / 2.,
                (*kind != Marker::Bullet).then(|| end - 2),
            ))
        });
        let body_start = row.body_start();
        let first = self
            .inline_code
            .partition_point(|code| code.range.end <= body_start);
        let last = self
            .inline_code
            .partition_point(|code| code.range.start < row.range.end);
        RowPreview {
            groups: self.groups.clone(),
            inline_code: self.inline_code[first..last].into(),
            prefix: self.decorations(row.range.start - line_start, prefix, colors),
            body: self.decorations(body_start - line_start, body, colors),
            marker,
            fade_from: self
                .label_fence
                .filter(|start| *start < row.range.end)
                .map(|start| start.saturating_sub(body_start)),
            quote_x: self.quote_x,
            rule_start: self.rule_start.filter(|start| row.range.contains(start)),
        }
    }

    fn decorations(&self, mut start: usize, runs: &[TextRun], colors: Palette) -> Vec<PaintRun> {
        let end = start + runs.iter().map(|run| run.len).sum::<usize>();
        let first = self
            .effects
            .partition_point(|(range, _)| range.end <= start);
        let effects = &self.effects[first..];
        if runs.is_empty()
            || (self.inline_code.is_empty()
                && self.task_strike_start.is_none_or(|strike| strike >= end)
                && effects.first().is_none_or(|(range, _)| range.start >= end)
                && !(cfg!(target_os = "macos")
                    && runs.len() > 1
                    && self.groups[Group::Code as usize].is_some()))
        {
            return Vec::new();
        }
        let mut effects = effects.iter().peekable();
        let mut paint = Vec::new();
        for run in runs {
            let end = start + run.len;
            while start < end {
                while effects.peek().is_some_and(|(range, _)| range.end <= start) {
                    effects.next();
                }
                let (boundary, effect) = match effects.peek() {
                    Some((range, effect)) if range.contains(&start) => (range.end, Some(*effect)),
                    Some((range, _)) => (range.start, None),
                    None => (end, None),
                };
                let mut stop = end.min(boundary);
                let task_strike = self.task_strike_start.is_some_and(|strike| {
                    if start < strike {
                        stop = stop.min(strike);
                        false
                    } else {
                        true
                    }
                });
                let inline_strike = effect == Some(Effect::Strike(InlineStrike::Text));
                let strike = task_strike || inline_strike;
                let color = if task_strike
                    || matches!(
                        effect,
                        Some(Effect::Strike(InlineStrike::Marker) | Effect::Hide(Group::Table))
                    ) {
                    rgb(colors.marker).into()
                } else {
                    run.color
                };
                let hide_glyph = self.task_space.is_some_and(|space| {
                    if start <= space {
                        stop = stop.min(if start == space { space + 1 } else { space });
                    }
                    start == space
                });
                let raw = DecorationRun {
                    len: (stop - start) as u32,
                    color: if hide_glyph { color.opacity(0.) } else { color },
                    background_color: run.background_color,
                    underline: run.underline,
                    strikethrough: if strike {
                        Some(StrikethroughStyle {
                            color: Some(color),
                            thickness: px(1.),
                        })
                    } else {
                        run.strikethrough
                    },
                };
                let effect = effect.and_then(|effect| {
                    let preview = match effect {
                        Effect::Hide(_) => DecorationRun {
                            color: raw.color.opacity(0.),
                            underline: None,
                            strikethrough: None,
                            ..raw.clone()
                        },
                        Effect::Language if !strike => DecorationRun {
                            color: rgb(colors.muted).into(),
                            ..raw.clone()
                        },
                        Effect::Language => raw.clone(),
                        Effect::Strike(_) => return None,
                    };
                    Some((effect, preview))
                });
                paint.push(PaintRun {
                    raw,
                    effect,
                    inline_strike,
                });
                start = stop;
            }
        }
        paint
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Marker {
    Open,
    Done,
    Bullet,
}

#[derive(Default)]
pub(super) struct Symbols([Option<Symbol>; 3]);

struct Symbol {
    line: ShapedLine,
    ink_size: Size<Pixels>,
    ink_center_offset: Point<Pixels>,
}

impl Symbol {
    fn new(kind: Marker, colors: Palette, window: &Window) -> Self {
        let character = match kind {
            Marker::Open => '◯',
            Marker::Done => '✓',
            Marker::Bullet => '⬤',
        };
        let text = SharedString::from(character.to_string());
        let text_system = window.text_system();
        let run = TextRun {
            len: text.len(),
            font: font(PROSE),
            color: rgb(colors.muted).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shape =
            |size| text_system.shape_line(text.clone(), size, std::slice::from_ref(&run), None);
        let bounds = |line: &ShapedLine| {
            let run = line.runs.first()?;
            let glyph = run.glyphs.first()?;
            let ink = text_system
                .typographic_bounds(run.font_id, line.font_size, character)
                .ok()?;
            (!ink.is_empty()).then_some((ink, glyph.position))
        };
        let mut line = shape(px(Metrics::FONT));
        if let Some((ink, _)) = bounds(&line) {
            let extent = ink.size.width.max(ink.size.height);
            let scale = if kind == Marker::Bullet { 2. / 3. } else { 1. };
            line = shape(line.font_size * (px(11.) * scale / extent));
        }
        let (ink_size, ink_center_offset) = bounds(&line).map_or_else(
            || (Size::default(), Point::default()),
            |(ink, glyph_position)| {
                let center = ink.center();
                let baseline = (line.ascent - line.descent) / 2.;
                (
                    ink.size,
                    glyph_position + point(center.x, baseline - center.y),
                )
            },
        );
        Self {
            line,
            ink_size,
            ink_center_offset,
        }
    }
}

struct PaintRun {
    raw: DecorationRun,
    effect: Option<(Effect, DecorationRun)>,
    inline_strike: bool,
}

impl PaintRun {
    fn decoration(&self, inactive: [bool; GROUP_COUNT], opacity: f32) -> DecorationRun {
        let Some((effect, preview)) = self
            .effect
            .as_ref()
            .filter(|(effect, _)| effect.group().is_some_and(|group| inactive[group as usize]))
        else {
            return self.raw.clone();
        };
        let mut run = preview.clone();
        if *effect == Effect::Language {
            run.color = run.color.opacity(opacity);
            if let Some(strike) = &mut run.strikethrough {
                strike.color = strike.color.map(|c| c.opacity(opacity));
            }
            if let Some(underline) = &mut run.underline {
                underline.color = underline.color.map(|c| c.opacity(opacity));
            }
        }
        run
    }
}

fn visual_decoration_layout(
    line: &LineLayout,
    decorations: &[DecorationRun],
) -> Option<(LineLayout, Vec<DecorationRun>)> {
    let glyphs = line.runs.iter().flat_map(|run| &run.glyphs);
    if decorations.len() <= 1
        || glyphs.clone().is_sorted_by_key(|glyph| glyph.index)
        || !glyphs.is_sorted_by(|left, right| left.position.x <= right.position.x)
    {
        return None;
    }

    let ends = decorations
        .iter()
        .scan(0, |end, run| {
            *end += run.len as usize;
            Some(*end)
        })
        .collect::<Vec<_>>();
    let mut runs = line.runs.clone();
    let mut visual: Vec<DecorationRun> = Vec::new();
    let mut previous = None;
    let mut len = 0;
    for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
        let index = ends.partition_point(|&end| end <= glyph.index);
        if let Some(run) = visual.last_mut().filter(|_| previous == Some(index)) {
            run.len += 1;
        } else {
            visual.push(DecorationRun {
                len: 1,
                ..decorations.get(index)?.clone()
            });
            previous = Some(index);
        }
        glyph.index = len;
        len += 1;
    }
    Some((
        LineLayout {
            font_size: line.font_size,
            width: line.width,
            ascent: line.ascent,
            descent: line.descent,
            runs,
            len,
        },
        visual,
    ))
}

pub(super) struct RowPreview {
    groups: Rc<Groups>,
    inline_code: Box<[InlineCode]>,
    prefix: Vec<PaintRun>,
    body: Vec<PaintRun>,
    marker: Option<(Marker, Pixels, Option<usize>)>,
    fade_from: Option<usize>,
    quote_x: Option<Pixels>,
    rule_start: Option<usize>,
}

impl RowPreview {
    pub(super) fn code_group(&self) -> Option<&Range<usize>> {
        self.groups[Group::Code as usize].as_ref()
    }

    pub(super) fn list_group(&self) -> Option<&Range<usize>> {
        self.groups[Group::List as usize].as_ref()
    }

    pub(super) fn has_list_icon(&self) -> bool {
        self.marker.is_some()
    }

    pub(super) fn has_task_icon(&self) -> bool {
        self.marker.is_some_and(|(_, _, task)| task.is_some())
    }

    pub(super) fn symbol_bounds(
        &self,
        row: &Row,
        symbols: &Symbols,
        window: &Window,
    ) -> Option<Bounds<Pixels>> {
        let (symbol, origin, _) = self.symbol(row, Point::default(), symbols, window)?;
        let center = origin + point(px(0.), row.height / 2.);
        let half = point(symbol.ink_size.width / 2., symbol.ink_size.height / 2.);
        Some(Bounds::from_corners(center - half, center + half))
    }

    fn symbol<'s>(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        symbols: &'s Symbols,
        window: &Window,
    ) -> Option<(&'s Symbol, Point<Pixels>, Option<usize>)> {
        let (kind, x, byte) = self.marker?;
        let symbol = symbols.0[kind as usize].as_ref()?;
        let label = &row.body;
        let y = label
            .runs
            .iter()
            .find(|run| run.glyphs.iter().any(|g| !g.is_emoji))
            .map_or(px(0.), |run| {
                let x_height = window.text_system().x_height(run.font_id, label.font_size);
                (label.ascent - label.descent - x_height) / 2.
            });
        Some((symbol, origin + point(x, y), byte))
    }

    pub(super) fn quote_right(&self) -> Option<Pixels> {
        self.quote_x.map(|x| x + px(QUOTE_RAIL_WIDTH))
    }

    pub(super) fn quote_group(&self) -> Option<&Range<usize>> {
        self.groups[Group::Quote as usize].as_ref()
    }

    pub(super) fn shares_quote(&self, previous: &Self) -> bool {
        self.quote_group().is_some() && self.quote_group() == previous.quote_group()
    }
}

pub(super) struct Paint<'a> {
    preview: Option<&'a RowPreview>,
    editing: Option<Selection>,
    inactive: [bool; GROUP_COUNT],
    shift: Option<super::code_slide::Shift>,
    quote_dx: Pixels,
    label_opacity: f32,
    table_opacity: f32,
}

impl<'a> Paint<'a> {
    pub(super) fn new(
        preview: Option<&'a RowPreview>,
        focused: bool,
        selection: Selection,
    ) -> Self {
        let inactive = preview.map_or([false; GROUP_COUNT], |preview| {
            let mut inactive = preview.groups.each_ref().map(|group| {
                group
                    .as_ref()
                    .is_some_and(|group| !reveals(focused, selection, group))
            });
            inactive[Group::List as usize] &= preview.marker.is_some();
            inactive
        });
        Self {
            preview,
            editing: focused.then_some(selection),
            inactive,
            shift: None,
            quote_dx: px(0.),
            label_opacity: 1.,
            table_opacity: 1.,
        }
    }

    pub(super) fn with_motion(
        mut self,
        shift: Option<super::code_slide::Shift>,
        frame: &super::code_slide::Frame,
        quote_dx: Pixels,
    ) -> Self {
        self.shift = shift;
        self.quote_dx = quote_dx;
        if self.preview.is_some_and(RowPreview::has_task_icon)
            && shift.is_some_and(super::code_slide::Shift::needs_marker_space)
        {
            self.inactive[Group::List as usize] = true;
        }
        if let Some(preview) = self.preview
            && preview.fade_from.is_some()
            && let Some(group) = preview.code_group()
        {
            self.label_opacity = 1. - frame.progress(group).unwrap_or(0.);
        }
        self
    }

    fn inline_code(&self) -> impl Iterator<Item = &InlineCode> {
        self.preview
            .into_iter()
            .flat_map(|preview| &preview.inline_code)
            .filter(|code| {
                !self
                    .editing
                    .is_some_and(|selection| reveals(true, selection, &code.range))
            })
    }

    pub(super) fn paint_inline_code(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        colors: Palette,
        window: &mut Window,
    ) {
        let mut spans = self.inline_code().peekable();
        if spans.peek().is_none() {
            return;
        }
        let glyphs = row.body.runs.iter().flat_map(|run| &run.glyphs);
        let reordered = !glyphs.clone().is_sorted_by_key(|glyph| glyph.index);
        let background = rgb(colors.table_bg);
        for code in spans {
            let start = (code.range.start + code.ticks).max(row.body_start());
            let end = (code.range.end - code.ticks).min(row.range.end);
            if start >= end {
                continue;
            }
            let x = |byte| row.x_at_with_shift(byte, self.shift) + self.quote_dx;
            let (left, right) = if reordered {
                let mut left = row.body.width();
                let mut right = px(0.);
                let mut visual = glyphs.clone().peekable();
                while let Some(glyph) = visual.next() {
                    if code.range.contains(&(row.body_start() + glyph.index)) {
                        left = left.min(glyph.position.x);
                        right = right.max(
                            visual
                                .peek()
                                .map_or(row.body.width(), |next| next.position.x),
                        );
                    }
                }
                let dx =
                    row.x + self.quote_dx + self.shift.map_or(px(0.), |s| s.offset_at(row, start));
                (left + dx, right + dx)
            } else {
                (
                    (x(start) - px(5.)).max(x(code.range.start.max(row.body_start()))),
                    (x(end) + px(5.)).min(x(code.range.end.min(row.range.end))),
                )
            };
            if right <= left {
                continue;
            }
            let height = (row.body.font_size + px(5.)).min(row.height - px(2.));
            let bounds = Bounds::new(
                origin + point(left, (row.height - height) / 2.),
                size(right - left, height),
            );
            window
                .paint_quad(fill(bounds, background).corner_radii(px(6.).min((right - left) / 2.)));
        }
    }

    pub(super) fn background(
        &self,
        origin: Point<Pixels>,
        width: Pixels,
        row: &Row,
        quote_gap: Pixels,
        colors: Palette,
        window: &mut Window,
    ) {
        let Some(preview) = self.preview else { return };
        let corners = |group: Group, radius: f32| {
            let range = preview.groups[group as usize].as_ref();
            let top = if range.is_some_and(|r| row.range.start == r.start) {
                px(radius)
            } else {
                px(0.)
            };
            let bottom = if range.is_some_and(|r| row.range.end == r.end) {
                px(radius)
            } else {
                px(0.)
            };
            gpui::Corners {
                top_left: top,
                top_right: top,
                bottom_left: bottom,
                bottom_right: bottom,
            }
        };
        let rail_radius = QUOTE_RAIL_WIDTH / 2.;
        if let (Some(tint), Some(x)) = (colors.glass_overlay, preview.quote_x)
            && self.inactive[Group::Quote as usize]
            && width > x
        {
            let bounds = Bounds::new(
                origin + point(x, -quote_gap),
                size(width - x, row.height + quote_gap),
            );
            window.paint_quad(fill(bounds, tint).corner_radii(corners(Group::Quote, rail_radius)));
        }
        if preview.code_group().is_some() {
            let bounds = Bounds::new(
                origin - point(px(3.), px(0.)),
                size(width + px(6.), row.height),
            );
            window.paint_quad(
                fill(bounds, rgb(colors.table_bg)).corner_radii(corners(Group::Code, 6.)),
            );
        }
        self.paint_inline_code(row, origin, colors, window);
        if let Some(bounds) = self.quote_bounds(row, origin, quote_gap) {
            window.paint_quad(
                fill(bounds, rgb(colors.marker)).corner_radii(corners(Group::Quote, rail_radius)),
            );
        }
    }

    pub(super) fn rule_bounds(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        width: Pixels,
    ) -> Option<Bounds<Pixels>> {
        let start = self.preview?.rule_start?;
        if !self.inactive[Group::Rule as usize] || width <= px(0.) {
            return None;
        }
        let min_length = px(8.);
        let x = (row.x_at_with_shift(start, self.shift)
            + row.quote_offset_at(start, self.quote_dx))
        .clamp(px(0.), (width - min_length).max(px(0.)));
        let thickness = px(1.);
        Some(Bounds::new(
            origin + point(x, (row.height - thickness) / 2.),
            size(width - x, thickness),
        ))
    }

    fn quote_bounds(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        gap: Pixels,
    ) -> Option<Bounds<Pixels>> {
        let x = self
            .preview?
            .quote_x
            .filter(|_| self.inactive[Group::Quote as usize])?;
        if row.quote_shift.is_some() && row.body.len() != 0 {
            let ink_start = row.x
                + self.quote_dx
                + self
                    .shift
                    .map_or(px(0.), |shift| shift.offset().min(px(0.)));
            if ink_start < x + px(QUOTE_RAIL_WIDTH + 1.) {
                return None;
            }
        }
        Some(Bounds::new(
            origin + point(x, -gap),
            size(px(QUOTE_RAIL_WIDTH), row.height + gap),
        ))
    }

    pub(super) fn with_grid_progress(mut self, progress: f32) -> Self {
        self.inactive[Group::Table as usize] = progress == 1.;
        self.table_opacity = 1. - progress;
        self
    }

    pub(super) fn shows_raw_list_marker(&self) -> bool {
        !self.inactive[Group::List as usize]
    }

    fn list_symbol<'s>(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        symbols: &'s Symbols,
        window: &Window,
    ) -> Option<(&'s Symbol, Point<Pixels>, Option<usize>)> {
        self.inactive[Group::List as usize].then_some(())?;
        self.preview?.symbol(row, origin, symbols, window)
    }

    pub(super) fn task_hit(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        position: Point<Pixels>,
        symbols: &Symbols,
        window: &Window,
    ) -> Option<usize> {
        let (symbol, origin, task) = self.list_symbol(row, origin, symbols, window)?;
        let byte = task?;
        let center = origin + point(px(0.), row.height / 2.);
        let half = point(
            symbol.ink_size.width / 2. + px(1.),
            symbol.ink_size.height / 2. + px(1.),
        );
        Bounds::from_corners(center - half, center + half)
            .contains(&position)
            .then_some(byte)
    }

    pub(super) fn text(
        &self,
        row: &Row,
        origin: Point<Pixels>,
        symbols: &Symbols,
        scratch: &mut Vec<DecorationRun>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut paint =
            |line: &ShapedLine, x, mut byte: usize, runs: &[PaintRun], window: &mut Window| {
                let origin = origin + point(x, px(0.));
                if runs.is_empty() {
                    let _ = line.paint(origin, row.height, TextAlign::Left, None, window, cx);
                } else {
                    scratch.clear();
                    let mut ticks = self
                        .inline_code()
                        .flat_map(|code| {
                            [
                                code.range.start..code.range.start + code.ticks,
                                code.range.end - code.ticks..code.range.end,
                            ]
                        })
                        .peekable();
                    for run in runs {
                        let end = byte + run.raw.len as usize;
                        while byte < end {
                            let mut style = run.decoration(self.inactive, self.label_opacity);
                            if matches!(run.effect, Some((Effect::Hide(Group::Table), _))) {
                                style.color = style.color.opacity(self.table_opacity);
                            }
                            while ticks.peek().is_some_and(|tick| tick.end <= byte) {
                                ticks.next();
                            }
                            let stop = match ticks.peek() {
                                Some(tick) if tick.contains(&byte) => {
                                    style.color = style.color.opacity(0.);
                                    style.underline = None;
                                    style.strikethrough = None;
                                    tick.end.min(end)
                                }
                                Some(tick) => tick.start.min(end),
                                None => end,
                            };
                            style.len = (stop - byte) as u32;
                            scratch.push(style);
                            byte = stop;
                        }
                    }
                    let visual = if cfg!(target_os = "macos")
                        && (row.grid.is_some()
                            || self.preview.is_some_and(|p| !p.inline_code.is_empty())
                            || self.preview.and_then(RowPreview::code_group).is_some()
                            || runs.iter().any(|run| run.inline_strike))
                    {
                        visual_decoration_layout(line, scratch)
                    } else {
                        None
                    };
                    let (layout, decorations): (&LineLayout, &[DecorationRun]) = match &visual {
                        Some((layout, decorations)) => (layout, decorations),
                        None => (line, scratch),
                    };
                    let _ = layout.paint(
                        origin,
                        row.height,
                        TextAlign::Left,
                        None,
                        decorations,
                        window,
                        cx,
                    );
                }
            };
        if let Some(prefix) = &row.prefix {
            paint(
                prefix,
                px(0.),
                row.range.start,
                self.preview.map_or(&[], |row| row.prefix.as_slice()),
                window,
            );
        }
        let dx = self.shift.map_or(px(0.), super::code_slide::Shift::offset);
        let body_x = row.x + self.quote_dx;
        let x = body_x + dx;
        let mut body = |window: &mut Window| {
            let runs: &[PaintRun] = self.preview.map_or(&[], |row| row.body.as_slice());
            if let Some(byte) = self.shift.and_then(|shift| shift.list_split(row)) {
                let mut body = row.body.clone();
                shift_glyphs(&mut body, byte, dx);
                paint(&body, body_x, row.body_start(), runs, window);
            } else {
                paint(&row.body, x, row.body_start(), runs, window);
            }
        };
        match self
            .preview
            .and_then(|row| row.fade_from)
            .filter(|_| self.label_opacity == 0.)
        {
            None => body(window),
            Some(0) => {}
            Some(byte) => {
                let bounds = window.content_mask().bounds;
                let split = (origin.x + x + row.body.x_for_index(byte))
                    .clamp(bounds.left(), bounds.right());
                let mask = gpui::ContentMask {
                    bounds: Bounds::from_corners(bounds.origin, point(split, bounds.bottom())),
                };
                window.with_content_mask(Some(mask), body);
            }
        }
        if let Some((symbol, origin, _)) = self.list_symbol(row, origin, symbols, window) {
            let origin = origin - symbol.ink_center_offset;
            let _ = symbol
                .line
                .paint(origin, row.height, TextAlign::Left, None, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_reveals_on_inclusive_carets_and_half_open_selections() {
        let group = 10..20;
        assert!(reveals(true, Selection::caret(10), &group));
        assert!(reveals(true, Selection::caret(20), &group));
        assert!(!reveals(true, Selection::caret(21), &group));
        let reversed = |anchor, head| Selection { anchor, head };
        assert!(reveals(true, reversed(24, 8), &group));
        assert!(!reveals(true, reversed(10, 8), &group));
        assert!(!reveals(true, reversed(24, 20), &group));
        assert!(!reveals(false, reversed(24, 8), &group));
    }

    #[test]
    fn thematic_breaks_hide_only_parsed_rule_markup() {
        for (source, index, hidden) in [
            ("---", 0, Some(0..3)),
            ("***", 0, Some(0..3)),
            ("___", 0, Some(0..3)),
            ("  *\t* *  \r\nnext", 0, Some(2..9)),
            ("---\ntags: [a]\n---\n---\n", 2, None),
            ("---\ntags: [a]\n---\n---\n", 3, Some(0..3)),
            ("Prose\n---", 1, Some(0..3)),
            ("Prose\r\n  ----  \r\n# Next", 1, Some(2..8)),
            ("Heading\n--", 1, None),
            ("Heading\n===", 1, None),
            ("~~~\n---\n~~~", 1, None),
            ("    ---", 0, None),
            ("inline --- text", 0, None),
            ("\\---", 0, None),
        ] {
            let lines = super::super::source::lines(source);
            let line = &lines[index];
            let colors = Palette::for_appearance(gpui::WindowAppearance::Dark);
            let runs = super::super::text_runs(line, 0..line.range.len(), None, colors);
            let paint = LinePreview::new(line, None, None)
                .map_or_else(Vec::new, |plan| plan.decorations(0, &runs, colors));
            let styles = paint
                .iter()
                .flat_map(|run| {
                    std::iter::repeat_n(
                        run.decoration([true; GROUP_COUNT], 1.),
                        run.raw.len as usize,
                    )
                })
                .collect::<Vec<_>>();
            for byte in 0..line.range.len() {
                assert_eq!(
                    styles.get(byte).is_some_and(|style| style.color.a == 0.),
                    hidden.as_ref().is_some_and(|range| range.contains(&byte)),
                    "source {source:?}, line {index}, byte {byte}"
                );
            }
        }
    }

    #[test]
    fn open_task_space_is_invisible_but_keeps_its_ime_underline() {
        let source = "- [ ]  literal [ ]";
        let lines = super::super::source::lines(source);
        let line = &lines[0];
        let colors = Palette::for_appearance(gpui::WindowAppearance::Dark);
        let marked = 2..5;
        let runs = super::super::text_runs(line, 0..source.len(), Some(&marked), colors);
        let space = super::super::open_task_space(line, source);
        let paint = LinePreview::new(line, space, None)
            .unwrap()
            .decorations(0, &runs, colors);
        let editing = paint
            .iter()
            .flat_map(|run| std::iter::repeat_n(&run.raw, run.raw.len as usize))
            .collect::<Vec<_>>();
        assert_eq!(editing.len(), source.len());
        for (byte, style) in editing.iter().enumerate() {
            assert_eq!(style.color.a, if byte == 3 { 0. } else { 1. });
            assert_eq!(
                style.underline,
                editing[2].underline.filter(|_| marked.contains(&byte))
            );
        }
        assert_eq!(editing[3].underline.unwrap().color.unwrap().a, 1.);
    }

    #[test]
    fn inline_strike_paints_nested_styles_without_recoloring_them() {
        let source = "---\r\ntitle: ~~meta~~\r\n---\r\n> - [ ] before ~~é **bold** *italic* `字`\r\n>   more~~ after";
        let lines = super::super::source::lines(source);
        let colors = Palette::for_appearance(gpui::WindowAppearance::Dark);
        for (line, content) in [(&lines[3], "é **bold** *italic* `字`"), (&lines[4], "more")] {
            let text = &source[line.range.clone()];
            let start = text.find(content).unwrap();
            let content = start..start + content.len();
            let runs = super::super::text_runs(line, 0..text.len(), None, colors);
            let base = runs
                .iter()
                .flat_map(|run| std::iter::repeat_n(run, run.len))
                .collect::<Vec<_>>();
            let paint = LinePreview::new(line, None, None)
                .unwrap()
                .decorations(0, &runs, colors);
            let editing = paint
                .iter()
                .flat_map(|run| std::iter::repeat_n(&run.raw, run.raw.len as usize))
                .collect::<Vec<_>>();
            assert_eq!(editing.len(), text.len());
            let marker = text.find("~~").unwrap();
            for (byte, style) in editing.iter().enumerate() {
                let color = if (marker..marker + 2).contains(&byte) {
                    rgb(colors.marker).into()
                } else {
                    base[byte].color
                };
                assert_eq!(style.color, color);
                assert_eq!(
                    style.strikethrough.map(|strike| strike.color.unwrap()),
                    content.contains(&byte).then_some(color),
                    "byte {byte} in {text:?}"
                );
            }
            if let Some(bold) = text.find("bold") {
                assert_eq!(base[bold].font.weight, gpui::FontWeight::BOLD);
                assert_eq!(
                    base[text.find("italic").unwrap()].font.style,
                    gpui::FontStyle::Italic
                );
                assert_eq!(
                    base[text.find('字').unwrap()].font.family,
                    super::super::MONO
                );
            }
        }
    }

    #[test]
    fn done_task_paint_spares_prefix_whitespace_and_strikes_continuation() {
        let source = "intro\n\n> - [x]  ~~**é** and `字`~~\n>   continue";
        let lines = super::super::source::lines(source);
        let colors = Palette::for_appearance(gpui::WindowAppearance::Dark);
        let line = &lines[2];
        let text = &source[line.range.clone()];
        let plan = LinePreview::new(line, None, None).unwrap();
        let runs = super::super::text_runs(line, 0..text.len(), None, colors);
        let paint = plan.decorations(0, &runs, colors);
        let styles = |inactive| {
            paint
                .iter()
                .flat_map(|run| {
                    std::iter::repeat_n(run.decoration(inactive, 1.), run.raw.len as usize)
                })
                .collect::<Vec<_>>()
        };
        let editing = styles([false; GROUP_COUNT]);
        let inactive = styles([true; GROUP_COUNT]);
        assert_eq!(inactive.len(), text.len());
        let task = line.task.as_ref().unwrap().marker.clone().unwrap();
        for byte in 0..text.len() {
            if byte == 0 || task.contains(&byte) {
                assert_eq!(inactive[byte].color.a, 0.);
                assert_eq!(editing[byte].color.a, 1.);
            } else {
                assert_eq!(inactive[byte].color, editing[byte].color);
            }
            assert_eq!(editing[byte].strikethrough.is_some(), byte >= line.prefix);
            if byte >= line.prefix {
                assert_eq!(editing[byte].color, rgb(colors.marker).into());
            }
            assert_eq!(inactive[byte].strikethrough, editing[byte].strikethrough);
        }

        let continuation = &lines[3];
        let stop = continuation.range.len();
        let start = stop - "tinue".len();
        let runs = super::super::text_runs(continuation, start..stop, None, colors);
        let paint = LinePreview::new(continuation, None, None)
            .unwrap()
            .decorations(start, &runs, colors);
        assert_eq!(paint.iter().map(|run| run.raw.len).sum::<u32>(), 5);
        assert!(paint.iter().all(|run| run.raw.strikethrough.is_some()));
    }

    #[cfg(target_os = "macos")]
    fn layout(source: &str, width: f32) -> super::super::Layout {
        use gpui::AppContext as _;

        let mut app = gpui::HeadlessAppContext::new(std::sync::Arc::new(gpui::NoopTextSystem));
        let handle = app
            .open_window(size(px(width), px(300.)), |_, cx| cx.new(|_| gpui::Empty))
            .unwrap();
        app.update_window(handle.into(), |_, window, _| {
            super::super::Layout::new(
                source.to_owned().into(),
                px(width),
                None,
                Palette::for_appearance(gpui::WindowAppearance::Dark),
                None,
                window,
            )
        })
        .unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn inline_code_stays_within_its_table_cell() {
        let source = "| `open | heading |\n| --- | --- |\n| close` | `ok` |";
        let layout = layout(source, 420.);
        assert!(layout.rows.iter().all(|row| row.grid.is_some()));
        let spans: Vec<_> = layout
            .rows
            .iter()
            .filter_map(|row| row.preview.as_ref())
            .flat_map(|p| &p.inline_code)
            .map(|code| &source[code.range.clone()])
            .collect();
        assert_eq!(spans, ["`ok`"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrapped_inline_code_reveals_only_the_edited_span() {
        let source =
            "- Before ``a ` b and long wrapped text`` then `other`\r\n\r\n```\n`literal`\n```";
        let layout = layout(source, 120.);
        let caret = Selection::caret(source.find("wrapped").unwrap());
        let mut fragments = 0;
        for row in &layout.rows {
            let paint = Paint::new(row.preview.as_deref(), false, caret);
            let editing = Paint::new(row.preview.as_deref(), true, caret);
            for span in paint.inline_code() {
                assert!(span.range.start < row.range.end && row.range.start < span.range.end);
                match &source[span.range.clone()] {
                    "``a ` b and long wrapped text``" => {
                        fragments += 1;
                        assert!(!editing.inline_code().any(|code| code.range == span.range));
                    }
                    "`other`" => {
                        assert!(editing.inline_code().any(|code| code.range == span.range))
                    }
                    other => panic!("unexpected inline code: {other}"),
                }
            }
        }
        assert!(fragments >= 2);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrapped_inline_strike_paints_only_its_source_range() {
        let content = "strike these words ".repeat(8) + "last";
        let source = format!("before ~~{content}~~ after");
        let start = source.find("~~").unwrap() + 2;
        let end = start + content.len();
        let layout = layout(&source, 85.);
        assert!(layout.rows.len() > 1);
        for row in &layout.rows {
            assert_eq!(row.body.text.as_ref(), &source[row.range.clone()]);
            let preview = row.preview.as_deref().unwrap();
            if row.range.end <= start - 2 || end + 2 <= row.range.start {
                assert!(preview.body.is_empty());
                continue;
            }
            let paint = Paint::new(Some(preview), false, Selection::caret(0));
            let mut byte = row.range.start;
            for run in &preview.body {
                let style = run.decoration(paint.inactive, 1.);
                let stop = byte + style.len as usize;
                for at in byte..stop {
                    assert_eq!(style.strikethrough.is_some(), (start..end).contains(&at));
                    let marker = (start - 2..start).contains(&at) || (end..end + 2).contains(&at);
                    let color = if marker {
                        layout.colors.marker
                    } else {
                        layout.colors.text
                    };
                    assert_eq!(style.color, rgb(color).into());
                }
                byte = stop;
            }
            assert_eq!(byte, row.range.end);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrapped_thematic_break_paints_once_and_reveals_the_whole_physical_line() {
        let rule = "* ".repeat(60);
        let source = format!("Before\n\n{rule}\n\nAfter");
        let start = source.find('*').unwrap();
        let end = start + rule.len();
        let layout = layout(&source, 85.);
        let rows = layout
            .rows
            .iter()
            .filter(|row| (start..end).contains(&row.range.start))
            .collect::<Vec<_>>();
        assert!(rows.len() > 1);
        let first = rows[0];
        let bounds = Bounds::new(
            point(px(0.), first.y + (first.height - px(1.)) / 2.),
            size(layout.width, px(1.)),
        );
        let reversed = Selection {
            anchor: end,
            head: end - 1,
        };
        for (focused, selection, raw) in [
            (false, reversed, false),
            (true, Selection::caret(0), false),
            (true, Selection::caret(end), true),
            (true, reversed, true),
        ] {
            let dividers = rows
                .iter()
                .filter_map(|row| {
                    let preview = row.preview.as_deref().unwrap();
                    let paint = Paint::new(Some(preview), focused, selection);
                    assert_eq!(row.body.text.as_ref(), &source[row.range.clone()]);
                    assert!(!preview.body.is_empty());
                    assert!(preview.body.iter().all(|run| {
                        run.decoration(paint.inactive, 1.).color.a == if raw { 1. } else { 0. }
                    }));
                    paint.rule_bounds(row, point(px(0.), row.y), layout.width)
                })
                .collect::<Vec<_>>();
            assert_eq!(
                dividers.as_slice(),
                if raw {
                    &[]
                } else {
                    std::slice::from_ref(&bounds)
                }
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn nested_thematic_break_starts_after_existing_container_markers() {
        for (source, start) in [(" > - ***", 5), ("1. ---", 3), ("- label\n\n  ___", 11)] {
            let layout = layout(source, 200.);
            let row = layout.rows.last().unwrap();
            let origin = point(px(0.), row.y);
            let preview = row.preview.as_deref().unwrap();
            let selection = Selection::caret(row.range.start);
            let paint = Paint::new(Some(preview), false, selection);
            let divider = paint.rule_bounds(row, origin, layout.width).unwrap();
            assert_eq!(divider.left(), row.x_at(start), "{source}");
            assert_eq!(divider.right(), layout.width);
            if source.starts_with(" >") {
                let rail = paint.quote_bounds(row, origin, px(0.)).unwrap();
                assert!(rail.right() < divider.left());
                assert!(preview.has_list_icon() && !paint.shows_raw_list_marker());
            } else if source.starts_with("1.") {
                assert!(paint.shows_raw_list_marker());
            }
            assert!(
                Paint::new(Some(preview), true, selection)
                    .rule_bounds(row, origin, layout.width)
                    .is_none()
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn deeply_nested_thematic_break_still_draws_once_in_a_narrow_column() {
        use super::super::Geometry;

        let source = "1. 1. 1. > * * * * *";
        let start = source.find('*').unwrap();
        for width in [32., 4.] {
            let layout = Rc::new(layout(source, width));
            let geometry = Geometry {
                layout: Some(layout.clone()),
                ..Geometry::default()
            };
            let rule_row = layout
                .rows
                .iter()
                .find(|row| row.range.contains(&start))
                .unwrap();
            assert!(rule_row.range.end < source.len(), "the rule must wrap");
            let x = rule_row.x_at(start)
                + rule_row.quote_offset_at(start, geometry.quote_offset(rule_row));
            assert!(
                x >= layout.width,
                "the authored inset must reach past the column"
            );
            let dividers = layout
                .rows
                .iter()
                .filter_map(|row| {
                    Paint::new(row.preview.as_deref(), false, Selection::caret(0))
                        .with_motion(
                            geometry.row_shift(row),
                            &geometry.code_slide,
                            geometry.quote_offset(row),
                        )
                        .rule_bounds(row, point(px(0.), row.y), layout.width)
                })
                .collect::<Vec<_>>();
            assert_eq!(dividers.len(), 1, "width {width}");
            assert_eq!(dividers[0].right(), layout.width);
            assert_eq!(dividers[0].size, size(px(width.min(8.)), px(1.)));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn narrow_task_preserves_the_whole_source_marker() {
        let source = "- [x] done";
        let narrow = layout(source, 16.);
        let fragments = narrow
            .rows
            .iter()
            .filter(|row| row.range.start < "- [x]".len())
            .collect::<Vec<_>>();
        assert!(fragments.len() > 1, "the marker must wrap in this fixture");
        for row in fragments {
            let paint = Paint::new(row.preview.as_deref(), false, Selection::caret(0));
            assert!(
                !paint.inactive[Group::List as usize],
                "marker hidden in {:?}",
                row.range
            );
        }
        let wide = layout(source, 200.);
        let preview = wide.rows[0].preview.as_deref();
        let paint = Paint::new(preview, false, Selection::caret(0));
        assert!(paint.inactive[Group::List as usize]);
        assert!(preview.unwrap().marker.is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn preview_moves_only_labels_on_physical_lines_with_icons() {
        use super::super::Geometry;

        let source = "- [ ] A task with enough words to wrap twice\n  continuation [ ]\n  1. child\n- [x] B task with enough words to wrap twice\n\n`- [ ] literal`";
        let task_lines = super::super::source::lines(source)
            .into_iter()
            .filter(|line| line.task.as_ref().is_some_and(|task| task.marker.is_some()))
            .collect::<Vec<_>>();
        assert_eq!(task_lines.len(), 2);
        for width in [120., 80., 16.] {
            let layout = Rc::new(layout(source, width));
            let geometry = Geometry {
                layout: Some(layout.clone()),
                viewport: Bounds::new(point(px(-4.), px(0.)), size(px(width + 4.), layout.height)),
                ..Geometry::default()
            };
            for task in &task_lines {
                let mut rows = layout
                    .rows
                    .iter()
                    .filter(|row| task.range.contains(&row.range.start));
                let first = rows.next().unwrap();
                let wrapped = rows.next().unwrap();
                let label = task.range.start + task.prefix;
                if width >= 80. {
                    assert!(first.preview.as_ref().unwrap().has_task_icon());
                    assert_eq!(first.body_start(), label);
                    assert_eq!(
                        geometry.vertical_target(label, false, 1, None),
                        Some((wrapped.range.start, px(20.)))
                    );
                }
            }
            for row in &layout.rows {
                let Some(task) = task_lines
                    .iter()
                    .find(|task| task.range.contains(&row.range.start))
                else {
                    let bounds = geometry.bounds_at(row.range.start).unwrap();
                    assert_eq!(bounds.left(), row.x_at(row.range.start));
                    continue;
                };
                for byte in [
                    row.range.start,
                    row.body_start().max(task.range.start + task.prefix),
                ] {
                    if byte >= row.range.end {
                        continue;
                    }
                    let label = task.range.start + task.prefix;
                    let dx = if width >= 80. && byte >= label {
                        px(20.) - row.x
                    } else {
                        px(0.)
                    };
                    let bounds = geometry.bounds_at(byte).unwrap();
                    assert_eq!(
                        bounds.left(),
                        row.x_at(byte) + dx,
                        "width {width}, byte {byte}"
                    );
                    if dx != px(0.) {
                        assert_eq!(
                            geometry.index_at(bounds.origin + point(px(0.5), px(1.))),
                            Some(byte)
                        );
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unordered_preview_keeps_a_tighter_indent_than_tasks_and_preserves_the_marker() {
        let layout = layout("- [ ] t\n- a\n+ b\n* c\n1. d", 80.);
        let [task, dash, plus, star, ordered] = layout.rows.as_slice() else {
            panic!("expected five physical rows");
        };
        for bullet in [dash, plus, star] {
            let preview = bullet.preview.as_deref().unwrap();
            let label = bullet.body_start();
            assert_eq!(bullet.x_at_with_shift(label, bullet.list_label), px(16.));
            assert_eq!(
                task.x_at_with_shift(task.body_start(), task.list_label),
                px(20.)
            );
            let after_marker = bullet.range.start + 1;
            assert_eq!(
                bullet.x_at_with_shift(after_marker, bullet.list_label),
                bullet.x_at(after_marker)
            );
            let (kind, center, _) = preview.marker.unwrap();
            let symbol = layout.symbols.0[kind as usize].as_ref().unwrap();
            assert_eq!(center - symbol.ink_size.width / 2., px(0.));
            assert!(!preview.has_task_icon());
            assert!(
                !Paint::new(Some(preview), true, Selection::caret(bullet.range.start)).inactive
                    [Group::List as usize]
            );
        }
        assert!(ordered.preview.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unmarked_quote_rows_follow_the_last_shaped_marker() {
        use super::super::Geometry;

        let source = " >First\nUnmarked\n  > Last\nAnother\n  indented\n\nOutside";
        let geometry = |source| Geometry {
            layout: Some(Rc::new(layout(source, 400.))),
            ..Geometry::default()
        };
        let x = |geometry: &Geometry, source: &str, word| {
            geometry
                .bounds_at(source.find(word).unwrap())
                .unwrap()
                .left()
        };
        let main = geometry(source);
        let here = |word| x(&main, source, word);
        assert_eq!(here("Unmarked"), here("First"));
        assert_eq!(here("Another"), here("Last"));
        assert!(here("Last") > here("First"));
        assert!(here("indented") > here("Another"));
        assert_eq!(here("Outside"), px(0.));

        let nested = "- >Nested\n  continuation";
        let in_list = geometry(nested);
        assert_eq!(
            x(&in_list, nested, "Nested"),
            x(&in_list, nested, "continuation")
        );

        let nested = "- > # Heading\n  prose\n- Another item";
        let in_list = geometry(nested);
        assert_eq!(x(&in_list, nested, "#"), x(&in_list, nested, "prose"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn bullets_keep_the_raw_marker_advance_and_tasks_share_a_slot() {
        let layout = layout("- [ ] open\n+ [ ] plus\n* [X] checked\n- bullet", 400.);
        let [open, plus, checked, bullet] = layout.rows.as_slice() else {
            panic!()
        };
        assert_eq!(plus.x, open.x);
        assert_eq!(checked.x, open.x);
        for row in [plus, checked, bullet] {
            let (kind, center, _) = row.preview.as_ref().unwrap().marker.unwrap();
            let symbol = layout.symbols.0[kind as usize].as_ref().unwrap();
            assert_eq!(center - symbol.ink_size.width / 2., px(0.));
        }
        let advance = open.x_at(1) - open.x_at(0);
        let start = bullet.range.start;
        assert_eq!(bullet.x_at(start + 1) - bullet.x_at(start), advance);
        assert_eq!(bullet.index_at(advance * 0.75), start + 1);
        assert_eq!(bullet.x, open.x_at(2) - open.x_at(0));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn guides_connect_indented_children_but_not_later_or_compact_peers() {
        let ordered = layout("- parent\n  1. first\n  - second", 400.);
        assert!(ordered.rows[1].guides.is_some());
        assert!(ordered.rows[2].guides.is_none());
        let compact = layout("- - first\n  - second", 400.);
        assert!(compact.rows.iter().all(|row| row.guides.is_none()));
        let branched = layout(
            "- Parent with a label long enough to wrap onto the next visual row\n     - Child\n     - Sibling",
            280.,
        );
        let [parent @ .., child, sibling] = branched.rows.as_slice() else {
            panic!()
        };
        assert!(parent.len() > 1);
        assert!(parent[1..].iter().all(|row| row.guides.is_some()));
        assert!(child.guides.is_some());
        assert!(sibling.guides.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ordered_guide_keeps_its_fade_when_typing_in_the_label() {
        use super::super::Geometry;
        use std::time::{Duration, Instant};

        let source = "- parent\n     1. child";
        let previous = Rc::new(layout(source, 400.));
        let current = layout(&format!("{source}!"), 400.);
        let visible = px(0.)..current.height;
        let now = Instant::now();
        let mut geometry = Geometry {
            layout: Some(previous.clone()),
            ..Geometry::default()
        };
        geometry.line_preview = geometry.next_line_preview(
            &previous,
            visible.clone(),
            Some(Selection::caret(source.len())),
            false,
            now,
        );
        let next = geometry.next_line_preview(
            &current,
            visible,
            Some(Selection::caret(source.len() + 1)),
            false,
            now + Duration::from_millis(75),
        );
        let progress = next.progress(&current.rows[1].range);
        assert!(progress > 0. && progress < 1.);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_guide_in_a_heading_gap_counts_as_visible() {
        let layout = layout("- parent\n     - ## Child", 400.);
        let [parent, child] = layout.rows.as_slice() else {
            panic!()
        };
        let gap = parent.y + parent.height + px(1.)..child.y - px(1.);
        assert!(!gap.is_empty());
        let visible: Vec<_> = layout
            .visible_preview_lines(gap)
            .map(|line| &line.range)
            .collect();
        assert_eq!(visible, [&child.range]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn visual_quote_leaves_external_list_markers_and_guides_in_place() {
        use super::super::Geometry;

        let lists = "- Parent\n     - Child";
        let plain = layout(lists, 400.);
        let quoted = Rc::new(layout(&format!("   > First\n{lists}"), 400.));
        let geometry = Geometry {
            layout: Some(quoted.clone()),
            ..Geometry::default()
        };
        let [first, items @ ..] = quoted.rows.as_slice() else {
            panic!("expected quote and list rows");
        };
        assert_eq!(items.len(), plain.rows.len());
        for (row, original) in items.iter().zip(&plain.rows) {
            let preview = row.preview.as_deref().unwrap();
            assert!(preview.shares_quote(first.preview.as_deref().unwrap()));
            assert_eq!(row.guides.is_some(), original.guides.is_some());
            assert_eq!(geometry.quote_offset(row), px(0.));
            assert_eq!(row.x, original.x);
            assert_eq!(
                preview.marker.unwrap().1,
                original.preview.as_deref().unwrap().marker.unwrap().1
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn lazy_quote_rail_waits_for_the_moving_text() {
        use super::super::Geometry;
        use std::time::{Duration, Instant};

        let text = ">Nobody\nNobody";
        let layout = Rc::new(layout(text, 400.));
        let row = &layout.rows[1];
        let mut geometry = Geometry {
            layout: Some(layout.clone()),
            ..Geometry::default()
        };
        let now = Instant::now();
        let visible = || px(0.)..layout.height;
        let caret = Selection::caret(text.len());
        geometry.quote_preview =
            geometry.next_quote_preview(&layout, visible(), Some(caret), true, now);
        geometry.quote_preview = geometry.next_quote_preview(&layout, visible(), None, false, now);
        let rail = |geometry: &Geometry| {
            let x = geometry.bounds_at(row.range.start).unwrap().left();
            let rail = Paint::new(row.preview.as_deref(), false, caret)
                .with_motion(
                    geometry.row_shift(row),
                    &geometry.code_slide,
                    geometry.quote_offset(row),
                )
                .quote_bounds(row, point(px(0.), row.y), px(0.));
            (x, rail)
        };
        assert_eq!(rail(&geometry), (px(0.), None));
        geometry.quote_preview = geometry.next_quote_preview(
            &layout,
            visible(),
            None,
            false,
            now + Duration::from_millis(200),
        );
        let (x, rail) = rail(&geometry);
        assert!(rail.unwrap().right() <= x);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn quote_clearance_does_not_pad_the_raw_delimiter() {
        use super::super::Geometry;
        use std::time::Instant;

        let text = "   > First\n>Nobody\nMore";
        let layout = Rc::new(layout(text, 400.));
        let [_, row, lazy] = layout.rows.as_slice() else {
            panic!()
        };
        let mut geometry = Geometry {
            layout: Some(layout.clone()),
            viewport: Bounds::new(Point::default(), size(px(400.), layout.height)),
            ..Geometry::default()
        };
        let caret = Selection::caret(row.body_start());
        let bounds = |geometry: &Geometry| geometry.bounds_at(caret.head).unwrap();
        let preview = bounds(&geometry);
        assert_eq!(
            preview.left(),
            geometry.bounds_at(lazy.range.start).unwrap().left()
        );
        assert!(row.preview.as_deref().unwrap().quote_right().unwrap() < preview.left());
        geometry.quote_preview = geometry.next_quote_preview(
            &layout,
            px(0.)..layout.height,
            Some(caret),
            true,
            Instant::now(),
        );
        let raw = bounds(&geometry);
        assert_eq!(raw.left(), row.prefix.as_ref().unwrap().width());
        assert_eq!(raw.top(), preview.top());
        assert_eq!(
            geometry.index_at(raw.origin + point(px(0.5), px(1.))),
            Some(caret.head)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn quote_rail_stays_at_opening_marker_across_physical_rows() {
        use super::super::Geometry;

        let layout = Rc::new(layout("> first\ncontinuation\n  > third", 160.));
        let geometry = Geometry {
            layout: Some(layout.clone()),
            ..Geometry::default()
        };
        let [first, _, _] = layout.rows.as_slice() else {
            panic!("expected one quote across three physical rows");
        };
        for row in &layout.rows {
            assert_quote_row(row, 0, first.x_at(0), geometry.quote_offset(row));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn narrow_quote_rail_keeps_opening_alignment_and_clears_wrapped_text() {
        let source = " > > > A longer quoted paragraph that wraps";
        let wide = layout(source, 400.);
        let narrow = layout(source, 80.);
        let marker = wide.rows[0].x_at(1);
        assert_eq!(narrow.rows[0].x_at(1), marker);
        assert!(narrow.rows.len() > 1);
        for row in &narrow.rows {
            assert_quote_row(row, 1, marker, px(0.));
        }
        assert!(narrow.rows[0].x < wide.rows[0].x);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn nested_quote_rail_keeps_the_list_bullet_to_its_left() {
        let source = "- > A longer quoted paragraph that wraps";
        for width in [125., 60.] {
            let layout = layout(source, width);
            let first = &layout.rows[0];
            let marker = first.x_at(2);
            assert!(marker > first.x_at(1));
            assert!(layout.rows.len() > 1);
            for row in &layout.rows {
                assert_quote_row(row, 2, marker, px(0.));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn assert_quote_row(row: &Row, caret: usize, rail_x: Pixels, offset: Pixels) {
        let preview = row.preview.as_deref();
        let origin = point(px(0.), row.y);
        let rail = |focused| {
            Paint::new(preview, focused, Selection::caret(caret))
                .with_motion(None, &super::super::code_slide::Frame::default(), offset)
                .quote_bounds(row, origin, px(0.))
        };
        let bounds = rail(false).unwrap();
        assert_eq!(bounds.left(), rail_x);
        assert!(rail(true).is_none());
        let body_start = row.range.end - row.body.len();
        let body_x = row.x_at(body_start);
        assert!(bounds.right() <= body_x + offset);
        assert_eq!(row.index_at(body_x), body_start);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn grid_cells_keep_source_offsets_for_empty_and_bidirectional_text() {
        let source = "|A|B|\n|-|-|\n||z|\n| אבג | abc |\n| ~~a | b~~ |";
        let layout = layout(source, 400.);
        let [header, _, empty, rtl, strike] = layout.rows.as_slice() else {
            panic!()
        };
        let cell = header.x_at(1);
        assert_eq!(empty.index_at(cell), empty.range.start + 1);
        assert_eq!(rtl.x_at(source.find("abc").unwrap()), header.x_at(3));
        let runs = &strike.preview.as_ref().unwrap().body;
        let mut offset = 0;
        for run in runs {
            let end = offset + run.raw.len as usize;
            if strike.body.text.as_bytes()[offset..end].contains(&b'|') {
                assert_eq!(run.decoration([true; GROUP_COUNT], 1.).color.a, 0.);
            }
            offset = end;
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn heading_bottom_gap_follows_the_last_row() {
        let source = "### Long heading that wraps across several rows\nprose\n\n> - A title\n>   =====\n>   after\n>   more";
        let layout = layout(source, 150.);
        let prose = layout.row_at(source.find("prose").unwrap(), false).unwrap();
        assert!(prose > 1);
        let gap = |i: usize| layout.rows[i].y - layout.rows[i - 1].y - layout.rows[i - 1].height;
        assert!((1..prose).all(|i| gap(i) == px(0.)));
        assert_eq!(gap(prose), px(Metrics::HEADING_GAP / 3.));
        let underline = layout.row_at(source.find("=====").unwrap(), false).unwrap();
        assert_eq!(gap(underline), px(Metrics::HEADING_GAP));
        assert_eq!(gap(underline + 1), px(Metrics::HEADING_GAP / 3.));
        assert_eq!(gap(underline + 2), px(0.));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn quote_rail_bridges_heading_gap_only_within_one_group() {
        let layout = layout("> Before\n> ## Inside\n\n> ## Separate", 400.);
        let [before, inside, blank, separate] = layout.rows.as_slice() else {
            panic!("expected four physical rows");
        };
        assert_eq!(
            inside.y - before.y - before.height,
            px(Metrics::HEADING_GAP)
        );
        assert_eq!(inside.quote_top(Some(before)), before.y + before.height);
        assert_eq!(
            separate.y - blank.y - blank.height,
            px(Metrics::HEADING_GAP)
        );
        assert_eq!(separate.quote_top(Some(blank)), separate.y);
    }
}
