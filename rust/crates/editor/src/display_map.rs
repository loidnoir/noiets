use std::ops::Range;

#[derive(Default)]
pub(crate) struct DisplayMap {
    hidden: Vec<Range<usize>>,
    removed: Vec<usize>,
    display_edges: Vec<usize>,
}

impl DisplayMap {
    pub fn collapsed(len: usize) -> Self {
        Self::new(std::iter::once(0..len).collect())
    }
    pub fn new(mut ranges: Vec<Range<usize>>) -> Self {
        ranges.sort_unstable_by_key(|range| range.start);
        let mut hidden = Vec::<Range<usize>>::new();
        for range in ranges.into_iter().filter(|range| !range.is_empty()) {
            if let Some(last) = hidden.last_mut().filter(|last| last.end >= range.start) {
                last.end = last.end.max(range.end);
            } else {
                hidden.push(range);
            }
        }
        let mut total = 0;
        let mut display_edges = Vec::new();
        let removed = hidden
            .iter()
            .map(|range| {
                display_edges.push(range.start - total);
                total += range.len();
                total
            })
            .collect();
        Self {
            hidden,
            removed,
            display_edges,
        }
    }

    #[cfg(test)]
    pub fn hidden(&self) -> &[Range<usize>] {
        &self.hidden
    }

    fn removed_before(&self, index: usize) -> usize {
        index.checked_sub(1).map_or(0, |i| self.removed[i])
    }

    pub fn to_display(&self, source: usize) -> usize {
        let index = self.hidden.partition_point(|range| range.end <= source);
        let in_hidden = self
            .hidden
            .get(index)
            .map_or(0, |range| source.saturating_sub(range.start));
        source - self.removed_before(index) - in_hidden
    }

    pub fn to_source(&self, display: usize, forward: bool) -> usize {
        let index = self
            .display_edges
            .partition_point(|&edge| edge < display || (forward && edge == display));
        display + self.removed_before(index)
    }

    pub fn hides_interior(&self, source: usize) -> bool {
        let index = self.hidden.partition_point(|range| range.end <= source);
        self.hidden
            .get(index)
            .is_some_and(|range| range.start < source)
    }

    pub fn snap(&self, source: usize, forward: bool) -> usize {
        self.to_source(self.to_display(source), forward)
    }

    pub fn visible_text(&self, source: &str) -> String {
        let mut text = String::with_capacity(self.to_display(source.len()));
        let mut from = 0;
        for hidden in &self.hidden {
            text.push_str(&source[from..hidden.start]);
            from = hidden.end;
        }
        text.push_str(&source[from..]);
        text
    }
}
