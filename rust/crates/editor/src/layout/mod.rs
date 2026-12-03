mod block;
mod geometry;

use std::{ops::Range, sync::Arc};

use editor_core::{Buffer, EditorCore, Selection};
use gpui::{Bounds, Corners, Hsla, Pixels, Point, TextSystem, WindowTextSystem, point, px};

use crate::{
    CodeBlockAppearance, EditorPalette, EditorTheme, TagColourProvider,
    document::Document,
    elements::generated::GeneratedKey,
    elements::image::Images,
    elements::table::GridRow,
    elements::{self, DecorationGeometry, task::DoneGlyph},
    preview::{Link, PreviewOptions},
    shaped::BlockShaper,
};

#[cfg(test)]
use crate::{elements::table, shaped::ShapedBlock};
use block::visible_placements;
pub(crate) use block::{Replacement, TextBlock};
use geometry::SourceLine;
pub(crate) use geometry::{Affinity, Hit};

fn symmetric_difference(a: Range<usize>, b: Range<usize>) -> [Range<usize>; 2] {
    let mut edges = [a.start, a.end, b.start, b.end];
    edges.sort_unstable();
    [edges[0]..edges[1], edges[2]..edges[3]]
}

#[derive(Default)]
pub(crate) struct LayoutCache {
    width: Option<Pixels>,
    code_block: CodeBlockAppearance,
    document: Document,
    scanned_version: Option<u64>,
    blocks: Vec<Option<TextBlock>>,
    dirty: Vec<usize>,
    tops: Vec<Pixels>,
    active: Range<usize>,
    pub freeze_active: bool,
    active_request: Option<(Selection, PreviewOptions, bool)>,
    #[cfg(test)]
    pub active_lookups: usize,
    #[cfg(test)]
    pub transition_candidates: usize,
    #[cfg(test)]
    pub(crate) top_writes: usize,
    #[cfg(test)]
    shape_count: usize,
}

pub(crate) struct LayoutStyle<'a> {
    pub theme: &'a EditorTheme,
    pub palette: EditorPalette,
    pub options: PreviewOptions,
    pub tag_colours: Option<&'a TagColourProvider>,
    pub images: &'a Images,
    pub scale: f32,
    pub marker_text_system: Option<&'a dyn gpui::PlatformTextSystem>,
}

impl LayoutCache {
    pub fn invalidate(&mut self) {
        self.width = None;
    }

    pub fn invalidate_all_blocks(&mut self) {
        self.dirty.clear();
        self.dirty.extend(0..self.blocks.len());
    }

    pub fn invalidate_block(&mut self, index: usize) {
        self.dirty.push(index);
    }

    pub fn width_changed(&self, width: Pixels) -> bool {
        self.width != Some(width)
    }

    pub fn can_anchor_images(
        &self,
        core: &EditorCore,
        options: PreviewOptions,
        width: Pixels,
    ) -> bool {
        self.scanned_version == Some(core.version())
            && self.active_request == Some((core.selection(), options, self.freeze_active))
            && !self.width_changed(width)
            && self.dirty.is_empty()
    }

    pub fn sync(
        &mut self,
        core: &mut EditorCore,
        width: Pixels,
        style: LayoutStyle<'_>,
        text_system: &Arc<TextSystem>,
    ) -> bool {
        let request = (core.selection(), style.options, self.freeze_active);
        let version = core.version();
        let active_changed =
            self.active_request != Some(request) || self.scanned_version != Some(version);
        if !active_changed && !self.width_changed(width) && self.dirty.is_empty() {
            return false;
        }
        let first_changed_top = self.update_dirty(core, width, request, active_changed);
        if !self.dirty.is_empty() {
            self.rebuild_dirty(core.buffer(), width, &style, text_system, first_changed_top);
        }
        true
    }

