mod display_map;
mod document;
mod element;
mod elements;
mod fonts;
mod input;
mod keys;
mod layout;
mod presentation;
mod preview;
#[cfg(test)]
mod replacement_tests;
mod shaped;
#[cfg(test)]
mod tests;
mod theme;

use std::{sync::Arc, time::Duration};

use editor_core::{EditorCore, Selection};
use gpui::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Hsla, MouseDownEvent, Pixels,
    Point, ScrollEvent, Subscription, Task, TextSystem, Window, WindowAppearance, point, px, size,
};

pub use elements::image::{ImageAppearance, ImageResolver, ImageSource};
pub use elements::{
    blockquote::QuoteAppearance,
    code_block::CodeBlockAppearance,
    inline_code::ChipAppearance,
    list::ListAppearance,
    strikethrough::StrikethroughAppearance,
    table::TableAppearance,
    tag::{TagChipAppearance, TagColourStore},
    thematic_break::RuleAppearance,
};
pub use fonts::{EditorFonts, FontRole, HeadingRole};
pub use preview::{EditorEvent, LinkKind, PreviewOptions};
pub use theme::{EditorPalette, EditorTheme};

pub type TagColourProvider = Box<dyn Fn(&str) -> Hsla>;

use layout::{Affinity, Hit, LayoutCache, LayoutStyle};

pub fn init(cx: &mut App) {
    fonts::register(cx.text_system());
    keys::init(cx);
}

pub struct Editor {
    core: EditorCore,
    theme: EditorTheme,
    preview_options: PreviewOptions,
    tag_colour_provider: Option<TagColourProvider>,
    pending_link: Option<(usize, preview::Link)>,
    images: elements::image::Images,
    pending_images: Vec<String>,
    appearance: WindowAppearance,
    line_height: Pixels,
    focus: FocusHandle,
    layout: LayoutCache,
    bounds: Option<Bounds<Pixels>>,
    scroll: Pixels,
    affinity: Affinity,
    goal_x: Option<Pixels>,
    dragging: bool,
    caret_visible: bool,
    blink: Task<()>,
    window_subscriptions: Option<[Subscription; 4]>,
}

impl Editor {
    pub fn new(text: &str, theme: EditorTheme, cx: &mut Context<Self>) -> Self {
        let line_height = theme.body_line_height(cx.text_system());
        cx.on_release(|editor, cx| {
            editor.images.clear();
            editor.images.release(None, cx);
        })
        .detach();
        Self {
            core: EditorCore::new(text),
            theme,
            preview_options: PreviewOptions::default(),
            tag_colour_provider: None,
            pending_link: None,
            images: Default::default(),
            pending_images: Vec::new(),
            appearance: cx.window_appearance(),
            line_height,
            focus: cx.focus_handle(),
            layout: LayoutCache::default(),
            bounds: None,
            scroll: px(0.),
            affinity: Affinity::default(),
            goal_x: None,
            dragging: false,
            caret_visible: true,
            blink: Task::ready(()),
            window_subscriptions: None,
        }
    }

    pub fn text(&self) -> String {
        self.core.buffer().text()
    }

    pub fn core(&self) -> &EditorCore {
        &self.core
    }

    pub fn theme(&self) -> &EditorTheme {
        &self.theme
    }

    pub fn palette(&self) -> EditorPalette {
        self.theme.palette(self.appearance)
    }

