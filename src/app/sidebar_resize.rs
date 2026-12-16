use super::{
    WritingWindow,
    sidebar::{NAVIGATION_WIDTH, NOTES_WIDTH},
};
use gpui::{prelude::*, *};
use noiets_store::{Settings, SidebarWidth};

const MIN_EDITOR_WIDTH: Pixels = px(200.);
const HANDLE_WIDTH: Pixels = px(6.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SidebarPane {
    Navigation,
    Notes,
}

impl SidebarPane {
    fn fraction(self) -> f32 {
        match self {
            Self::Navigation => NAVIGATION_WIDTH,
            Self::Notes => NOTES_WIDTH,
        }
    }

    fn clamp(self, width: Pixels, viewport: Pixels) -> Pixels {
        let default = NAVIGATION_WIDTH + NOTES_WIDTH;
        let budget = (viewport - MIN_EDITOR_WIDTH).max(viewport * default);
        let max = budget * (self.fraction() / default);
        let min = match self {
            Self::Navigation => px(72.),
            Self::Notes => px(96.),
        };
        width.max(min.min(viewport * self.fraction())).min(max)
    }

    fn setting(self, settings: &mut Settings) -> &mut Option<SidebarWidth> {
        match self {
            Self::Navigation => &mut settings.navigation_width,
            Self::Notes => &mut settings.notes_width,
        }
    }
}

struct ResizeDrag {
    pane: SidebarPane,
    start: Pixels,
    start_width: Pixels,
    preview: Option<Pixels>,
    toggle_on_release: bool,
}

impl ResizeDrag {
    fn width_at(&self, x: Pixels, viewport: Pixels) -> Option<Pixels> {
        let delta = x - self.start;
        let width = self.pane.clamp(self.start_width + delta, viewport);
        (delta != px(0.) && width != self.start_width).then_some(width)
    }
}

#[derive(Default)]
pub(super) struct SidebarWidths {
    navigation: Option<SidebarWidth>,
    notes: Option<SidebarWidth>,
    drag: Option<ResizeDrag>,
}

impl SidebarWidths {
    pub(super) fn load(&mut self, settings: &Settings) {
        self.navigation = settings.navigation_width;
        self.notes = settings.notes_width;
    }

    pub(super) fn defer_toggle(&mut self) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        drag.toggle_on_release = !drag.toggle_on_release;
        true
    }

    pub(super) fn cancel(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(super) fn width(&self, pane: SidebarPane, viewport: Pixels) -> Pixels {
        let saved = match pane {
            SidebarPane::Navigation => self.navigation,
            SidebarPane::Notes => self.notes,
        };
        let width = self
            .drag
            .as_ref()
            .filter(|drag| drag.pane == pane)
            .and_then(|drag| drag.preview)
            .unwrap_or_else(|| match saved {
                Some(SidebarWidth::Percent(percent)) => viewport * (percent / 100.),
                Some(SidebarWidth::Pixels(width)) => px(width as f32),
                None => viewport * pane.fraction(),
            });
        pane.clamp(width, viewport)
    }
}

impl WritingWindow {
    pub(super) fn sidebar_divider(
        pane: SidebarPane,
        edge: Pixels,
        width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .absolute()
            .left(edge - HANDLE_WIDTH / 2.)
            .top_0()
            .h_full()
            .w(HANDLE_WIDTH)
            .block_mouse_except_scroll()
            .cursor_ew_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.sidebar_widths.drag = Some(ResizeDrag {
                        pane,
                        start: event.position.x,
                        start_width: width,
                        preview: None,
                        toggle_on_release: false,
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    pub(super) fn sidebar_resize_events(&self, cx: &Context<Self>) -> impl IntoElement {
        let resizing = self.sidebar_widths.drag.is_some();
        let resize = cx.listener(Self::move_sidebar_divider);
        let release = cx.listener(Self::release_sidebar_divider);
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                if resizing {
                    window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
                }
                window.on_mouse_event(move |event, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        resize(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        release(event, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn move_sidebar_divider(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &mut self.sidebar_widths.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.sidebar_widths.cancel();
            cx.notify();
            return;
        }
        let preview = drag.width_at(event.position.x, window.viewport_size().width);
        if drag.preview != preview {
            drag.preview = preview;
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn release_sidebar_divider(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.sidebar_widths.drag.take() else {
            return;
        };
        cx.stop_propagation();
        cx.notify();
        if drag.toggle_on_release {
            self.toggle_sidebar(window, cx);
        }
        let viewport = window.viewport_size().width;
        let Some(width) = drag.width_at(event.position.x, viewport) else {
            return;
        };
        if viewport <= px(0.) {
            return;
        }
        let width = SidebarWidth::Percent((width / viewport * 100_000.).round() / 1000.);
        let saved = match drag.pane {
            SidebarPane::Navigation => &mut self.sidebar_widths.navigation,
            SidebarPane::Notes => &mut self.sidebar_widths.notes,
        };
        if *saved == Some(width) {
            return;
        }
        *saved = Some(width);
        if let Some(path) = &self.settings_path
            && let Err(err) = Settings::update(path, |s| *drag.pane.setting(s) = Some(width))
        {
            eprintln!("Cannot save Noiets settings: {err}");
        }
    }
}
