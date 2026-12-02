use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Style, Window, div, fill, outline, point,
    prelude::*, px, relative, size,
};

use crate::{
    Editor,
    keys::KEY_CONTEXT,
    layout::{DecorationGeometry, Replacement},
};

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
        let chip_padding = self
            .theme
            .tag_chip
            .geometry
            .horizontal_padding
            .max(self.theme.inline_code_chip.horizontal_padding)
            .max(px(0.));
        let chip_viewport = Bounds::new(
            viewport.origin - point(chip_padding, px(0.)),
            size(
                viewport.size.width + chip_padding * 2.,
                viewport.size.height,
            ),
        )
        .intersect(&bounds);
        window.with_content_mask(
            Some(ContentMask {
                bounds: chip_viewport,
            }),
            |window| {
                for index in visible.clone() {
                    for ((color, radius), mut bounds) in self
                        .layout
                        .chips(index, self.scroll..self.scroll + viewport.size.height)
                    {
                        bounds.origin += origin;
                        let mut quad = fill(bounds, color);
                        quad.corner_radii = radius.into();
                        window.paint_quad(quad);
                    }
                }
            },
        );
        let mut failed_images = Vec::new();
        let replacement_viewport = self.replacement_viewport(viewport);
        window.with_content_mask(
            Some(ContentMask {
                bounds: replacement_viewport,
            }),
            |window| {
                for index in visible.clone() {
                    let block_origin = origin + point(px(0.), self.layout.top(index));
                    match &self.layout.block(index).replacement {
                        Some(Replacement::Grid(grid)) => grid.paint(block_origin, window, cx),
                        Some(Replacement::Image(image)) => {
                            failed_images.extend(image.paint(block_origin, window))
                        }
                        _ => {}
                    }
                }
            },
        );
        for index in visible {
            let clip = self.line_viewport(index, viewport);
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                if let Some((mut band, corners)) = self.layout.code_band(index, viewport.size.width)
                {
                    band.origin += origin;
                    let mut quad = fill(band, palette.code_background);
                    quad.corner_radii = corners;
                    window.paint_quad(quad);
                }
                if let Some(decoration) = self.layout.block_decoration(index, viewport.size.width) {
                    let quad = match decoration {
                        DecorationGeometry::Rule(mut bounds) => {
                            bounds.origin += origin;
                            fill(
                                bounds,
                                Hsla {
                                    a: 0.35,
                                    ..palette.muted
                                },
                            )
                        }
                        DecorationGeometry::Quote(mut bounds, radii) => {
                            bounds.origin += origin;
                            let mut quad = fill(
                                bounds,
                                Hsla {
                                    a: 0.5,
                                    ..palette.muted
                                },
                            );
                            quad.corner_radii = radii;
                            quad
                        }
                        DecorationGeometry::Marker {
                            mut bounds,
                            radius,
                            task,
                        } => {
                            bounds.origin += origin;
                            let mut quad = match task {
                                Some(false) => {
                                    let mut quad =
                                        outline(bounds, palette.primary, Default::default());
                                    quad.border_widths = px(1.5).into();
                                    quad
                                }
                                Some(true) => fill(bounds, palette.muted),
                                None => fill(bounds, palette.primary),
                            };
                            quad.corner_radii = radius.into();
                            quad
                        }
                    };
                    window.paint_quad(quad);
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
                if let Some(marked) = &marked {
                    for fragment in self.layout.fragments(buffer, index, marked.clone(), false) {
                        let underline = Bounds::new(
                            origin + point(fragment.left(), fragment.bottom() - px(2.)),
                            size(fragment.size.width, px(1.)),
                        );
                        window.paint_quad(fill(underline, palette.editor_text));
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
