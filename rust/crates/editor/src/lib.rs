mod display_map;
mod document;
mod editing;
mod element;
mod elements;
mod fonts;
mod input;
mod keys;
mod layout;
mod pointer;
mod presentation;
mod preview;
mod shaped;
mod theme;
mod viewport;

use std::{collections::HashSet, sync::Arc, time::Duration};

use editor_core::{EditorCore, Selection};
use gpui::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Hsla, Pixels, Subscription, Task,
    Window, WindowAppearance, px,
};

pub use elements::image::{ImageAppearance, ImageResolver, ImageSource};
pub use elements::{
    blockquote::QuoteAppearance,
    chip::ChipAppearance,
    code_block::CodeBlockAppearance,
    heading::HeadingAppearance,
    list::ListAppearance,
    math::MathAppearance,
    mermaid::MermaidAppearance,
    paragraph::ParagraphAppearance,
    strikethrough::StrikethroughAppearance,
    table::TableAppearance,
    tag::{TagChipAppearance, TagColourStore},
    task::TaskAppearance,
    thematic_break::RuleAppearance,
    underline::UnderlineAppearance,
};
pub use fonts::{EditorFonts, FontRole, HeadingRole};
pub use preview::{EditorEvent, LinkKind, PreviewOptions};
pub use theme::{EditorPalette, EditorTheme};

const CARET_BLINK_INTERVAL: Duration = Duration::from_millis(500);

pub type TagColourProvider = Box<dyn Fn(&str) -> Hsla>;

use layout::{Affinity, Hit, LayoutCache};

pub fn init(cx: &mut App) {
    fonts::register(cx.text_system());
    keys::init(cx);
}

struct MarkerTextSystem(Arc<dyn gpui::PlatformTextSystem>);
impl gpui::Global for MarkerTextSystem {}

pub fn init_with_text_system(cx: &mut App, text_system: Arc<dyn gpui::PlatformTextSystem>) {
    init(cx);
    cx.set_global(MarkerTextSystem(text_system));
}

pub struct Editor {
    core: EditorCore,
    marker_text_system: Option<Arc<dyn gpui::PlatformTextSystem>>,
    theme: EditorTheme,
    preview_options: PreviewOptions,
    tag_colour_provider: Option<TagColourProvider>,
    pending_link: Option<(usize, preview::Link)>,
    images: elements::image::Images,
    pending_images: Vec<String>,
    pending_generated: HashSet<elements::generated::GeneratedKey>,
    scale: f32,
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
            editor.images.clear_all();
            editor.images.release(None, cx);
        })
        .detach();
        Self {
            core: EditorCore::new(text),
            marker_text_system: cx
                .try_global::<MarkerTextSystem>()
                .map(|system| system.0.clone()),
            theme,
            preview_options: PreviewOptions::default(),
            tag_colour_provider: None,
            pending_link: None,
            images: Default::default(),
            pending_images: Vec::new(),
            pending_generated: HashSet::new(),
            scale: 1.,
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
                    cx.background_executor().timer(CARET_BLINK_INTERVAL).await;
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
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod tests;