    pub fn set_theme(&mut self, theme: EditorTheme, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.line_height = theme.body_line_height(cx.text_system());
            self.theme = theme;
            self.layout.invalidate();
            self.goal_x = None;
            self.affinity = Affinity::default();
            cx.notify();
        }
    }

    pub fn preview_options(&self) -> PreviewOptions {
        self.preview_options
    }

    pub fn set_preview_options(&mut self, options: PreviewOptions, cx: &mut Context<Self>) {
        if self.preview_options != options {
            self.preview_options = options;
            self.goal_x = None;
            self.affinity = Affinity::default();
            self.sync_layout(cx.text_system());
            cx.notify();
        }
    }

    pub fn set_tag_colour_provider(
        &mut self,
        provider: Option<TagColourProvider>,
        cx: &mut Context<Self>,
    ) {
        self.tag_colour_provider = provider;
        self.layout.invalidate_all_blocks();
        cx.notify();
    }

    fn resolve_appearance(&mut self, appearance: WindowAppearance, cx: &mut Context<Self>) {
        let previous = self.palette();
        self.appearance = appearance;
        let palette = self.palette();
        if palette != previous {
            self.layout.invalidate_all_blocks();
            cx.notify();
        }
    }

    fn observe_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window_subscriptions.is_none() {
            self.resolve_appearance(window.appearance(), cx);
            self.window_subscriptions = Some([
                cx.on_focus(&self.focus, window, Self::reset_blink),
                cx.on_blur(&self.focus, window, |editor, window, cx| {
                    editor.dragging = false;
                    editor.layout.freeze_active = false;
                    editor.pending_link = None;
                    editor.core.break_undo_group();
                    editor.reset_blink(window, cx);
                }),
                cx.observe_window_activation(window, Self::reset_blink),
                cx.observe_window_appearance(window, |editor, window, cx| {
                    editor.resolve_appearance(window.appearance(), cx);
                }),
            ]);
            self.reset_blink(window, cx);
        }
    }

    fn reset_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink = if self.focus.is_focused(window) && window.is_window_active() {
            cx.spawn(async move |editor, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    if editor
                        .update(cx, |editor, cx| {
                            editor.caret_visible = !editor.caret_visible;
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
        } else {
            Task::ready(())
        };
        cx.notify();
    }

    fn viewport(&self) -> Option<Bounds<Pixels>> {
        self.bounds.map(|bounds| self.content_bounds(bounds))
    }

    fn content_bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let container = self.container_bounds(bounds);
        let padding = px(5.).min(container.size.width / 2.);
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

    fn replacement_viewport(&self, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        self.bounds.map_or(viewport, |bounds| {
            Bounds::new(
                point(bounds.left(), viewport.top()),
                size(bounds.size.width, viewport.size.height),
            )
        })
    }

    fn line_viewport(&self, index: usize, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        if matches!(
            self.layout.block(index).replacement,
            Some(layout::Replacement::Grid(_))
        ) {
            self.replacement_viewport(viewport)
        } else {
            viewport
        }
    }

    fn content_origin(&self, viewport: Bounds<Pixels>) -> Point<Pixels> {
        viewport.origin - point(px(0.), self.scroll)
    }

    fn wrap_width(viewport: Bounds<Pixels>) -> Pixels {
        viewport.size.width.max(px(1.))
    }

    fn update_bounds(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &App) {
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

    fn sync_layout(&mut self, text_system: &Arc<TextSystem>) {
        if let Some(viewport) = self.viewport() {
            let width = Self::wrap_width(viewport);
            if self.layout.width_changed(width) {
                self.goal_x = None;
            }
            let anchor = if !self.dragging
                && !self.pending_images.is_empty()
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
            if !self.dragging {
                for reference in self.pending_images.drain(..) {
                    self.layout.image_loaded(&reference);
                }
            }
            let palette = self.palette();
            let updated = self.layout.sync(
                &mut self.core,
                width,
                LayoutStyle {
                    theme: &self.theme,
                    palette,
                    options: self.preview_options,
                    tag_colours: self.tag_colour_provider.as_ref(),
                    images: &self.images,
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

    fn head(&self) -> Hit {
        Hit {
            offset: self.core.selection().head,
            affinity: self.affinity,
        }
    }

    fn caret_bounds(&self) -> Bounds<Pixels> {
        self.layout.caret_bounds(self.core.buffer(), self.head())
    }

    fn reveal_caret(&mut self) {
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

    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut EditorCore),
    ) {
        self.change_with_layout(window, cx, |core, _| apply(core));
    }

    fn change_with_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut EditorCore, &LayoutCache),
    ) {
        let previous = (self.core.version(), self.core.marked_range());
        self.dragging = false;
        self.layout.freeze_active = false;
        apply(&mut self.core, &self.layout);
        self.affinity = Affinity::default();
        self.goal_x = None;
        self.sync_layout(cx.text_system());
        self.reveal_caret();
        if previous != (self.core.version(), self.core.marked_range()) {
            window.notify_text_input_changed(&self.focus);
        } else {
            window.notify_text_selection_changed(&self.focus);
        }
        self.reset_blink(window, cx);
    }

    fn place(
        &mut self,
        hit: Hit,
        extend: bool,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_marked = self.core.marked_range().is_some();
        let active = self.layout.active_lines().clone();
        self.affinity = hit.affinity;
        self.core.break_undo_group();
        if extend {
            self.core.select_to(hit.offset);
        } else {
            self.core.set_selection(Selection {
                anchor: hit.offset,
                head: hit.offset,
            });
        }
        self.sync_layout(cx.text_system());
        let switched = self.layout.active_lines() != &active;
        if switched {
            self.affinity = Affinity::default();
        }
        if reveal || (switched && !extend) {
            self.reveal_caret();
        }
        if was_marked {
            window.notify_text_input_changed(&self.focus);
        } else {
            window.notify_text_selection_changed(&self.focus);
        }
        self.reset_blink(window, cx);
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    fn finish_drag(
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

    fn finish_link(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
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

    fn drag_to(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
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

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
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

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
