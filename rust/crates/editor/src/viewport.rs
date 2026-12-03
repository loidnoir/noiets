use std::sync::Arc;

use editor_core::Selection;
use gpui::{App, Bounds, Context, Pixels, Point, ScrollEvent, TextSystem, Window, point, px, size};

use crate::{
    Editor,
    layout::{Hit, LayoutStyle, Replacement},
};

const INNER_VIEWPORT_PADDING: Pixels = px(5.);

impl Editor {
    pub(super) fn viewport(&self) -> Option<Bounds<Pixels>> {
        self.bounds.map(|bounds| self.content_bounds(bounds))
    }

    pub(super) fn content_bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let container = self.container_bounds(bounds);
        let padding = INNER_VIEWPORT_PADDING.min(container.size.width / 2.);
        Bounds::new(
            container.origin + point(padding, px(0.)),
            size(container.size.width - padding * 2., container.size.height),
        )
    }

    fn container_bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let x = self
            .theme
            .horizontal_inset(bounds.size.width)
            .clamp(px(0.), bounds.size.width / 2.);
        let y = self
            .theme
            .vertical_inset
            .clamp(px(0.), bounds.size.height / 2.);
        Bounds::new(
            bounds.origin + point(x, y),
            size(bounds.size.width - x * 2., bounds.size.height - y * 2.),
        )
    }

    pub(super) fn replacement_viewport(&self, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        self.bounds.map_or(viewport, |bounds| {
            Bounds::new(
                point(bounds.left(), viewport.top()),
                size(bounds.size.width, viewport.size.height),
            )
        })
    }

    pub(super) fn line_viewport(&self, index: usize, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        if matches!(
            self.layout.block(index).replacement,
            Some(Replacement::Grid(_))
        ) {
            self.replacement_viewport(viewport)
        } else {
            viewport
        }
    }

    pub(super) fn content_origin(&self, viewport: Bounds<Pixels>) -> Point<Pixels> {
        viewport.origin - point(px(0.), self.scroll)
    }

    pub(super) fn wrap_width(viewport: Bounds<Pixels>) -> Pixels {
        viewport.size.width.max(px(1.))
    }

    pub(super) fn update_bounds(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &App) {
        let previous_viewport = self.viewport();
        let previous_scroll = self.scroll;
        let viewport = self.content_bounds(bounds);
        let reflow = self.layout.width_changed(Self::wrap_width(viewport));
        let follow_caret = reflow
            && previous_viewport.is_none_or(|viewport| {
                let caret = self.caret_bounds();
                caret.top() < self.scroll + viewport.size.height && caret.bottom() > self.scroll
            });
        self.bounds = Some(bounds);
        if self.scale != window.scale_factor() {
            self.scale = window.scale_factor();
            self.layout.invalidate_generated();
        }
        self.sync_layout(cx.text_system());
        if follow_caret {
            self.reveal_caret();
        }
        if (reflow || previous_viewport != Some(viewport) || previous_scroll != self.scroll)
            && self.core.marked_range().is_some()
        {
            window.notify_text_selection_changed(&self.focus);
        }
    }

    pub(super) fn sync_layout(&mut self, text_system: &Arc<TextSystem>) {
        if let Some(viewport) = self.viewport() {
            let width = Self::wrap_width(viewport);
            if self.layout.width_changed(width) {
                self.goal_x = None;
            }
            let anchor = if !self.dragging
                && (!self.pending_images.is_empty() || !self.pending_generated.is_empty())
                && self
                    .layout
                    .can_anchor_images(&self.core, self.preview_options, width)
            {
                self.layout
                    .intersecting_blocks(self.scroll..self.scroll + viewport.size.height)
                    .next()
                    .map(|index| (index, self.scroll - self.layout.top(index)))
            } else {
                None
            };
            let palette = self.palette();
            if !self.dragging {
                if !self.pending_generated.is_empty() {
                    self.layout.generated_loaded(
                        &std::mem::take(&mut self.pending_generated),
                        &self.theme,
                        palette,
                        self.scale,
                    );
                }
                for reference in self.pending_images.drain(..) {
                    self.layout.image_loaded(&reference);
                }
            }
            let updated = self.layout.sync(
                &mut self.core,
                width,
                LayoutStyle {
                    theme: &self.theme,
                    palette,
                    options: self.preview_options,
                    tag_colours: self.tag_colour_provider.as_ref(),
                    images: &self.images,
                    scale: self.scale,
                    marker_text_system: self.marker_text_system.as_deref(),
                },
                text_system,
            );
            if updated {
                let selection = self.core.selection();
                let snap = |offset, forward| {
                    self.layout
                        .snap_interior(self.core.buffer(), offset, forward)
                };
                let normalized = Selection {
                    anchor: snap(selection.anchor, selection.anchor >= selection.head),
                    head: snap(selection.head, selection.head >= selection.anchor),
                };
                if normalized != selection {
                    self.core.set_ime_selection(normalized);
                }
            }
            if let Some((index, offset)) = anchor {
                self.scroll = self.layout.top(index) + offset;
            }
            self.scroll = self.scroll.min(self.max_scroll(viewport));
        }
    }

    fn max_scroll(&self, viewport: Bounds<Pixels>) -> Pixels {
        (self.layout.height() - viewport.size.height).max(px(0.))
    }

    pub(super) fn head(&self) -> Hit {
        Hit {
            offset: self.core.selection().head,
            affinity: self.affinity,
        }
    }

    pub(super) fn caret_bounds(&self) -> Bounds<Pixels> {
        self.layout.caret_bounds(self.core.buffer(), self.head())
    }

    pub(super) fn reveal_caret(&mut self) {
        if let Some(viewport) = self.viewport() {
            let caret = self.caret_bounds();
            let y = caret.top();
            let height = viewport.size.height;
            let bottom = y + caret.size.height.min(height);
            self.scroll = self
                .scroll
                .max(bottom - height)
                .min(y)
                .min(self.max_scroll(viewport));
        }
    }

    pub(super) fn scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(viewport) = self.viewport() {
            let delta = event.delta.pixel_delta(self.line_height * 3.).y;
            let scroll = (self.scroll - delta).clamp(px(0.), self.max_scroll(viewport));
            if scroll != self.scroll {
                self.scroll = scroll;
                if self.core.marked_range().is_some() {
                    window.notify_text_selection_changed(&self.focus);
                }
                cx.stop_propagation();
                cx.notify();
            }
        }
    }
}
