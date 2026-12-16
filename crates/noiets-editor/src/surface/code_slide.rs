use std::{
    ops::Range,
    time::{Duration, Instant},
};

use gpui::{Pixels, ease_in_out, px};
use noiets_history::Selection;

use super::{Row, SourceLine, preview::reveals};

const DURATION: Duration = Duration::from_millis(150);
const INDENT: f32 = 8.;

#[derive(Default)]
pub(super) struct Frame {
    selection: Option<Selection>,
    departures: Vec<Departure>,
}

struct Departure {
    group: usize,
    started: Instant,
    progress: f32,
}

impl Frame {
    pub(super) fn next<'a>(
        previous: Option<&Self>,
        selection: Option<Selection>,
        reduce_motion: bool,
        now: Instant,
        visible_groups: impl Iterator<Item = &'a Range<usize>>,
    ) -> Self {
        let mut frame = Self {
            selection,
            departures: Vec::new(),
        };
        if let Some(previous) = previous.filter(|previous| {
            !reduce_motion && (previous.selection != selection || previous.animating())
        }) {
            for group in visible_groups {
                if frame.editing(group) {
                    continue;
                }
                let started = previous
                    .departure(group)
                    .map(|slide| slide.started)
                    .or_else(|| previous.editing(group).then_some(now));
                if let Some(started) = started {
                    let elapsed = now.saturating_duration_since(started);
                    if elapsed < DURATION {
                        frame.departures.push(Departure {
                            group: group.start,
                            started,
                            progress: ease_in_out(elapsed.as_secs_f32() / DURATION.as_secs_f32()),
                        });
                    }
                }
            }
        }
        frame
    }

    fn editing(&self, group: &Range<usize>) -> bool {
        self.selection
            .is_some_and(|selection| reveals(true, selection, group))
    }

    fn departure(&self, group: &Range<usize>) -> Option<&Departure> {
        self.departures
            .binary_search_by_key(&group.start, |slide| slide.group)
            .ok()
            .map(|index| &self.departures[index])
    }

    pub(super) fn progress(&self, group: &Range<usize>) -> Option<f32> {
        (!self.editing(group)).then(|| self.departure(group).map_or(1., |slide| slide.progress))
    }

    pub(super) fn animating(&self) -> bool {
        !self.departures.is_empty()
    }
}

#[derive(Default)]
pub(super) struct LinePreviewFrame {
    selection: Option<Selection>,
    transitions: Vec<LinePreviewTransition>,
}

#[derive(Clone, Copy)]
struct LinePreviewTransition {
    line: usize,
    started: Instant,
    from: f32,
    to: f32,
    progress: f32,
}

impl LinePreviewTransition {
    fn at(self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.started).as_secs_f32() / DURATION.as_secs_f32();
        self.from + (self.to - self.from) * ease_in_out(t.min(1.))
    }
}

impl LinePreviewFrame {
    pub(super) fn next<'a>(
        previous: Option<&Self>,
        selection: Option<Selection>,
        reduce_motion: bool,
        now: Instant,
        lines: impl Iterator<Item = (&'a Range<usize>, &'a Range<usize>)>,
    ) -> Self {
        let mut frame = Self {
            selection,
            ..Self::default()
        };
        if let Some(previous) = previous
            .filter(|prev| !reduce_motion && (prev.selection != selection || prev.animating()))
        {
            for (old, current) in lines {
                let to = frame.target(current);
                let old_target = previous.target(old);
                let ongoing = previous.transition(old);
                let transition = if old_target == to {
                    ongoing.copied()
                } else {
                    Some(LinePreviewTransition {
                        line: current.start,
                        started: now,
                        from: ongoing.map_or(old_target, |slide| slide.at(now)),
                        to,
                        progress: 0.,
                    })
                };
                if let Some(mut transition) = transition {
                    transition.line = current.start;
                    transition.progress = transition.at(now);
                    if transition.progress != to {
                        frame.transitions.push(transition);
                    }
                }
            }
        }
        frame
    }

    pub(super) fn selection(&self) -> Option<Selection> {
        self.selection
    }

    fn target(&self, line: &Range<usize>) -> f32 {
        if self
            .selection
            .is_some_and(|selection| reveals(true, selection, line))
        {
            0.
        } else {
            1.
        }
    }

    fn transition(&self, line: &Range<usize>) -> Option<&LinePreviewTransition> {
        self.transitions
            .binary_search_by_key(&line.start, |slide| slide.line)
            .ok()
            .map(|index| &self.transitions[index])
    }

    pub(super) fn progress(&self, line: &Range<usize>) -> f32 {
        self.transition(line)
            .map_or_else(|| self.target(line), |slide| slide.progress)
    }

    pub(super) fn animating(&self) -> bool {
        !self.transitions.is_empty()
    }
}

