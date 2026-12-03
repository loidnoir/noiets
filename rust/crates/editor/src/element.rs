use std::ops::Range;

use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, GlobalElementId, Hitbox, HitboxBehavior, ImageId, InspectorElementId, LayoutId,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, Style, UnderlineStyle, Window, div,
    fill, point, prelude::*, px, relative, size,
};

use crate::{
    Editor,
    elements::{self, chip, code_block},
    keys::KEY_CONTEXT,
    layout::Replacement,
};

const IME_UNDERLINE_BOTTOM_INSET: Pixels = px(2.);
const IME_UNDERLINE_THICKNESS: Pixels = px(1.);

struct EditorElement(Entity<Editor>);

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Hitbox> {
        self.0.update(cx, |editor, cx| {
            editor.update_bounds(bounds, window, cx);
            editor.load_images(window, cx);
            editor.link_hitboxes(window)
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        links: &mut Vec<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for link in links {
            window.set_cursor_style(CursorStyle::PointingHand, link);
        }
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        self.0
            .update(cx, |editor, cx| editor.paint(bounds, window, cx));

        let editor = self.0.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() && event.dragging() && editor.read(cx).dragging {
                editor.update(cx, |editor, cx| editor.drag_to(event.position, window, cx));
            }
        });
        let editor = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.capture() && event.button == MouseButton::Left {
                editor.update(cx, |editor, cx| {
                    editor.finish_link(event.position, cx);
                    editor.finish_drag(
                        event.position,
                        !bounds.contains(&event.position),
                        window,
                        cx,
                    );
                });
            }
        });
    }
}

impl Editor {
    fn link_hitboxes(&self, window: &mut Window) -> Vec<Hitbox> {
        let Some(viewport) = self.viewport() else {
            return Vec::new();
        };
        let origin = self.content_origin(viewport);
        let y = self.scroll..self.scroll + viewport.size.height;
        self.layout
            .intersecting_blocks(y.clone())
            .flat_map(|index| {
                let clip = self.line_viewport(index, viewport);
                self.layout
                    .links(index, y.clone())
                    .filter_map(move |(_, mut bounds)| {
                        bounds.origin += origin;
                        bounds.intersects(&clip).then(|| bounds.intersect(&clip))
                    })
            })
            .map(|bounds| window.insert_hitbox(bounds, HitboxBehavior::Normal))
            .collect()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let palette = self.palette();
        window.paint_quad(fill(bounds, palette.editor_background));
        let Some(viewport) = self.viewport() else {
            return;
        };
        let origin = self.content_origin(viewport);
        let buffer = self.core.buffer();
        let selection = self.core.selection().range();
        let marked = self.core.marked_range().map(|range| {
            let end = buffer.clip(range.end);
            let end = if end == range.end {
                end
            } else {
                buffer.next_grapheme_boundary(end)
            };
            buffer.clip(range.start)..end
        });
        let visible = self
            .layout
            .intersecting_blocks(self.scroll..self.scroll + viewport.size.height);
        self.paint_chips(
            visible.clone(),
            self.scroll..self.scroll + viewport.size.height,
            chip::viewport(viewport, bounds, &self.theme),
            origin,
            window,
        );
        let mut failed_images = self.paint_replacements(
            visible.clone(),
            self.replacement_viewport(viewport),
            origin,
            window,
            cx,
        );
        for index in visible {
            let clip = self.line_viewport(index, viewport);
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                if let Some((band, corners)) = self.layout.code_band(index, viewport.size.width) {
                    code_block::paint(band, corners, origin, palette.code_background, window);
                }
                if let Some(decoration) = self.layout.block_decoration(index, viewport.size.width) {
                    elements::paint_decoration(
                        decoration,
                        origin,
                        &palette,
                        &self.theme,
                        window,
                        cx,
                    );
                }
                let block = self.layout.block(index);
                let block_origin = origin + point(px(0.), self.layout.top(index));
                block.paint(block_origin, true, window, cx);
                if !selection.is_empty() {
                    for mut fragment in
                        self.layout
                            .fragments(buffer, index, selection.clone(), true)
                    {
                        fragment.origin += origin;
                        window.paint_quad(fill(fragment, palette.selection));
                    }
                }
                block.paint(block_origin, false, window, cx);
                block.paint_boxes(block_origin, window, &mut failed_images);
                if let Some(marked) = &marked {
                    for fragment in self.layout.fragments(buffer, index, marked.clone(), false) {
                        if block.has_underline {
                            let height = IME_UNDERLINE_THICKNESS * 3.;
                            let position =
                                origin + point(fragment.left(), fragment.bottom() - height);
                            if self.theme.underline.thickness > IME_UNDERLINE_THICKNESS {
                                window.paint_quad(fill(
                                    Bounds::new(position, size(fragment.size.width, height)),
                                    palette.editor_background,
                                ));
                            }
                            window.paint_underline(
                                position,
                                fragment.size.width,
                                &UnderlineStyle {
                                    color: Some(palette.editor_text),
                                    thickness: IME_UNDERLINE_THICKNESS,
                                    wavy: true,
                                },
                            );
                        } else {
                            let underline = Bounds::new(
                                origin
                                    + point(
                                        fragment.left(),
                                        fragment.bottom() - IME_UNDERLINE_BOTTOM_INSET,
                                    ),
                                size(fragment.size.width, IME_UNDERLINE_THICKNESS),
                            );
                            window.paint_quad(fill(underline, palette.editor_text));
                        }
                    }
                }
            });
        }
        if selection.is_empty()
            && self.caret_visible
            && self.focus.is_focused(window)
            && window.is_window_active()
        {
            let clip = self.line_viewport(buffer.offset_to_point(selection.start).line, viewport);
            let mut bounds = self.caret_bounds();
            bounds.origin += origin;
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                window.paint_quad(fill(bounds, palette.caret));
            });
        }
        for id in failed_images {
            self.image_paint_failed(id, cx);
        }
    }

    fn paint_chips(
        &self,
        visible: Range<usize>,
        y: Range<Pixels>,
        clip: Bounds<Pixels>,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for index in visible {
                for ((color, radius), bounds) in self.layout.chips(index, y.clone()) {
                    chip::paint(bounds, origin, color, radius, window);
                }
            }
        });
    }

    fn paint_replacements(
        &self,
        visible: Range<usize>,
        clip: Bounds<Pixels>,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<ImageId> {
        let mut failed_images = Vec::new();
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for index in visible {
                let block_origin = origin + point(px(0.), self.layout.top(index));
                match &self.layout.block(index).replacement {
                    Some(Replacement::Grid(grid)) => grid.paint(block_origin, window, cx),
                    Some(Replacement::Canvas(canvas)) => {
                        failed_images.extend(canvas.paint(block_origin, self.palette(), window));
                    }
                    Some(Replacement::Image(image) | Replacement::GeneratedImage(image)) => {
                        failed_images.extend(image.paint(block_origin, window))
                    }
                    None | Some(Replacement::TableDelimiter | Replacement::FencePadding { .. }) => {
                    }
                }
            }
        });
        failed_images
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_window(window, cx);
        div()
            .size_full()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::navigate))
            .on_action(cx.listener(Self::edit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(Self::scroll))
            .child(EditorElement(cx.entity()))
    }
}
