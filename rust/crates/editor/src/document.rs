use std::{collections::BTreeMap, ops::Range, rc::Rc};

use editor_core::LineEdit;
use markdown::{BlockScan, LineKind, StructureId, changed_line_span};

use crate::{
    elements::code_block::{self, CodeBand},
    elements::image::{self, ImageLine},
    elements::table::{self, Table},
    elements::{self, generated::GeneratedLine},
    presentation::{self, Presentation},
    preview::PreviewOptions,
};

pub(crate) struct Document {
    text: String,
    scan: BlockScan,
    signature: Vec<StructureId>,
    block_runs: Vec<Range<usize>>,
    preview_lines: Vec<usize>,
    tables: BTreeMap<usize, Rc<Table>>,
    images: BTreeMap<String, Vec<usize>>,
    image_lines: BTreeMap<usize, ImageLine>,
    generated: BTreeMap<usize, GeneratedLine>,
    #[cfg(test)]
    replacement_parses: (usize, usize),
}

impl Default for Document {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl Document {
    pub fn new(text: String) -> Self {
        let mut doc = Self::scan(text);
        doc.replacements(None, &[]);
        doc
    }

    fn scan(text: String) -> Self {
        let scan = BlockScan::scan(&text);
        let signature = scan.structure_signature();
        let mut block_runs = Vec::with_capacity(scan.lines.len());
        let mut first = 0;
        while first < scan.lines.len() {
            let mut end = first + 1;
            use LineKind::{
                Code, FenceDelimiter, MathBlockContent, MathDelimiter, TableDelimiterRow, TableRow,
            };
            let opening = &scan.lines[first].kind;
            while let Some(line) = scan.lines.get(end) {
                match (opening, &line.kind) {
                    (FenceDelimiter { .. }, Code { .. })
                    | (MathDelimiter, MathBlockContent)
                    | (TableRow | TableDelimiterRow, TableRow | TableDelimiterRow) => end += 1,
                    (FenceDelimiter { .. }, FenceDelimiter { .. })
                    | (MathDelimiter, MathDelimiter) => {
                        end += 1;
                        break;
                    }
                    _ => break,
                }
            }
            block_runs.extend(std::iter::repeat_n(first..end, end - first));
            first = end;
        }
        let preview_lines = scan
            .lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| {
                (!matches!(line.kind, LineKind::Code { .. })
                    || elements::generated_code(&scan.lines[block_runs[index].start].kind))
                .then_some(index)
            })
            .collect();
        Self {
            text,
            scan,
            signature,
            block_runs,
            preview_lines,
            tables: BTreeMap::new(),
            images: BTreeMap::new(),
            image_lines: BTreeMap::new(),
            generated: BTreeMap::new(),
            #[cfg(test)]
            replacement_parses: (0, 0),
        }
    }

    pub fn update(&mut self, text: String, edits: &[LineEdit]) -> (Range<usize>, Vec<usize>) {
        let mut next = Self::scan(text);
        next.images = std::mem::take(&mut self.images);
        next.image_lines = std::mem::take(&mut self.image_lines);
        let mut old_lines: Vec<_> = (0..self.line_count()).map(Some).collect();
        for edit in edits {
            old_lines.splice(
                edit.old_lines.clone(),
                std::iter::repeat_n(None, edit.new_lines.len()),
            );
            let end = if edit.old_lines.len() == edit.new_lines.len() {
                edit.old_lines.end
            } else {
                usize::MAX
            };
            let affected: Vec<_> = next
                .image_lines
                .range(edit.old_lines.start..end)
                .map(|(&index, _)| index)
                .collect();
            let mut shifted = Vec::new();
            for index in affected {
                let image = next.image_lines.remove(&index).unwrap();
                for reference in image.references() {
                    next.remove_image_line(reference, index);
                }
                if index >= edit.old_lines.end {
                    shifted.push((index - edit.old_lines.end + edit.new_lines.end, image));
                }
            }
            for (index, image) in shifted {
                next.insert_image_line(index, image);
            }
        }
        let table_lines = next.replacements(Some(self), &old_lines);
        let changed = if edits
            .iter()
            .any(|edit| edit.old_lines.len() != edit.new_lines.len())
        {
            let mut aligned: Vec<_> = self.signature.iter().map(Some).collect();
            for edit in edits {
                if edit.old_lines.len() != edit.new_lines.len() {
                    aligned.splice(
                        edit.old_lines.clone(),
                        std::iter::repeat_n(None, edit.new_lines.len()),
                    );
                }
            }
            let aligned: Vec<_> = aligned
                .into_iter()
                .zip(&next.signature)
                .map(|(old, new)| old.unwrap_or(new).clone())
                .collect();
            changed_line_span(&aligned, &next.signature)
        } else {
            changed_line_span(&self.signature, &next.signature)
        };
        *self = next;
        (changed, table_lines)
    }