#[derive(Clone, Copy)]
pub(super) enum LineSlide {
    Body,
    Fence { label: usize },
}

impl LineSlide {
    pub(super) fn new(line: &SourceLine, text: &str) -> Option<Self> {
        let code = line.code.as_ref()?;
        Some(match &code.fence {
            Some(fence) => Self::Fence {
                label: line.range.end - text[fence.end..].trim_ascii_start().len(),
            },
            None => Self::Body,
        })
    }

    pub(super) fn wrap_allowance(self) -> Pixels {
        match self {
            Self::Body => px(INDENT),
            Self::Fence { .. } => px(0.),
        }
    }

    pub(super) fn row_shift(self, prefix_end: usize, row: &Row, width: Pixels) -> Option<Shift> {
        let body_start = row.body_start();
        if body_start < prefix_end || body_start == row.range.end {
            return None;
        }
        let (start, dx) = match self {
            Self::Fence { label } => {
                if !(body_start..row.range.end).contains(&label) {
                    return None;
                }
                (label, -row.body.x_for_index(label - body_start))
            }
            Self::Body => {
                let available = (width - row.x - row.body.width()).max(px(0.));
                (body_start, available.min(px(INDENT)))
            }
        };
        (dx != px(0.)).then_some(Shift {
            start,
            dx,
            list_marker: None,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shift {
    start: usize,
    dx: Pixels,
    list_marker: Option<usize>,
}

impl Shift {
    pub(super) fn quote(start: usize, dx: Pixels) -> Option<Self> {
        (dx != px(0.)).then_some(Self {
            start,
            dx,
            list_marker: None,
        })
    }

    pub(super) fn sample_line(self, group: &Range<usize>, frame: &LinePreviewFrame) -> Self {
        Self {
            dx: self.dx * frame.progress(group),
            ..self
        }
    }

    pub(super) fn list_label(row: &Row, marker: usize, label: usize, dx: Pixels) -> Option<Self> {
        let start = label.max(row.body_start());
        if start >= row.range.end {
            return None;
        }
        (dx != px(0.)).then_some(Self {
            start,
            dx,
            list_marker: Some(marker.max(row.range.start)),
        })
    }

    pub(super) fn needs_marker_space(self) -> bool {
        self.list_marker.is_some() && self.dx < px(-1.)
    }

    pub(super) fn list_split(self, row: &Row) -> Option<usize> {
        self.list_marker
            .map(|_| self.start - row.body_start())
            .filter(|&split| split > 0)
    }

    pub(super) fn sample(self, group: &Range<usize>, frame: &Frame) -> Option<Self> {
        Some(Self {
            dx: self.dx * frame.progress(group)?,
            ..self
        })
    }

    pub(super) fn offset(self) -> Pixels {
        self.dx
    }

    pub(super) fn offset_at(self, row: &Row, offset: usize) -> Pixels {
        if offset >= self.start {
            self.dx
        } else if let Some(marker) = self.list_marker
            && offset > marker
        {
            let left = row.x_at(marker);
            self.dx * ((row.x_at(offset) - left) / (row.x_at(self.start) - left))
        } else {
            px(0.)
        }
    }

    pub(super) fn hits_widened_bullet_gap(self, row: &Row, index: usize, x: Pixels) -> bool {
        self.dx > px(0.)
            && self.list_marker == Some(index)
            && index < self.start
            && x >= row.x_at(index)
            && row.preview.as_ref().is_some_and(|p| !p.has_task_icon())
    }

    pub(super) fn selection_offset(self, row: &Row, offset: usize) -> usize {
        if self.list_marker.is_none() && offset >= row.body_start() {
            offset.max(self.start)
        } else {
            offset
        }
    }

    pub(super) fn index_at(self, row: &Row, x: Pixels) -> usize {
        let boundary = if let Some(marker) = self.list_marker {
            let start = row.x_at(self.start);
            let shifted = start + self.dx;
            if x < shifted {
                if marker == self.start {
                    return self.start;
                }
                let left = row.x_at(marker);
                if x > left {
                    return row.index_at(left + (x - left) * ((start - left) / (shifted - left)));
                }
            }
            shifted
        } else {
            row.x
        };
        if x < boundary {
            row.index_at(x)
        } else {
            row.index_at(x - self.dx).max(self.start)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    use super::super::{Geometry, Layout, Palette};
    #[cfg(target_os = "macos")]
    use gpui::{
        AppContext as _, Bounds, Empty, HeadlessAppContext, WindowAppearance, WindowHandle, point,
        size,
    };
    #[cfg(target_os = "macos")]
    use std::{rc::Rc, sync::Arc};

    #[cfg(target_os = "macos")]
    fn headless() -> (HeadlessAppContext, WindowHandle<Empty>) {
        let mut app = HeadlessAppContext::new(Arc::new(gpui::NoopTextSystem));
        let handle = app
            .open_window(size(px(500.), px(300.)), |_, cx| cx.new(|_| Empty))
            .unwrap();
        (app, handle)
    }

    #[cfg(target_os = "macos")]
    fn layout(
        app: &mut HeadlessAppContext,
        handle: WindowHandle<Empty>,
        text: &str,
        width: Pixels,
    ) -> Rc<Layout> {
        app.update_window(handle.into(), |_, window, _| {
            Rc::new(Layout::new(
                text.to_owned().into(),
                width,
                None,
                Palette::for_appearance(WindowAppearance::Dark),
                None,
                window,
            ))
        })
        .unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn list_label_hit_testing_uses_the_compressed_space_midpoint() {
        let (mut app, handle) = headless();
        let source = "- [ ] label";
        let label = source.find("label").unwrap();
        let layout = layout(&mut app, handle, source, px(200.));
        let geometry = Geometry {
            layout: Some(layout),
            viewport: Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.))),
            ..Geometry::default()
        };
        let left = geometry.bounds_at(label - 1).unwrap().left();
        let right = geometry.bounds_at(label).unwrap().left();
        let middle = (left + right) / 2.;
        assert!(left < middle && middle < right);
        for (x, expected) in [(middle - px(0.25), label - 1), (middle + px(0.25), label)] {
            assert_eq!(geometry.index_at(point(x, px(1.))), Some(expected));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_tiny_pointer_move_does_not_select_as_a_list_label_returns_to_raw() {
        use crate::Editor;
        use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent};

        let (mut app, handle) = headless();
        let source = "- [ ] label";
        let label = source.find("label").unwrap();
        let width = px(200.);
        let layout = layout(&mut app, handle, source, width);
        let viewport = Bounds::new(point(px(0.), px(0.)), size(width, px(100.)));
        let geometry = Geometry {
            layout: Some(layout.clone()),
            viewport,
            ..Geometry::default()
        };
        let now = app.background_executor().now();
        let left = geometry.bounds_at(label).unwrap().left();
        let right = geometry.bounds_at(label + 1).unwrap().left();
        let position = point((left + right) / 2. + px(0.5), px(5.));
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("task.md"), source).unwrap();
        let mut vault = noiets_core::Vault::with_cache(root.path(), cache.path()).unwrap();
        vault.open_note("task.md").unwrap();
        app.update_window(handle.into(), |_, window, cx| {
            let editor = cx.new(|cx| Editor::new(vault, cx));
            editor.update(cx, |editor, cx| {
                editor.geometry = geometry;
                editor.geometry.task_hit_frame = Some(super::super::TaskHitFrame {
                    selection: editor.display_selection(),
                    focused: false,
                    scroll_offset: editor.scroll.offset(),
                    window_size: window.viewport_size(),
                });
                editor.surface_mouse_down(
                    &MouseDownEvent {
                        position,
                        click_count: 1,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                let caret = Selection::caret(label + 1);
                assert_eq!(editor.display_selection(), caret);
                for at in [now, now + DURATION / 2] {
                    editor.geometry.line_preview = editor.geometry.next_line_preview(
                        &layout,
                        px(0.)..px(100.),
                        Some(caret),
                        false,
                        at,
                    );
                }
                let position = position + point(px(0.25), px(0.));
                assert!(
                    editor
                        .geometry
                        .index_at(position)
                        .is_some_and(|i| i < caret.head)
                );
                editor.surface_mouse_move(
                    &MouseMoveEvent {
                        position,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                assert_eq!(editor.display_selection(), caret);
            });
        })
        .unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn task_motion_keeps_visible_wraps_but_skips_groups_outside_the_viewport() {
        let (mut app, handle) = headless();
        let source = "- [ ] a label with several wrapped words\n- [ ] offscreen";
        let layout = layout(&mut app, handle, source, px(120.));
        let first = layout.rows[0]
            .preview
            .as_ref()
            .unwrap()
            .list_group()
            .unwrap();
        let last = layout
            .rows
            .last()
            .unwrap()
            .preview
            .as_ref()
            .unwrap()
            .list_group()
            .unwrap();
        let wrap = &layout.rows[1];
        assert_eq!(wrap.preview.as_ref().unwrap().list_group(), Some(first));
        let mut geometry = Geometry {
            layout: Some(layout.clone()),
            viewport: Bounds::new(point(px(0.), wrap.y), size(px(120.), wrap.height)),
            ..Geometry::default()
        };
        let now = app.background_executor().now();
        let both = Some(Selection {
            anchor: 0,
            head: source.len(),
        });
        let visible = wrap.y..wrap.y + wrap.height;
        geometry.line_preview =
            geometry.next_line_preview(&layout, visible.clone(), both, false, now);
        assert_eq!(geometry.line_preview.progress(first), 1.);
        assert_eq!(geometry.line_preview.progress(last), 0.);
        let middle = geometry.next_line_preview(&layout, visible, both, false, now + DURATION / 2);
        assert_eq!(middle.progress(first), 0.5);
        assert_eq!(middle.progress(last), 0.);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn task_motion_follows_a_local_newline_and_is_not_inherited_by_an_inserted_task() {
        let (mut app, handle) = headless();
        let source = "Outside\n- [ ] original";
        let width = px(200.);
        let original = layout(&mut app, handle, source, width);
        let now = app.background_executor().now();
        let viewport = Bounds::new(point(px(0.), px(0.)), size(width, px(200.)));
        let first_caret = Some(Selection::caret(source.len()));
        let mut geometry = Geometry {
            layout: Some(original.clone()),
            viewport,
            ..Geometry::default()
        };
        let visible = || viewport.top()..viewport.bottom();
        geometry.line_preview =
            geometry.next_line_preview(&original, visible(), first_caret, false, now);
        for insertion in ["\n", "- [ ] new\n"] {
            let text = format!("Outside\n{insertion}- [ ] original");
            let moved = layout(&mut app, handle, &text, width);
            let later = now + DURATION / 2;
            let sampled = geometry.next_line_preview(
                &moved,
                visible(),
                Some(Selection::caret(text.len())),
                false,
                later,
            );
            let moved_task = moved
                .rows
                .last()
                .unwrap()
                .preview
                .as_ref()
                .unwrap()
                .list_group()
                .unwrap();
            assert_eq!(sampled.progress(moved_task), 0.5);
            if let Some(inserted) = moved.rows[1]
                .preview
                .as_ref()
                .and_then(|row| row.list_group())
            {
                assert_eq!(sampled.progress(inserted), 1.);
            }
            let geometry = Geometry {
                layout: Some(moved.clone()),
                viewport,
                line_preview: sampled,
                ..Geometry::default()
            };
            let saved = geometry.next_line_preview(
                &moved,
                visible(),
                Some(Selection::caret(text.len())),
                false,
                now + DURATION * 3 / 4,
            );
            assert!(saved.progress(moved_task) < 0.5);
        }

        let mut sample = |geometry: &Geometry, text: &str| {
            let updated = layout(&mut app, handle, text, width);
            geometry
                .next_line_preview(
                    &updated,
                    visible(),
                    Some(Selection::caret(text.len())),
                    false,
                    now + DURATION / 2,
                )
                .progress(&(source.find('-').unwrap()..text.len()))
        };
        assert_eq!(sample(&geometry, "Outside\n- [ ] original!"), 0.5);

        geometry.line_preview = Geometry {
            layout: Some(original.clone()),
            ..Geometry::default()
        }
        .next_line_preview(
            &original,
            visible(),
            Some(Selection {
                anchor: source.find('-').unwrap(),
                head: source.len(),
            }),
            false,
            now,
        );
        assert_eq!(
            sample(&geometry, "Outside\n- [ ] completely different"),
            0.,
            "replacing the whole task must not inherit its clock"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn return_after_closing_fence_animates_only_the_unchanged_group() {
        let source = "```text\ncode\n```";
        let (mut app, handle) = headless();
        let width = px(360.);
        let old = layout(&mut app, handle, source, width);
        let viewport = Bounds::new(point(px(0.), px(0.)), size(width, px(300.)));
        let now = app.background_executor().now();
        let editing = Geometry::default().next_code_slide(
            &old,
            viewport,
            px(0.),
            Some(Selection::caret(source.len())),
            false,
            now,
        );
        let geometry = Geometry {
            layout: Some(old),
            code_slide: editing,
            ..Geometry::default()
        };
        for (text, expected) in [
            (format!("{source}\n"), Some(0.)),
            ("```text\nedit\n```\n".into(), Some(1.)),
        ] {
            let new = layout(&mut app, handle, &text, width);
            let departed = geometry.next_code_slide(
                &new,
                viewport,
                px(0.),
                Some(Selection::caret(text.len())),
                false,
                now,
            );
            let group = new.rows[0].preview.as_ref().unwrap().code_group().unwrap();
            assert_eq!(departed.progress(group), expected);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn quote_motion_reverses_while_wrapped_caret_and_hit_geometry_follow() {
        let text = "  > First\nAn unmarked line with enough words to wrap several times\n# Heading\n\noutside";
        let (mut app, handle) = headless();
        let width = px(155.);
        let layout = layout(&mut app, handle, text, width);
        let now = app.background_executor().now();
        let start = text.find("An unmarked").unwrap();
        let end = text.find("\n# Heading").unwrap();
        let wraps = layout
            .rows
            .iter()
            .filter(|row| row.range.start >= start && row.range.end <= end)
            .collect::<Vec<_>>();
        assert!(wraps.len() > 1);
        let first = wraps[0];
        let visible = first.y..layout.height;
        let mut geometry = Geometry {
            layout: Some(layout.clone()),
            viewport: Bounds::new(point(px(0.), first.y), size(width, layout.height - first.y)),
            ..Geometry::default()
        };
        let editing = Some(Selection::caret(start));
        let preview = Some(Selection::caret(text.find("Heading").unwrap()));
        let sample = |geometry: &mut Geometry, selection, time, reduce_motion| {
            geometry.quote_preview = geometry.next_quote_preview(
                &layout,
                visible.clone(),
                selection,
                reduce_motion,
                time,
            );
            let dx = geometry.quote_offset(first);
            for row in &wraps {
                let byte = row.range.start;
                let bounds = geometry.bounds_at(byte).unwrap();
                assert_eq!(bounds.top(), row.y);
                assert_eq!(bounds.left(), row.x_at(byte) + dx);
                assert_eq!(
                    geometry.index_at(bounds.origin + point(px(0.5), px(1.))),
                    Some(byte)
                );
            }
            assert_eq!(
                geometry.vertical_target(start, false, 1, None),
                Some((wraps[1].range.start, first.x + dx))
            );
            dx
        };
        let full = geometry
            .bounds_at(text.find("First").unwrap())
            .unwrap()
            .left();
        assert!(full > px(0.));
        assert_eq!(sample(&mut geometry, editing, now, false), full);
        let halfway = now + DURATION / 2;
        assert_eq!(sample(&mut geometry, editing, halfway, false), full / 2.);
        assert_eq!(sample(&mut geometry, preview, halfway, false), full / 2.);
        let turn = halfway + DURATION / 4;
        let reversing = sample(&mut geometry, preview, turn, false);
        assert!(reversing > full / 2. && reversing < full);
        assert_eq!(sample(&mut geometry, editing, turn, false), reversing);
        assert_eq!(
            sample(&mut geometry, editing, turn + DURATION, false),
            px(0.)
        );
        assert_eq!(sample(&mut geometry, preview, turn + DURATION, true), full);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn blurred_selection_highlight_tracks_the_sampled_code() {
        let text = "```text\ncode\n```";
        let (mut app, handle) = headless();
        let layout = layout(&mut app, handle, text, px(360.));
        let row = &layout.rows[1];
        let range = row.range.start + 1..row.range.end - 1;
        let group = row.preview.as_ref().unwrap().code_group().unwrap();
        let now = app.background_executor().now();
        let selection = Some(Selection {
            anchor: range.start,
            head: range.end,
        });
        let editing = Frame::next(None, selection, false, now, [group].into_iter());
        let departed = Frame::next(Some(&editing), None, false, now, [group].into_iter());
        let middle = Frame::next(
            Some(&departed),
            None,
            false,
            now + DURATION / 2,
            [group].into_iter(),
        );
        let origin = point(px(10.), row.y);
        let raw = row
            .selection_bounds(origin, range.clone(), None, px(0.))
            .unwrap();
        let sampled = row
            .selection_bounds(
                origin,
                range,
                row.code_shift.unwrap().sample(group, &middle),
                px(0.),
            )
            .unwrap();
        assert_eq!(sampled.origin, raw.origin + point(px(INDENT / 2.), px(0.)));
        assert_eq!(sampled.size, raw.size);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn deep_quote_code_keeps_its_physical_prefix_separate_from_the_slide() {
        let prefix = "> ".repeat(11);
        let text = format!("{prefix}```text\n{prefix}code\n{prefix}```");
        let (mut app, handle) = headless();
        let layout = layout(&mut app, handle, &text, px(360.));
        let [fence, code, _] = layout.rows.as_slice() else {
            panic!("expected three rows")
        };
        for row in [fence, code] {
            assert_eq!(row.prefix.as_ref().unwrap().len(), prefix.len());
        }
        assert!(fence.code_shift.unwrap().offset() < px(0.));
        assert_eq!(code.code_shift.unwrap().offset(), px(INDENT));
    }

    #[test]
    fn departure_eases_from_source_to_preview_and_reentry_snaps() {
        let code = 10..20;
        let other = 30..40;
        let now = Instant::now();
        let frame = |previous, selection, time| {
            Frame::next(
                previous,
                Some(selection),
                false,
                time,
                [&code, &other].into_iter(),
            )
        };
        let editing = frame(
            None,
            Selection {
                anchor: 11,
                head: 21,
            },
            now,
        );
        assert_eq!(editing.progress(&code), None);
        assert_eq!(editing.progress(&other), Some(1.));
        assert!(!editing.animating());

        let departed = frame(Some(&editing), Selection::caret(22), now);
        assert_eq!(departed.progress(&code), Some(0.));
        assert_eq!(departed.progress(&other), Some(1.));
        assert!(departed.animating());
        let middle = frame(Some(&departed), Selection::caret(23), now + DURATION / 4);
        assert!(middle.progress(&code).is_some_and(|p| p > 0. && p < 0.25));
        let reentered = frame(Some(&middle), Selection::caret(20), now + DURATION / 2);
        assert_eq!(reentered.progress(&code), None);
        assert!(!reentered.animating());
        let again = frame(Some(&reentered), Selection::caret(22), now + DURATION / 2);
        assert_eq!(again.progress(&code), Some(0.));
        let settled = frame(Some(&again), Selection::caret(22), now + 2 * DURATION);
        assert_eq!(settled.progress(&code), Some(1.));
        assert!(!settled.animating());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn nested_code_keeps_prefixes_and_hits_visible_label_and_wrapped_content() {
        use super::super::Drag;

        let text = "- > ```   long-language-label-with-suffix\n  > a longer line of code that wraps twice\n  > ```\n\noutside";
        let label = text.find("long-").unwrap();
        let code = text.find("a longer").unwrap();
        let end = text.find("\n  > ```").unwrap();
        let (mut app, handle) = headless();
        for width in [px(450.), px(120.), px(55.)] {
            let layout = layout(&mut app, handle, text, width);
            let viewport = Bounds::new(point(px(0.), px(0.)), size(width, layout.height));
            let group = layout.rows[0]
                .preview
                .as_ref()
                .unwrap()
                .code_group()
                .unwrap();
            let groups = || [group].into_iter();
            let now = Instant::now();
            let editing = Frame::next(None, Some(Selection::caret(code)), false, now, groups());
            let preview = Frame::next(
                None,
                Some(Selection::caret(text.len())),
                false,
                now,
                groups(),
            );
            let middle = Frame::next(Some(&editing), None, false, now, groups());
            let middle = Frame::next(Some(&middle), None, false, now + DURATION / 2, groups());
            let mut geometry = Geometry {
                layout: Some(layout.clone()),
                viewport,
                code_slide: editing,
                ..Geometry::default()
            };
            let raw = |geometry: &Geometry, byte| geometry.bounds_at(byte).unwrap().origin;
            let label_raw = raw(&geometry, label);
            let code_raw = raw(&geometry, code);
            let prefix_raw = raw(&geometry, 0);
            geometry.code_slide = middle;
            let middle_code = raw(&geometry, code);
            geometry.code_slide = preview;
            let preview_label = raw(&geometry, label);
            let preview_code = raw(&geometry, code);
            assert_eq!(raw(&geometry, 0), prefix_raw);
            for (byte, position) in [(label, preview_label), (code, preview_code)] {
                assert_eq!(
                    geometry.index_at(position + point(px(1.), px(1.))),
                    Some(byte)
                );
            }
            assert_eq!(code_raw.y, preview_code.y);
            assert_eq!(label_raw.y, preview_label.y);
            if width == px(450.) {
                assert_eq!(preview_label.x, layout.rows[0].x);
                assert!(preview_label.x < label_raw.x);
                assert_eq!(middle_code.x, code_raw.x + px(INDENT / 2.));
                assert_eq!(preview_code.x, code_raw.x + px(INDENT));
                let mut drag = Drag::new(preview_code, true);
                assert!(!drag.update(preview_code + point(px(1.), px(0.))));
                assert!(drag.update(preview_code + point(px(3.), px(0.))));
                assert!(drag.update(preview_code));
                assert!(Drag::new(prefix_raw, false).update(prefix_raw));
            } else {
                assert!(
                    layout
                        .rows
                        .iter()
                        .filter(|row| row.range.start < end && row.range.end > code)
                        .count()
                        > 1
                );
            }
            for row in layout
                .rows
                .iter()
                .filter(|row| row.range.start < end && row.range.end > code)
            {
                let dx = geometry.code_shift(row).map_or(px(0.), Shift::offset);
                assert!(row.x + row.body.width() + dx <= width);
            }
        }
    }

    #[test]
    fn line_preview_reverses_continuously_and_keeps_its_clock_when_the_line_changes() {
        let task = 10..20;
        let longer_task = 10..25;
        let now = Instant::now();
        let outside = Some(Selection::caret(0));
        let inside = Some(Selection {
            anchor: 20,
            head: 14,
        });
        let advance = |previous, selection, now, old, current| {
            LinePreviewFrame::next(
                previous,
                selection,
                false,
                now,
                [(old, current)].into_iter(),
            )
        };
        let preview = advance(None, outside, now, &task, &task);
        assert_eq!(preview.progress(&task), 1.);
        assert!(!preview.animating());
        let entered = advance(Some(&preview), inside, now, &task, &task);
        assert_eq!(entered.progress(&task), 1.);
        let typed_at = now + DURATION / 2;
        let typed = advance(
            Some(&entered),
            Some(Selection::caret(23)),
            typed_at,
            &task,
            &longer_task,
        );
        assert_eq!(typed.progress(&longer_task), 0.5);
        let reversed = advance(Some(&typed), outside, typed_at, &longer_task, &longer_task);
        assert_eq!(reversed.progress(&longer_task), 0.5);
        let again = advance(
            Some(&reversed),
            inside,
            typed_at + DURATION / 2,
            &longer_task,
            &longer_task,
        );
        assert_eq!(again.progress(&longer_task), 0.75);
        let settled = advance(
            Some(&again),
            inside,
            now + 2 * DURATION,
            &longer_task,
            &longer_task,
        );
        assert_eq!(settled.progress(&longer_task), 0.);
        assert!(!settled.animating());
        let reduced = LinePreviewFrame::next(
            Some(&again),
            outside,
            true,
            typed_at,
            [(&longer_task, &longer_task)].into_iter(),
        );
        assert_eq!(reduced.progress(&longer_task), 1.);
        assert!(!reduced.animating());
    }

    #[test]
    fn startup_redraw_scroll_and_reduced_motion_do_not_start_slides() {
        let code = 10..20;
        let now = Instant::now();
        let outside = Some(Selection::caret(0));
        let inside = Some(Selection::caret(11));
        let initial = Frame::next(None, outside, false, now, [&code].into_iter());
        let editing = Frame::next(Some(&initial), inside, false, now, [&code].into_iter());
        let offscreen = Frame::next(Some(&editing), outside, false, now, [].into_iter());
        let scrolled = Frame::next(Some(&offscreen), outside, false, now, [&code].into_iter());
        let reduced = Frame::next(Some(&editing), outside, true, now, [&code].into_iter());
        let redraw = Frame::next(Some(&reduced), outside, false, now, [&code].into_iter());
        for still in [initial, offscreen, scrolled, reduced, redraw] {
            assert_eq!(still.progress(&code), Some(1.));
            assert!(!still.animating());
        }
    }
}
