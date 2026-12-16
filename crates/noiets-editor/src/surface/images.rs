use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::{Rc, Weak},
    sync::Arc,
};

use gpui::{Context, RenderImage, Task, px, size};

use super::{
    Editor, SourceLine,
    formula::Formula,
    math::{Equation, Placement, Renderer},
};

pub(super) type Decoded = HashMap<String, Option<Arc<RenderImage>>>;

#[derive(Default)]
pub(crate) struct Cache {
    pub(super) decoded: Rc<Decoded>,
    loading: Option<Task<()>>,
}

#[derive(Default)]
pub(super) struct Previews {
    ranges: Vec<(Range<usize>, bool)>,
    decoded: Weak<Decoded>,
    paths: Vec<(usize, String)>,
}

impl Previews {
    pub(super) fn matches(&self, renderer: &Renderer) -> bool {
        self.ranges.is_empty()
            || self.decoded.as_ptr() == Rc::as_ptr(&renderer.images)
                && self
                    .ranges
                    .iter()
                    .all(|(range, raw)| renderer.reveals(range) == *raw)
    }

    pub(super) fn line(
        &mut self,
        renderer: &Renderer,
        line: &SourceLine,
        text: &str,
        slots: &mut Vec<Equation>,
    ) {
        self.decoded = Rc::downgrade(&renderer.images);
        for span in &line.images {
            let range = span.range.clone();
            if range.start < line.range.start + line.prefix
                || line
                    .math
                    .iter()
                    .any(|m| m.range.start < range.end && range.start < m.range.end)
            {
                continue;
            }
            let display = text[line.range.start..range.start].trim().is_empty()
                && text[range.end..line.range.end].trim().is_empty();
            let group = if display {
                line.range.clone()
            } else {
                range.clone()
            };
            let raw = renderer.reveals(&group);
            self.ranges.push((group, raw));
            if raw {
                continue;
            }
            self.paths.push((range.start, span.destination.clone()));
            let Some(Some(image)) = renderer.images.get(&span.destination) else {
                continue;
            };
            let pixels = image.size(0);
            let height = pixels.height.0 as f32;
            let scale = (if display { 640. } else { 128. } / height).min(1.);
            let size = size(px(pixels.width.0 as f32 * scale), px(height * scale));
            slots.push(Equation {
                range,
                placement: if display {
                    Placement::BlockImage
                } else {
                    Placement::Inline
                },
                formula: Formula {
                    image: image.clone(),
                    size,
                    baseline: size.height / 2. + px(5.),
                },
            });
        }
        slots.sort_unstable_by_key(|slot| slot.range.start);
    }
}

impl Editor {
    pub(super) fn load_image(&mut self, cx: &mut Context<Self>) {
        if self.images.loading.is_some() {
            return;
        }
        let Some(layout) = self
            .geometry
            .layout
            .as_ref()
            .filter(|l| !l.images.paths.is_empty())
        else {
            return;
        };
        let origin = self.geometry.body_origin().y;
        let top = self.geometry.viewport.top() - origin;
        let bottom = self.geometry.viewport.bottom() - origin;
        let first = layout.rows.partition_point(|r| r.y + r.height < top);
        let Some(row) = layout.rows.get(first) else {
            return;
        };
        let last = layout.rows.partition_point(|r| r.y <= bottom);
        let end = layout.rows.get(last).map_or(usize::MAX, |r| r.range.start);
        let paths = &layout.images.paths;
        let start = paths.partition_point(|(byte, _)| *byte < row.range.start);
        let visible = paths[start..]
            .iter()
            .take_while(|(byte, _)| *byte < end)
            .map(|(_, path)| path);
        let Some(path) = visible
            .clone()
            .find(|path| !self.images.decoded.contains_key(*path))
            .cloned()
        else {
            return;
        };
        let Some(source) = self.vault().image_source() else {
            return;
        };
        let bytes = |images: &Decoded| {
            images
                .values()
                .flatten()
                .filter_map(|image| image.as_bytes(0))
                .map(<[u8]>::len)
                .sum::<usize>()
        };
        if self.images.decoded.len() >= 256 || bytes(&self.images.decoded) > 48 * 1024 * 1024 {
            let keep = visible.collect::<HashSet<_>>();
            Rc::make_mut(&mut self.images.decoded).retain(|path, _| keep.contains(path));
        }
        if self.images.decoded.len() >= 256 {
            return;
        }
        let used = bytes(&self.images.decoded);
        let task = cx.background_executor().spawn(async move {
            let decoded = source
                .read(&path)
                .ok()
                .and_then(|data| crate::raster::preview(&data))
                .filter(|image| {
                    image
                        .as_bytes(0)
                        .is_some_and(|data| data.len() + used <= 64 * 1024 * 1024)
                });
            (path, decoded)
        });
        self.images.loading = Some(cx.spawn(async move |this, cx| {
            let (path, decoded) = task.await;
            let _ = this.update(cx, |editor, cx| {
                Rc::make_mut(&mut editor.images.decoded).insert(path, decoded);
                editor.images.loading = None;
                cx.notify();
            });
        }));
    }
}