    fn replacements(&mut self, previous: Option<&Self>, aligned: &[Option<usize>]) -> Vec<usize> {
        let mut changed = Vec::new();
        let mut first = 0;
        while first < self.line_count() {
            let end = self.block_runs[first].end;
            let old = aligned.get(first).copied().flatten();
            self.update_generated(first..end, previous, aligned, &mut changed);
            if matches!(
                self.scan.lines[first].kind,
                LineKind::TableRow | LineKind::TableDelimiterRow
            ) {
                let cached = old.and_then(|old| {
                    let table = previous?.tables.get(&old)?;
                    (table.rows.len() == end - first
                        && aligned[first..end]
                            .iter()
                            .copied()
                            .eq((old..old + table.rows.len()).map(Some)))
                    .then_some(table)
                });
                let table = if let Some(table) = cached {
                    table.clone()
                } else {
                    let table = table::extract(
                        &self.text,
                        &self.scan.lines[first..end],
                        #[cfg(test)]
                        &mut self.replacement_parses.0,
                    );
                    changed.extend(first..end);
                    Rc::new(table)
                };
                self.tables.insert(first, table);
            }
            for index in first..end {
                let line = &self.scan.lines[index];
                let paragraph = line.kind == LineKind::Paragraph;
                let content = line.content_range.clone();
                if let Some(old) = aligned.get(index).copied().flatten()
                    && (previous.unwrap().scan.lines[old].kind == LineKind::Paragraph) == paragraph
                {
                    continue;
                }
                if let Some(image) = self.image_lines.remove(&index) {
                    for reference in image.references() {
                        self.remove_image_line(reference, index);
                    }
                }
                let source = &self.text[content];
                #[cfg(test)]
                if paragraph {
                    self.replacement_parses.1 += 1;
                }
                if let Some(line) = image::extract(source, paragraph) {
                    self.insert_image_line(index, line);
                }
            }
            first = end;
        }
        changed
    }

    fn update_generated(
        &mut self,
        run: Range<usize>,
        previous: Option<&Self>,
        aligned: &[Option<usize>],
        changed: &mut Vec<usize>,
    ) {
        if let Some(previous) = previous
            && let Some(old) = aligned[run.start]
            && previous.block_runs[old].len() == run.len()
            && previous.block_runs[old].start == old
            && aligned[run.clone()]
                .iter()
                .copied()
                .eq((old..old + run.len()).map(Some))
            && previous.signature[old..old + run.len()] == self.signature[run.clone()]
        {
            self.generated.extend(
                previous
                    .generated
                    .range(old..old + run.len())
                    .map(|(&index, line)| (run.start + index - old, line.clone())),
            );
            return;
        }
        self.generated.extend(
            elements::generated_lines(&self.text, &self.scan.lines[run.clone()])
                .into_iter()
                .map(|(index, line)| (run.start + index, line)),
        );
        if let Some(previous) = previous {
            changed.extend(run.filter(|&index| {
                let old = aligned[index].and_then(|line| previous.generated.get(&line));
                self.generated.get(&index) != old
            }));
        }
    }

    pub fn generated_fallback(&self, index: usize) -> bool {
        elements::raw_generated_fallback(&self.text, &self.scan.lines[index])
    }

    pub fn generated(&self, index: usize) -> Option<&GeneratedLine> {
        self.generated.get(&index)
    }

    pub fn generated_lines(&self) -> impl Iterator<Item = (usize, &GeneratedLine)> {
        self.generated.iter().map(|(&index, line)| (index, line))
    }

