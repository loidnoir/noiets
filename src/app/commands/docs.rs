use gpui::{prelude::*, *};
use noiets_editor::{
    MarkdownPreview,
    theme::{Metrics, PROSE, Palette},
};

struct Docs {
    focus: FocusHandle,
    page: MarkdownPreview,
    scroll: ScrollHandle,
}

pub(super) fn open(cx: &mut App) {
    if let Some(existing) = cx.windows().into_iter().find_map(|w| w.downcast::<Docs>()) {
        let _ = existing.update(cx, |_, w, _| w.activate_window());
        return;
    }
    if let Err(err) = cx.open_window(WindowOptions::default(), |window, cx| {
        window.set_window_title("Noiets Help");
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Docs {
                focus,
                page: MarkdownPreview::new(include_str!("../../docs.md").to_owned()),
                scroll: ScrollHandle::new(),
            }
        })
    }) {
        eprintln!("Cannot open Noiets Help: {err}");
    }
}

impl Render for Docs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        div()
            .id("docs")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .bg(rgb(palette.bg))
            .font_family(PROSE)
            .px(px(Metrics::GUTTER))
            .py(px(Metrics::TOP))
            .on_action(cx.listener(|_, _: &super::super::Close, w, _| w.remove_window()))
            .on_action(cx.listener(|_, _: &super::super::OpenVault, _, cx| {
                cx.defer(|cx| {
                    if let Some(owner) = cx
                        .windows()
                        .into_iter()
                        .find_map(|w| w.downcast::<super::WritingWindow>())
                    {
                        let _ = owner.update(cx, |shell, window, cx| {
                            window.activate_window();
                            shell.open_vault(&super::super::OpenVault, window, cx);
                        });
                    }
                });
            }))
            .on_action(cx.listener(|_, _: &super::super::Quit, w, cx| {
                w.remove_window();
                cx.defer(|cx| {
                    if let Some(owner) = cx
                        .windows()
                        .into_iter()
                        .find_map(|w| w.downcast::<super::WritingWindow>())
                    {
                        let _ = owner.update(cx, |shell, window, cx| {
                            window.activate_window();
                            shell.close(window, cx);
                        });
                    }
                });
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                let offset = this.scroll.offset();
                let end = -this.scroll.max_offset().y;
                let y = match event.keystroke.key.as_str() {
                    "escape" => return w.remove_window(),
                    "j" | "down" => offset.y - px(Metrics::LINE),
                    "k" | "up" => offset.y + px(Metrics::LINE),
                    "pageup" => offset.y + w.viewport_size().height,
                    "pagedown" | "space" => offset.y - w.viewport_size().height,
                    "g" if event.keystroke.modifiers.shift => end,
                    "g" | "home" => px(0.),
                    "end" => end,
                    _ => return,
                };
                this.scroll.set_offset(point(px(0.), y.clamp(end, px(0.))));
                cx.notify();
            }))
            .child(self.page.clone())
    }
}
