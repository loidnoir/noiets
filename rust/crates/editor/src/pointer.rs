use gpui::{Context, MouseDownEvent, Pixels, Point, Window};

use crate::{Editor, EditorEvent, layout::Affinity};

impl Editor {
    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewport) = self.viewport() else {
            return;
        };
        let relative = event.position - self.content_origin(viewport);
        self.pending_link = None;
        if (event.click_count == 2 || event.click_count == 1 && !event.modifiers.shift)
            && event.position.y >= viewport.top()
            && event.position.y < viewport.bottom()
            && let Some(reference) = self
                .layout
                .image_at(relative, event.click_count == 2)
                .map(str::to_owned)
            && self.open_image(reference, cx)
        {
            return;
        }
        if event.click_count == 1
            && !event.modifiers.shift
            && let Some((index, link)) = self.layout.link_at(relative)
            && self
                .line_viewport(index, viewport)
                .contains(&event.position)
        {
            self.dragging = false;
            self.pending_link = Some((index, link.clone()));
            return;
        }
        window.focus(&self.focus, cx);
        window.request_virtual_keyboard();
        let single = event.click_count < 2 || event.modifiers.shift;
        let hit = self.layout.hit(self.core.buffer(), relative, single);
        self.goal_x = None;
        self.dragging = single;
        self.layout.freeze_active = single;
        if single {
            self.place(hit, event.modifiers.shift, false, window, cx);
        } else {
            self.change(window, cx, |core| {
                if event.click_count == 2 {
                    core.select_word_at(hit.offset);
                } else {
                    core.select_line_at(hit.offset);
                }
            });
        }
    }

    pub(super) fn finish_drag(
        &mut self,
        position: Point<Pixels>,
        outside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.dragging) {
            if outside {
                self.drag_to(position, window, cx);
            }
            self.layout.freeze_active = false;
            let active = self.layout.active_lines().clone();
            self.sync_layout(cx.text_system());
            if self.layout.active_lines() != &active {
                self.affinity = Affinity::default();
                if self.core.selection().is_empty() {
                    self.reveal_caret();
                }
            }
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }

    pub(super) fn finish_link(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some((index, link)) = self.pending_link.take()
            && let Some(viewport) = self.viewport()
            && self
                .layout
                .link_at(position - self.content_origin(viewport))
                == Some((index, &link))
            && self.line_viewport(index, viewport).contains(&position)
        {
            cx.emit(EditorEvent::OpenLink {
                kind: link.kind,
                target: link.target,
            });
        }
    }

    pub(super) fn drag_to(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewport) = self.viewport() else {
            return;
        };
        let relative = position - self.content_origin(viewport);
        let hit = self.layout.drag_hit(
            self.core.buffer(),
            relative,
            self.scroll..self.scroll + viewport.size.height,
        );
        self.place(hit, true, false, window, cx);
    }
}