    fn update_dirty(
        &mut self,
        core: &mut EditorCore,
        width: Pixels,
        request: (Selection, PreviewOptions, bool),
        active_changed: bool,
    ) -> Option<usize> {
        let version = core.version();
        let edits = core.take_line_edits();
        let buffer = core.buffer();
        let structure_changed = if self.scanned_version != Some(version) {
            let changed = if self.scanned_version.replace(version).is_none() {
                self.document = Document::new(buffer.text());
                (0..buffer.line_count(), Vec::new())
            } else {
                self.document.update(buffer.text(), &edits)
            };
            debug_assert_eq!(self.document.line_count(), buffer.line_count());
            changed
        } else {
            (0..0, Vec::new())
        };
        let (structure_changed, replacement_changes) = structure_changed;
        self.active_request = Some(request);
        let active = if self.freeze_active || !active_changed {
            self.active.clone()
        } else {
            #[cfg(test)]
            {
                self.active_lookups += 1;
            }
            self.document.active_lines(request.0.range(), request.1)
        };
        let previous_active = std::mem::replace(&mut self.active, active.clone());
        let line_count_changed = edits
            .iter()
            .any(|edit| edit.old_lines.len() != edit.new_lines.len());
        let mut first_changed_top = None;
        if self.width_changed(width) {
            self.width = Some(width);
            self.blocks.clear();
            self.blocks.resize_with(buffer.line_count(), || None);
            self.invalidate_all_blocks();
            first_changed_top = Some(0);
        } else {
            for edit in edits {
                if edit.old_lines.len() != edit.new_lines.len() {
                    let start = edit.old_lines.start;
                    first_changed_top =
                        Some(first_changed_top.map_or(start, |index: usize| index.min(start)));
                    self.dirty.retain_mut(|index| {
                        if *index >= edit.old_lines.end {
                            *index = *index - edit.old_lines.end + edit.new_lines.end;
                            true
                        } else {
                            *index < start
                        }
                    });
                    self.blocks
                        .splice(edit.old_lines, (0..edit.new_lines.len()).map(|_| None));
                }
                let end = edit.new_lines.end.saturating_add(1).min(self.blocks.len());
                self.dirty.extend(edit.new_lines.start..end);
            }
            if line_count_changed {
                self.dirty
                    .extend(self.blocks.iter().enumerate().filter_map(|(index, block)| {
                        block
                            .as_ref()
                            .filter(|block| block.raw != active.contains(&index))
                            .map(|_| index)
                    }));
            } else if active != previous_active {
                for range in symmetric_difference(previous_active, active.clone()) {
                    let candidates = self.document.preview_lines(range);
                    #[cfg(test)]
                    {
                        self.transition_candidates += candidates.len();
                    }
                    self.dirty.extend_from_slice(candidates);
                }
            }
            self.dirty.extend(
                replacement_changes
                    .into_iter()
                    .filter(|index| !active.contains(index)),
            );
            if !structure_changed.is_empty() {
                let edges = [
                    structure_changed.start.saturating_sub(1),
                    structure_changed.end,
                ];
                self.dirty.extend(structure_changed);
                for edge in edges {
                    if let Some(Some(block)) = self.blocks.get(edge)
                        && block.code_band != self.document.code_band(edge)
                    {
                        self.invalidate_block(edge);
                    }
                }
            }
        }
        first_changed_top
    }

    fn rebuild_dirty(
        &mut self,
        buffer: &Buffer,
        width: Pixels,
        style: &LayoutStyle<'_>,
        text_system: &Arc<TextSystem>,
        mut first_changed_top: Option<usize>,
    ) {
        let theme = style.theme;
        let palette = style.palette;
        debug_assert_eq!(self.blocks.len(), buffer.line_count());
        self.dirty.sort_unstable();
        self.dirty.dedup();
        let normalized = theme.with_nonnegative_layout_heights();
        let theme = normalized.as_ref().unwrap_or(theme);
        self.code_block = theme.code_block;
        let shaper = BlockShaper {
            theme,
            palette,
            text_system: WindowTextSystem::new(text_system.clone()),
            marker_text_system: style.marker_text_system,
            dash: Default::default(),
        };
        for index in self.dirty.drain(..) {
            let slot = &mut self.blocks[index];
            let source = SourceLine::new(buffer, index);
            let raw = self.active.contains(&index);
            let replacement =
                block::replacement_for(&self.document, index, raw, width, &shaper, style);
            let block = if let Some(replacement) = replacement {
                TextBlock::replace(replacement, &source, theme)
            } else {
                let mut boxes = if raw {
                    Vec::new()
                } else {
                    self.document
                        .generated(index)
                        .map_or_else(Vec::new, |line| elements::generated_inline(line, style))
                };
                boxes.retain(|item| {
                    [item.source.start, item.source.end]
                        .into_iter()
                        .all(|column| {
                            let offset = source.range.start + column;
                            buffer.clip(offset) == offset
                        })
                });
                TextBlock::shape(
                    source,
                    width,
                    self.document.presentation_with_boxes(
                        index,
                        raw || self.document.generated_fallback(index),
                        boxes,
                        Some(theme),
                    ),
                    raw,
                    &shaper,
                    style.tag_colours,
                )
            };
            #[cfg(test)]
            let block = {
                self.shape_count += 1;
                TextBlock {
                    shape_count: self.shape_count,
                    ..block
                }
            };
            if slot
                .as_ref()
                .is_none_or(|old| old.geometry.height != block.geometry.height)
            {
                first_changed_top = Some(first_changed_top.map_or(index, |first| first.min(index)));
            }
            *slot = Some(block);
        }
        if let Some(index) = first_changed_top {
            self.rebuild_tops(index);
        }
    }