    fn remove_image_line(&mut self, reference: &str, index: usize) {
        let lines = self.images.get_mut(reference).unwrap();
        lines.remove(lines.binary_search(&index).unwrap());
        if lines.is_empty() {
            self.images.remove(reference);
        }
    }

    fn insert_image_line(&mut self, index: usize, image: ImageLine) {
        for reference in image.references() {
            let lines = self.images.entry(reference.to_owned()).or_default();
            lines.insert(lines.binary_search(&index).unwrap_err(), index);
        }
        self.image_lines.insert(index, image);
    }

    pub fn table(&self, index: usize) -> Option<&Rc<Table>> {
        self.tables.get(&self.block_runs[index].start)
    }

    pub fn table_row(&self, index: usize) -> Option<(&Table, usize)> {
        self.table(index)
            .map(|table| (table.as_ref(), index - self.block_runs[index].start))
    }

    pub fn image(&self, index: usize) -> Option<&str> {
        self.image_lines.get(&index)?.render.as_deref()
    }

    pub fn open_image(&self, index: usize) -> Option<&str> {
        self.image_lines.get(&index)?.open.as_deref()
    }

    pub fn image_references(&self) -> impl Iterator<Item = &str> {
        self.images.keys().map(String::as_str)
    }

    pub fn image_lines(&self, reference: &str) -> &[usize] {
        self.images.get(reference).map_or(&[], Vec::as_slice)
    }

    pub fn line_count(&self) -> usize {
        self.scan.lines.len()
    }

    pub fn line_at(&self, offset: usize) -> (&str, &markdown::Line) {
        let line = &self.scan.lines[self.scan.line_index_containing(offset)];
        (&self.text, line)
    }

    pub fn code_band(&self, index: usize) -> Option<CodeBand> {
        let kind = &self.scan.lines.get(index)?.kind;
        code_block::band(kind, index, &self.block_runs[index])
    }

    pub fn active_lines(&self, selection: Range<usize>, options: PreviewOptions) -> Range<usize> {
        if options.always_preview {
            return 0..0;
        }
        if !options.live_preview_enabled {
            return 0..self.line_count();
        }
        let touched = self.scan.line_indices_intersecting(selection);
        self.block_runs[*touched.start()].start..self.block_runs[*touched.end()].end
    }

    pub fn preview_lines(&self, range: Range<usize>) -> &[usize] {
        let start = self
            .preview_lines
            .partition_point(|&index| index < range.start);
        let end = self
            .preview_lines
            .partition_point(|&index| index < range.end);
        &self.preview_lines[start..end]
    }

    #[cfg(test)]
    pub fn presentation(&self, index: usize, raw: bool) -> Presentation {
        self.presentation_with_boxes(index, raw, Vec::new(), None)
    }

    pub fn presentation_with_boxes(
        &self,
        index: usize,
        raw: bool,
        boxes: Vec<crate::shaped::InlineBox>,
        theme: Option<&crate::EditorTheme>,
    ) -> Presentation {
        presentation::build(
            &self.text,
            &self.scan.lines[index],
            raw || self.image(index).is_some(),
            self.code_band(index),
            boxes,
            theme,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_line_edits_reuse_table_splits_and_image_parses() {
        let tail = "\n\n| a |\n| b |\n\n![[image.bmp]]\n\n| c |";
        let mut doc = Document::new(format!("intro{tail}"));
        let original = Rc::clone(doc.table(2).unwrap());
        doc.update(
            format!("split\nintro{tail}"),
            &[LineEdit {
                old_lines: 0..1,
                new_lines: 0..2,
            }],
        );
        assert!(Rc::ptr_eq(&original, doc.table(3).unwrap()));
        assert_eq!(doc.replacement_parses, (0, 2));
        assert_eq!(doc.image(6), Some("image.bmp"));
        assert_eq!(doc.image_lines("image.bmp"), [6]);
        let edited = format!("split\nintro{}", tail.replace("image.bmp", "new.bmp"));
        doc.update(
            edited,
            &[LineEdit {
                old_lines: 6..7,
                new_lines: 6..7,
            }],
        );
        assert_eq!(doc.replacement_parses, (0, 1));
        assert!(doc.image_lines("image.bmp").is_empty());
        assert_eq!(doc.image_lines("new.bmp"), [6]);
    }
}
