use std::ops::Range;

const OBJECT: &str = "\u{fffc}";

#[derive(Default)]
pub(crate) struct DisplayMap {
    changes: Vec<Change>,
    #[cfg(test)]
    hidden: Vec<Range<usize>>,
}

struct Change {
    source: Range<usize>,
    display: Range<usize>,
}

impl DisplayMap {
    pub fn collapsed(len: usize) -> Self {
        Self::new(std::iter::once(0..len).collect())
    }

    pub fn new(ranges: Vec<Range<usize>>) -> Self {
        Self::with_boxes(ranges, [])
    }

    pub fn with_boxes(
        mut hidden: Vec<Range<usize>>,
        boxes: impl IntoIterator<Item = Range<usize>>,
    ) -> Self {
        hidden.sort_unstable_by_key(|range| range.start);
        let mut merged = Vec::<Range<usize>>::new();
        for range in hidden.into_iter().filter(|range| !range.is_empty()) {
            if let Some(last) = merged.last_mut().filter(|last| last.end >= range.start) {
                last.end = last.end.max(range.end);
            } else {
                merged.push(range);
            }
        }
        let mut ranges = Vec::new();
        let mut hidden = merged.iter().cloned().peekable();
        for span in boxes {
            debug_assert!(!span.is_empty());
            while let Some(range) = hidden.peek_mut().filter(|range| range.start < span.end) {
                if range.start < span.start {
                    ranges.push((range.start..range.end.min(span.start), 0));
                }
                if range.end > span.end {
                    range.start = span.end;
                } else {
                    hidden.next();
                }
            }
            ranges.push((span, OBJECT.len()));
        }
        ranges.extend(hidden.map(|range| (range, 0)));
        let mut source_end = 0;
        let mut display_end = 0;
        let changes = ranges
            .into_iter()
            .map(|(source, len)| {
                let start = display_end + (source.start - source_end);
                source_end = source.end;
                display_end = start + len;
                Change {
                    source,
                    display: start..display_end,
                }
            })
            .collect();
        Self {
            changes,
            #[cfg(test)]
            hidden: merged,
        }
    }

    pub fn replacing(&mut self, boxes: impl IntoIterator<Item = Range<usize>>) {
        let hidden = self
            .changes
            .iter()
            .filter(|change| change.display.is_empty())
            .map(|change| change.source.clone())
            .collect();
        *self = Self::with_boxes(hidden, boxes);
    }

    #[cfg(test)]
    pub fn hidden(&self) -> &[Range<usize>] {
        &self.hidden
    }

    fn previous(&self, index: usize) -> Option<&Change> {
        index.checked_sub(1).map(|i| &self.changes[i])
    }

    pub fn to_display(&self, source: usize) -> usize {
        let index = self
            .changes
            .partition_point(|change| change.source.end <= source);
        if let Some(change) = self
            .changes
            .get(index)
            .filter(|change| change.source.start <= source)
        {
            change.display.start
        } else {
            self.previous(index)
                .map_or(source, |prev| prev.display.end + (source - prev.source.end))
        }
    }

    pub fn to_source(&self, display: usize, forward: bool) -> usize {
        let index = self.changes.partition_point(|change| {
            change.display.end < display
                || change.display.end == display && (forward || !change.display.is_empty())
        });
        if let Some(change) = self
            .changes
            .get(index)
            .filter(|change| change.display.start < display)
        {
            return if forward {
                change.source.end
            } else {
                change.source.start
            };
        }
        self.previous(index).map_or(display, |prev| {
            prev.source.end + (display - prev.display.end)
        })
    }

    pub fn hides_interior(&self, source: usize) -> bool {
        let index = self
            .changes
            .partition_point(|change| change.source.end <= source);
        self.changes
            .get(index)
            .is_some_and(|change| change.source.start < source)
    }

    pub fn snap(&self, source: usize, forward: bool) -> usize {
        self.snap_box(source, forward)
            .unwrap_or_else(|| self.to_source(self.to_display(source), forward))
    }

    pub fn snap_box(&self, source: usize, forward: bool) -> Option<usize> {
        let index = self
            .changes
            .partition_point(|change| change.source.end < source);
        for change in self.changes[index..]
            .iter()
            .take_while(|change| change.source.start <= source)
        {
            if !change.display.is_empty() {
                return Some(
                    if source == change.source.end || (source > change.source.start && forward) {
                        change.source.end
                    } else {
                        change.source.start
                    },
                );
            }
        }
        None
    }

    pub fn visible_text(&self, source: &str) -> String {
        let mut text = String::with_capacity(self.to_display(source.len()));
        let mut from = 0;
        for change in &self.changes {
            text.push_str(&source[from..change.source.start]);
            if !change.display.is_empty() {
                text.push_str(OBJECT);
            }
            from = change.source.end;
        }
        text.push_str(&source[from..]);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_keep_both_source_edges_next_to_hidden_and_multibyte_text() {
        let source = "$ab$**猫**$cd$";
        let map = DisplayMap::with_boxes(vec![4..6, 9..11], [0..4, 11..15]);
        assert_eq!(map.visible_text(source), "\u{fffc}猫\u{fffc}");
        for (span, display) in [(0..4, 0..3), (11..15, 6..9)] {
            assert_eq!(map.to_display(span.start), display.start);
            assert_eq!(map.to_display(span.end), display.end);
            assert_eq!(map.to_source(display.start, true), span.start);
            assert_eq!(map.to_source(display.end, false), span.end);
            assert_eq!(map.snap(span.start + 1, false), span.start);
            assert_eq!(map.snap(span.start + 1, true), span.end);
            assert_eq!(map.snap(span.start, false), span.start);
            assert_eq!(map.snap(span.end, true), span.end);
        }
    }
}