    fn rebuild_tops(&mut self, index: usize) {
        self.tops.truncate(index + 1);
        let mut top = self.tops.last().copied().unwrap_or_default();
        if self.tops.is_empty() {
            self.tops.push(top);
        }
        for block in &self.blocks[index..] {
            top += block.as_ref().unwrap().geometry.height;
            self.tops.push(top);
        }
        #[cfg(test)]
        {
            self.top_writes += self.blocks.len() - index;
        }
    }

    #[cfg(test)]
    pub fn table_for_test(&self, index: usize) -> std::rc::Rc<table::Table> {
        self.document.table(index).unwrap().clone()
    }

    pub fn scanned_line_at(&self, version: u64, offset: usize) -> Option<(&str, &markdown::Line)> {
        (self.scanned_version == Some(version)).then(|| self.document.line_at(offset))
    }

    pub fn has_image_reference(&self, reference: &str) -> bool {
        !self.document.image_lines(reference).is_empty()
    }

    pub fn image_reference(&self, index: usize) -> Option<&str> {
        self.document.image(index)
    }

    pub fn image_open_reference(&self, index: usize) -> Option<&str> {
        self.document.open_image(index)
    }

    pub fn invalidate_images(&mut self) {
        for reference in self.document.image_references() {
            self.dirty.extend(self.document.image_lines(reference));
        }
    }

    pub fn invalidate_generated(&mut self) {
        self.dirty
            .extend(self.document.generated_lines().map(|(index, _)| index));
    }

    pub fn generated_keys(
        &self,
        theme: &EditorTheme,
        palette: EditorPalette,
        scale: f32,
    ) -> impl Iterator<Item = (usize, GeneratedKey)> {
        self.document
            .generated_lines()
            .flat_map(move |(index, line)| {
                line.recipes().map(move |recipe| {
                    (
                        index,
                        elements::generated_key(recipe, theme, palette, scale),
                    )
                })
            })
    }

    pub fn generated_loaded(
        &mut self,
        keys: &std::collections::HashSet<GeneratedKey>,
        theme: &EditorTheme,
        palette: EditorPalette,
        scale: f32,
    ) {
        let indices: Vec<_> = self
            .generated_keys(theme, palette, scale)
            .filter(|(index, key)| !self.active.contains(index) && keys.contains(key))
            .map(|(index, _)| index)
            .collect();
        self.dirty.extend(indices);
    }

    pub fn image_loaded(&mut self, reference: &str) {
        self.dirty.extend(
            self.document
                .image_lines(reference)
                .iter()
                .copied()
                .filter(|&index| {
                    !self.active.contains(&index) && self.document.image(index) == Some(reference)
                }),
        );
    }

    pub fn image_at(&self, position: Point<Pixels>, double: bool) -> Option<&str> {
        if position.y < px(0.) || position.y >= self.height() {
            return None;
        }
        let row = self.row_at_y(position.y, None);
        let top = self.top(row.block);
        if position.y < top || position.y >= self.top(row.block + 1) {
            return None;
        }
        if double {
            return self
                .image_open_reference(row.block)
                .or_else(|| self.image_reference(row.block));
        }
        let at = position - point(px(0.), top);
        if let Some(Replacement::Image(image)) = &self.block(row.block).replacement
            && image.bounds.contains(&at)
        {
            return self.image_reference(row.block);
        }
        None
    }

    pub fn active_lines(&self) -> &Range<usize> {
        &self.active
    }

    pub fn height(&self) -> Pixels {
        self.tops.last().copied().unwrap_or_default()
    }

    pub fn block(&self, index: usize) -> &TextBlock {
        self.blocks[index].as_ref().unwrap()
    }

    pub fn top(&self, index: usize) -> Pixels {
        self.tops[index]
    }

