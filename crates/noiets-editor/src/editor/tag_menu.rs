use gpui::{prelude::*, *};
use noiets_history::EditKind;

use super::{
    Editor,
    tag_completion::{Suggestions, suggestions},
};
use crate::theme::Palette;

pub(crate) struct Menu {
    suggestions: Suggestions,
    selected: usize,
}

impl Editor {
    fn can_complete_tag(&self) -> bool {
        self.composition.is_none()
            && self.selection.anchor == self.selection.head
            && !self.vim_modal()
    }

    pub(crate) fn suggest_tags(&mut self) {
        if !self.can_complete_tag() {
            self.tag_menu = None;
            return;
        }
        self.tag_menu = suggestions(&self.vault, self.selection.head).map(|suggestions| Menu {
            suggestions,
            selected: 0,
        });
    }

    pub(super) fn step_tag(&mut self, up: bool, cx: &mut Context<Self>) -> bool {
        let Some(menu) = &mut self.tag_menu else {
            return false;
        };
        let len = menu.suggestions.items.len();
        menu.selected = (menu.selected + if up { len - 1 } else { 1 }) % len;
        cx.notify();
        true
    }

    pub(super) fn accept_tag(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.tag_menu.take() else {
            return false;
        };
        if !self.can_complete_tag() || !self.focus.is_focused(window) || !window.is_window_active()
        {
            return false;
        }
        let item = &menu.suggestions.items[menu.selected];
        let result = self.replace(
            menu.suggestions.range,
            &item.replacement(),
            EditKind::Command,
        );
        self.text_changed(window);
        self.report(result, cx);
        true
    }

    pub(crate) fn tag_popup(
        editor: &Entity<Self>,
        caret: Bounds<Pixels>,
        viewport: Bounds<Pixels>,
        colors: Palette,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let state = editor.read(cx);
        let menu = state.tag_menu.as_ref()?;
        let revision = state.revision;
        let items = &menu.suggestions.items;
        let width = px(220.).min(viewport.size.width);
        let row = px(26.);
        let below = viewport.bottom() - caret.bottom();
        let above = caret.top() - viewport.top();
        let height = |n| row * n as f32 + px(10.);
        let count = items
            .len()
            .min(6)
            .min(((below.max(above) - px(14.)) / row) as usize);
        if count == 0 || !viewport.intersects(&caret) {
            return None;
        }
        let x = caret
            .left()
            .min(viewport.right() - width)
            .max(viewport.left());
        let y = if below >= height(count) + px(4.) {
            caret.bottom() + px(4.)
        } else {
            caret.top() - height(count) - px(4.)
        };
        let start = menu.selected.saturating_sub(count - 1);
        let mut popup = div()
            .w(width)
            .p(px(4.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(colors.marker).opacity(0.3))
            .bg(rgb(colors.bg))
            .shadow_md()
            .text_size(px(13.))
            .text_color(rgb(colors.text))
            .occlude()
            .children((start..start + count).map(|i| {
                div()
                    .id(("tag-suggestion", i))
                    .h(row)
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(i == menu.selected, |s| {
                        s.bg(rgb(colors.heading).opacity(0.2))
                    })
                    .when(i != menu.selected, |s| {
                        s.hover(|s| s.bg(rgb(colors.marker).opacity(0.12)))
                    })
                    .child(div().text_color(rgb(colors.heading)).child("#"))
                    .child(div().truncate().child(items[i].label.clone()))
                    .on_mouse_down(
                        MouseButton::Left,
                        window.listener_for(editor, move |this, _, w, cx| {
                            cx.stop_propagation();
                            w.prevent_default();
                            if this.revision == revision
                                && let Some(menu) = &mut this.tag_menu
                                && i < menu.suggestions.items.len()
                            {
                                menu.selected = i;
                                this.accept_tag(w, cx);
                            }
                        }),
                    )
            }))
            .into_any_element();
        popup.prepaint_as_root(point(x, y), AvailableSpace::min_size(), window, cx);
        Some(popup)
    }
}