    pub fn intersecting_blocks(&self, y: Range<Pixels>) -> Range<usize> {
        let start = self
            .tops
            .partition_point(|top| *top <= y.start)
            .saturating_sub(1);
        let end = self
            .tops
            .partition_point(|top| *top < y.end)
            .min(self.blocks.len());
        start.min(end)..end
    }

    pub fn links(
        &self,
        index: usize,
        y: Range<Pixels>,
    ) -> impl Iterator<Item = (&Link, Bounds<Pixels>)> {
        let top = self.top(index);
        let block = self.block(index);
        let grid = match &block.replacement {
            Some(Replacement::Grid(grid)) => Some(grid),
            _ => None,
        };
        visible_placements(&block.links, y.start - top..y.end - top)
            .iter()
            .map(|placed| (&block.links_meta[placed.value], placed.bounds))
            .chain(
                grid.into_iter()
                    .flat_map(GridRow::links)
                    .filter(move |(_, bounds)| {
                        bounds.bottom() > y.start - top && bounds.top() < y.end - top
                    }),
            )
            .map(move |(link, mut bounds)| {
                bounds.origin.y += top;
                (link, bounds)
            })
    }

    pub fn link_at(&self, position: Point<Pixels>) -> Option<(usize, &Link)> {
        if position.y < px(0.) || position.y >= self.height() {
            return None;
        }
        let index = self.row_at_y(position.y, None).block;
        self.links(index, position.y..px(position.y.as_f32().next_up()))
            .filter(|(_, rect)| rect.contains(&position))
            .last()
            .map(|(link, _)| (index, link))
    }

    pub fn chips(
        &self,
        index: usize,
        y: Range<Pixels>,
    ) -> impl Iterator<Item = ((Hsla, Pixels), Bounds<Pixels>)> {
        let top = self.top(index);
        visible_placements(&self.block(index).chips, y.start - top..y.end - top)
            .iter()
            .map(move |placed| {
                let mut bounds = placed.bounds;
                bounds.origin.y += top;
                (placed.value, bounds)
            })
    }

    pub fn block_decoration(
        &self,
        index: usize,
        width: Pixels,
    ) -> Option<DecorationGeometry<&DoneGlyph>> {
        let block = self.block(index);
        let decoration = block.marker.as_ref()?;
        let joins = |at: usize| {
            self.blocks
                .get(at)
                .and_then(Option::as_ref)
                .is_some_and(|block| matches!(block.marker, Some(DecorationGeometry::Quote(..))))
        };
        let neighbours = if matches!(decoration, DecorationGeometry::Quote(..)) {
            (index.checked_sub(1).is_some_and(joins), joins(index + 1))
        } else {
            (false, false)
        };
        Some(elements::place_decoration(
            decoration,
            self.top(index),
            block.geometry.height,
            width,
            neighbours,
        ))
    }

    pub fn code_band(
        &self,
        index: usize,
        width: Pixels,
    ) -> Option<(Bounds<Pixels>, Corners<Pixels>)> {
        let block = self.block(index);
        Some(block.code_band?.geometry(
            self.top(index),
            block.geometry.height,
            width,
            self.code_block,
        ))
    }

    #[cfg(test)]
    pub fn is_code(&self, index: usize) -> bool {
        self.document.code_band(index).is_some()
    }

    #[cfg(test)]
    pub fn shape_counts(&self) -> Vec<usize> {
        self.blocks
            .iter()
            .map(|block| block.as_ref().unwrap().shape_count)
            .collect()
    }

    #[cfg(test)]
    pub fn reshaped_since(&self, previous: &[usize]) -> Vec<usize> {
        let last = previous.iter().max().copied().unwrap_or_default();
        self.shape_counts()
            .into_iter()
            .enumerate()
            .filter_map(|(index, count)| (count > last).then_some(index))
            .collect()
    }

    #[cfg(test)]
    pub fn assert_matches(&self, buffer: &Buffer) {
        assert_eq!(self.blocks.len(), buffer.line_count());
        let mut y = px(0.);
        for index in 0..buffer.line_count() {
            let block = self.block(index);
            let display = block
                .geometry
                .map
                .visible_text(&buffer.slice(buffer.line_range(index)));
            if block.replacement.is_none() {
                assert_eq!(block.text.as_ref().map_or("", ShapedBlock::source), display);
            }
            assert_eq!(self.top(index), y);
            y += block.geometry.height;
        }
        assert_eq!(self.height(), y);
    }
}
