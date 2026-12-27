use std::{borrow::Cow, ops::Range};

use gpui::{
    Action, App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, ShapedLine, SharedString, Subscription,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, canvas, div, fill, font, point,
    prelude::*, px, rgb, size,
};
use noiets_editor::theme::{PROSE, Palette};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

const KEY_CONTEXT: &str = "NoietsField";
const CARET_WIDTH: Pixels = px(1.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldEvent {
    Changed,
    Submit,
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Action)]
#[action(namespace = noiets_field, no_json, no_register)]
enum Command {
    Move(Motion, bool),
    Delete(Motion),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Submit,
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

pub(crate) struct Field {
    focus: FocusHandle,
    placeholder: SharedString,
    font_size: Pixels,
    content: SharedString,
    selection: (usize, usize),
    preedit: Option<Preedit>,
    geometry: Option<Geometry>,
    dragging: bool,
    blur: Option<Subscription>,
}

struct Preedit {
    original: SharedString,
    selection: (usize, usize),
    marked: Range<usize>,
}

struct Geometry {
    line: ShapedLine,
    viewport: Bounds<Pixels>,
    row: Bounds<Pixels>,
    scroll: Pixels,
}

impl Geometry {
    fn x(&self, offset: usize) -> Pixels {
        self.row.left() + self.line.x_for_index(offset)
    }

    fn rect(&self, range: Range<usize>) -> Bounds<Pixels> {
        let a = self.x(range.start);
        let b = self.x(range.end);
        Bounds::from_corners(
            point(a.min(b), self.row.top()),
            point(a.max(b), self.row.bottom()),
        )
    }

    fn index(&self, position: Point<Pixels>) -> usize {
        self.line.closest_index_for_x(position.x - self.row.left())
    }
}

impl Field {
    pub(crate) fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            placeholder: placeholder.into(),
            font_size: px(13.),
            content: "".into(),
            selection: (0, 0),
            preedit: None,
            geometry: None,
            dragging: false,
            blur: None,
        }
    }

    pub(crate) fn with_font_size(mut self, size: Pixels) -> Self {
        self.font_size = size;
        self
    }

    pub(crate) fn bind_keys(cx: &mut App) {
        use Command::*;
        use Motion::*;
        let key = |name: &'static str, command| KeyBinding::new(name, command, Some(KEY_CONTEXT));
        let mac = cfg!(target_os = "macos");
        cx.bind_keys([
            key("backspace", Delete(Left)),
            key("delete", Delete(Right)),
            key("ctrl-backspace", Delete(WordLeft)),
            key("ctrl-delete", Delete(WordRight)),
            key(if mac { "cmd-a" } else { "ctrl-a" }, SelectAll),
            key(if mac { "cmd-c" } else { "ctrl-c" }, Copy),
            key(if mac { "cmd-x" } else { "ctrl-x" }, Cut),
            key(if mac { "cmd-v" } else { "ctrl-v" }, Paste),
            key("enter", Submit),
            key("escape", Cancel),
        ]);
        if mac {
            cx.bind_keys([
                key("alt-backspace", Delete(WordLeft)),
                key("alt-delete", Delete(WordRight)),
                key("cmd-backspace", Delete(Start)),
                key("cmd-delete", Delete(End)),
            ]);
        }
        cx.bind_keys(
            [
                ("left", "shift-left", Left),
                ("right", "shift-right", Right),
                ("home", "shift-home", Start),
                ("end", "shift-end", End),
                ("ctrl-left", "ctrl-shift-left", WordLeft),
                ("ctrl-right", "ctrl-shift-right", WordRight),
                ("ctrl-up", "ctrl-shift-up", Start),
                ("ctrl-down", "ctrl-shift-down", End),
                ("ctrl-home", "ctrl-shift-home", Start),
                ("ctrl-end", "ctrl-shift-end", End),
            ]
            .into_iter()
            .chain(
                mac.then_some([
                    ("alt-left", "alt-shift-left", WordLeft),
                    ("alt-right", "alt-shift-right", WordRight),
                    ("cmd-left", "cmd-shift-left", Start),
                    ("cmd-right", "cmd-shift-right", End),
                    ("cmd-up", "cmd-shift-up", Start),
                    ("cmd-down", "cmd-shift-down", End),
                    ("cmd-home", "cmd-shift-home", Start),
                    ("cmd-end", "cmd-shift-end", End),
                ])
                .into_iter()
                .flatten(),
            )
            .flat_map(|(plain, shifted, motion)| {
                [
                    key(plain, Move(motion, false)),
                    key(shifted, Move(motion, true)),
                ]
            }),
        );
    }

    pub(crate) fn text(&self) -> &str {
        self.preedit
            .as_ref()
            .map_or(&self.content, |edit| &edit.original)
    }

    pub(crate) fn is_composing(&self) -> bool {
        self.preedit.is_some()
    }

    pub(crate) fn completion_caret(&self) -> Option<usize> {
        (!self.is_composing() && self.selection.0 == self.selection.1).then_some(self.selection.1)
    }

    pub(crate) fn replace_completion(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, text, window, cx);
    }

    pub(crate) fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = single_line(text);
        if self.content.as_ref() == text && self.preedit.is_none() {
            return;
        }
        self.content = text.as_ref().into();
        self.selection = (text.len(), text.len());
        self.preedit = None;
        cx.notify();
    }

    fn selected(&self) -> Range<usize> {
        let (anchor, caret) = self.selection;
        anchor.min(caret)..anchor.max(caret)
    }

    fn select(&mut self, anchor: usize, caret: usize, window: &Window, cx: &mut Context<Self>) {
        self.selection = (anchor, caret);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn step(&self, offset: usize, left: bool) -> usize {
        let mut cursor = GraphemeCursor::new(offset, self.content.len(), true);
        if left {
            cursor
                .prev_boundary(&self.content, 0)
                .ok()
                .flatten()
                .unwrap_or(0)
        } else {
            cursor
                .next_boundary(&self.content, 0)
                .ok()
                .flatten()
                .unwrap_or(self.content.len())
        }
    }

    fn target(&self, offset: usize, motion: Motion) -> usize {
        let target = match motion {
            Motion::Left => return self.step(offset, true),
            Motion::Right => return self.step(offset, false),
            Motion::Start => return 0,
            Motion::End => return self.content.len(),
            Motion::WordLeft => self
                .content
                .unicode_word_indices()
                .rev()
                .map(|(start, _)| start)
                .find(|&start| start < offset)
                .unwrap_or(0),
            Motion::WordRight => self
                .content
                .unicode_word_indices()
                .map(|(start, word)| start + word.len())
                .find(|&end| end > offset)
                .unwrap_or(self.content.len()),
        };
        if GraphemeCursor::new(target, self.content.len(), true)
            .is_boundary(&self.content, 0)
            .unwrap_or(true)
        {
            target
        } else {
            self.step(target, motion == Motion::WordLeft)
        }
    }

    fn replace_display(&mut self, range: Range<usize>, text: &str) {
        self.content = format!(
            "{}{text}{}",
            &self.content[..range.start],
            &self.content[range.end..]
        )
        .into();
        let end = range.start + text.len();
        self.selection = (end, end);
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let original = self
            .preedit
            .take()
            .map_or_else(|| self.content.clone(), |edit| edit.original);
        self.replace_display(range, &single_line(text));
        self.text_updated(original != self.content, window, cx);
    }

    fn finish_preedit(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.preedit.take() {
            self.text_updated(self.content != edit.original, window, cx);
        }
    }

    fn cancel_preedit(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.preedit.take() {
            self.content = edit.original;
            self.selection = edit.selection;
            self.text_updated(false, window, cx);
        }
    }

    pub(crate) fn submit(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.preedit.is_some() {
            self.finish_preedit(window, cx);
        } else {
            cx.emit(FieldEvent::Submit);
        }
    }

    fn text_updated(&self, changed: bool, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        if changed {
            cx.emit(FieldEvent::Changed);
        }
        cx.notify();
    }

    fn command(&mut self, command: &Command, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected();
        let (anchor, caret) = self.selection;
        match *command {
            Command::Move(motion, extend) => {
                let collapse = !extend && !selected.is_empty();
                let target = match motion {
                    Motion::Left if collapse => selected.start,
                    Motion::Right if collapse => selected.end,
                    _ => self.target(caret, motion),
                };
                self.finish_preedit(window, cx);
                self.select(if extend { anchor } else { target }, target, window, cx);
            }
            Command::Delete(motion) => {
                let range = if selected.is_empty() {
                    let target = self.target(caret, motion);
                    target.min(caret)..target.max(caret)
                } else {
                    selected
                };
                if !range.is_empty() {
                    self.replace(range, "", window, cx);
                }
            }
            Command::SelectAll => {
                self.finish_preedit(window, cx);
                self.select(0, self.content.len(), window, cx);
            }
            Command::Copy | Command::Cut if !selected.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.content[selected.clone()].into(),
                ));
                if *command == Command::Cut {
                    self.replace(selected, "", window, cx);
                }
            }
            Command::Copy | Command::Cut => {}
            Command::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace(selected, &text, window, cx);
                }
            }
            Command::Submit => self.submit(window, cx),
            Command::Cancel if self.preedit.is_some() => self.cancel_preedit(window, cx),
            Command::Cancel => cx.emit(FieldEvent::Cancel),
        }
    }

    fn mouse_index(&self, point: Point<Pixels>) -> usize {
        let Some(geometry) = self
            .geometry
            .as_ref()
            .filter(|g| g.line.text == self.content)
        else {
            return self.selection.1;
        };
        let index = geometry.index(point);
        let mut cursor = GraphemeCursor::new(index, self.content.len(), true);
        if cursor.is_boundary(&self.content, 0).unwrap_or(true) {
            return index;
        }
        let start = self.step(index, true);
        let end = self.step(index, false);
        if (point.x - geometry.x(start)).abs() < (point.x - geometry.x(end)).abs() {
            start
        } else {
            end
        }
    }

    fn shape(&self, viewport: Bounds<Pixels>, window: &mut Window, palette: Palette) -> Geometry {
        let placeholder = self.content.is_empty();
        let text = if placeholder {
            &self.placeholder
        } else {
            &self.content
        };
        let run = TextRun {
            len: text.len(),
            font: font(PROSE),
            color: rgb(if placeholder {
                palette.muted
            } else {
                palette.text
            })
            .into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked) = self.preedit.as_ref().map(|edit| &edit.marked) {
            vec![
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.len(),
                    underline: Some(UnderlineStyle {
                        thickness: CARET_WIDTH,
                        ..Default::default()
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: text.len() - marked.end,
                    ..run
                },
            ]
        } else {
            vec![run]
        };
        let line = window
            .text_system()
            .shape_line(text.clone(), self.font_size, &runs, None);
        let width = (viewport.size.width - CARET_WIDTH).max(px(0.));
        let max_scroll = if placeholder {
            px(0.)
        } else {
            (line.width - width).max(px(0.))
        };
        let caret = line.x_for_index(self.selection.1);
        let scroll = self
            .geometry
            .as_ref()
            .map_or(px(0.), |g| g.scroll)
            .min(caret)
            .max(caret - width)
            .clamp(px(0.), max_scroll);
        let height = px(18.);
        let row = Bounds::new(
            point(
                viewport.left() - scroll,
                viewport.top() + (viewport.size.height - height) / 2.,
            ),
            size(line.width, height),
        );
        Geometry {
            line,
            viewport,
            row,
            scroll,
        }
    }
}

impl EventEmitter<FieldEvent> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.blur.get_or_insert_with(|| {
            cx.on_blur(&self.focus, window, |this, window, cx| {
                this.dragging = false;
                this.finish_preedit(window, cx);
            })
        });
        let palette = Palette::current(window, cx);
        let field = cx.entity();
        let paint_field = field.clone();
        div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::command))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    window.request_virtual_keyboard();
                    this.dragging = true;
                    this.finish_preedit(window, cx);
                    let head = this.mouse_index(event.position);
                    let anchor = if event.modifiers.shift {
                        this.selection.0
                    } else {
                        head
                    };
                    this.select(anchor, head, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.dragging && event.pressed_button == Some(MouseButton::Left) {
                    this.select(
                        this.selection.0,
                        this.mouse_index(event.position),
                        window,
                        cx,
                    );
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .child(
                canvas(
                    move |bounds, window, cx| field.read(cx).shape(bounds, window, palette),
                    move |bounds, geometry, window, cx| {
                        let field = paint_field.read(cx);
                        let focus = field.focus.clone();
                        let focused = focus.is_focused(window);
                        let selected = field.selected();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, paint_field.clone()),
                            cx,
                        );
                        if focused && !selected.is_empty() {
                            window.paint_quad(fill(
                                geometry.rect(selected.clone()),
                                rgb(palette.selection),
                            ));
                        }
                        let _ = geometry.line.paint(
                            geometry.row.origin,
                            geometry.row.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        if focused && selected.is_empty() {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(geometry.x(selected.start), geometry.row.top()),
                                    size(CARET_WIDTH, geometry.row.size.height),
                                ),
                                rgb(palette.text),
                            ));
                        }
                        paint_field.update(cx, |field, _| field.geometry = Some(geometry));
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = from_utf16(&self.content, range);
        *actual = Some(to_utf16(&self.content, range.clone()));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: to_utf16(&self.content, self.selected()),
            reversed: self.selection.0 > self.selection.1,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = from_utf16(&self.content, range);
        self.select(range.start, range.end, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.preedit
            .as_ref()
            .map(|edit| to_utf16(&self.content, edit.marked.clone()))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_preedit(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.preedit.as_ref().map(|edit| edit.marked.clone());
        let explicit = range.map(|range| from_utf16(&self.content, range));
        let range = if cfg!(target_os = "macos") {
            marked.or(explicit)
        } else {
            explicit.or(marked)
        };
        self.replace(range.unwrap_or_else(|| self.selected()), text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            self.cancel_preedit(window, cx);
            return;
        }
        let range = range
            .map(|range| {
                let base = if cfg!(target_os = "macos") {
                    self.preedit.as_ref().map_or(0, |edit| {
                        self.content[..edit.marked.start].encode_utf16().count()
                    })
                } else {
                    0
                };
                from_utf16(
                    &self.content,
                    base.saturating_add(range.start)..base.saturating_add(range.end),
                )
            })
            .or_else(|| self.preedit.as_ref().map(|edit| edit.marked.clone()))
            .unwrap_or_else(|| self.selected());
        let normalized = single_line(text);
        let start = range.start;
        let marked = start..start + normalized.len();
        self.preedit
            .get_or_insert_with(|| Preedit {
                original: self.content.clone(),
                selection: self.selection,
                marked: 0..0,
            })
            .marked = marked;
        self.replace_display(range, &normalized);
        if let Some(selection) = selection {
            let range = from_utf16(text, selection);
            self.selection = (
                start + single_line(&text[..range.start]).len(),
                start + single_line(&text[..range.end]).len(),
            );
        }
        self.text_updated(false, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let g = self.geometry.as_ref()?;
        if !self.content.is_empty() && g.line.text != self.content {
            return None;
        }
        let rect = g.rect(from_utf16(&self.content, range));
        let clamp = |x| gpui::Pixels::clamp(x, g.viewport.left(), g.viewport.right());
        Some(Bounds::from_corners(
            point(clamp(rect.left()), rect.top()),
            point(clamp(rect.right()), rect.bottom()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.geometry.as_ref()?.viewport.localize(&point)?;
        Some(
            self.content[..self.mouse_index(point)]
                .encode_utf16()
                .count(),
        )
    }
}

pub(crate) fn single_line(text: &str) -> Cow<'_, str> {
    let breaks = ['\r', '\n', '\u{85}', '\u{2028}', '\u{2029}'];
    if text.contains(breaks) {
        Cow::Owned(text.replace("\r\n", "\n").replace(breaks, " "))
    } else {
        Cow::Borrowed(text)
    }
}

fn to_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].encode_utf16().count();
    start..start + text[range].encode_utf16().count()
}

fn from_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let mut units = 0;
    let mut start = None;
    for (offset, ch) in text.char_indices() {
        if units >= range.end {
            return start.unwrap_or(offset)..offset;
        }
        units += ch.len_utf16();
        if start.is_none() && units > range.start {
            if range.is_empty() {
                return offset..offset;
            }
            start = Some(offset);
        }
    }
    start.unwrap_or(text.len())..text.len()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use gpui::{AppContext, HeadlessAppContext, Keystroke, NoopTextSystem, WindowHandle};
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    fn with_field(
        run: impl FnOnce(&mut HeadlessAppContext, WindowHandle<Field>) -> gpui::Result<()>,
    ) -> gpui::Result<Vec<FieldEvent>> {
        let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
        app.update(Field::bind_keys);
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = events.clone();
        let field = app.open_window(size(px(200.), px(28.)), move |window, cx| {
            let field = cx.new(|cx| Field::new("Filter notes", cx));
            field.read(cx).focus_handle(cx).focus(window, cx);
            cx.subscribe(&field, move |_, event: &FieldEvent, _| {
                log.borrow_mut().push(*event);
            })
            .detach();
            field
        })?;
        run(&mut app, field)?;
        Ok(events.take())
    }

    fn press(
        app: &mut HeadlessAppContext,
        field: WindowHandle<Field>,
        key: &'static str,
    ) -> gpui::Result<()> {
        app.update_window(field.into(), |_, window, cx| {
            assert!(
                window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                "{key} was not handled"
            );
        })
    }

    #[test]
    fn field_keys_edit_graphemes_and_emit_only_on_user_changes() -> gpui::Result<()> {
        let events = with_field(|app, field| {
            field.update(app, |field, _, cx| field.set_text("a\r\ne\u{301}👩‍💻", cx))?;
            press(app, field, "backspace")?;
            field.update(app, |field, _, _| assert_eq!(field.text(), "a e\u{301}"))?;
            press(app, field, "backspace")?;
            field.update(app, |field, _, _| assert_eq!(field.text(), "a "))?;
            press(app, field, "cmd-a")?;
            press(app, field, "backspace")?;
            press(app, field, "backspace")?;
            press(app, field, "enter")?;
            press(app, field, "escape")?;
            field.update(app, |field, _, _| assert_eq!(field.text(), ""))
        })?;
        use FieldEvent::*;
        assert_eq!(events, [Changed, Changed, Changed, Submit, Cancel]);
        Ok(())
    }

    #[test]
    fn navigation_preserves_the_selection_anchor_without_emitting_changes() -> gpui::Result<()> {
        let text = "a\u{301} 👩‍💻 猫 dog";
        let first_end = "a\u{301}".len();
        let dog = text.find("dog").unwrap();
        let cat = text.find('猫').unwrap();
        let cat_end = cat + '猫'.len_utf8();
        let end = text.len();
        let events = with_field(|app, field| {
            field.update(app, |field, _, cx| field.set_text(text, cx))?;
            for (key, selection) in [
                ("ctrl-left", (dog, dog)),
                ("ctrl-shift-left", (dog, cat)),
                ("alt-shift-right", (dog, cat_end)),
                ("ctrl-shift-right", (dog, end)),
                ("left", (dog, dog)),
                ("alt-left", (cat, cat)),
                ("alt-right", (cat_end, cat_end)),
                ("cmd-shift-left", (cat_end, 0)),
                ("cmd-shift-right", (cat_end, end)),
                ("ctrl-up", (0, 0)),
                ("ctrl-shift-down", (0, end)),
                ("cmd-shift-up", (0, 0)),
                ("cmd-down", (end, end)),
                ("ctrl-shift-up", (end, 0)),
                ("home", (0, 0)),
                ("ctrl-right", (first_end, first_end)),
                ("shift-end", (first_end, end)),
                ("shift-home", (first_end, 0)),
                ("end", (end, end)),
            ] {
                press(app, field, key)?;
                field.update(app, |field, _, _| {
                    assert_eq!(field.selection, selection, "{key}");
                    assert_eq!(field.text(), text, "{key}");
                })?;
            }
            Ok(())
        })?;
        assert!(events.is_empty());
        Ok(())
    }

    #[test]
    fn modified_deletion_removes_words_boundaries_or_the_selection() -> gpui::Result<()> {
        let text = "a\u{301} 猫 dog";
        let events = with_field(|app, field| {
            field.update(app, |field, _, cx| field.set_text(text, cx))?;
            for (key, remaining) in [
                ("ctrl-backspace", "a\u{301} 猫 "),
                ("alt-backspace", "a\u{301} "),
                ("cmd-backspace", ""),
                ("cmd-backspace", ""),
            ] {
                press(app, field, key)?;
                field.update(app, |field, _, _| {
                    assert_eq!(field.text(), remaining, "{key}")
                })?;
            }
            field.update(app, |field, _, cx| field.set_text(text, cx))?;
            press(app, field, "cmd-left")?;
            for (key, remaining) in [
                ("ctrl-delete", " 猫 dog"),
                ("alt-delete", " dog"),
                ("cmd-delete", ""),
                ("cmd-delete", ""),
            ] {
                press(app, field, key)?;
                field.update(app, |field, _, _| {
                    assert_eq!(field.text(), remaining, "{key}")
                })?;
            }
            field.update(app, |field, _, cx| field.set_text(text, cx))?;
            press(app, field, "alt-left")?;
            press(app, field, "shift-left")?;
            press(app, field, "cmd-backspace")?;
            field.update(app, |field, _, _| {
                assert_eq!(field.text(), "a\u{301} 猫dog")
            })
        })?;
        assert_eq!(events, [FieldEvent::Changed; 7]);
        Ok(())
    }

    #[test]
    fn clipboard_and_typing_replace_the_selection() -> gpui::Result<()> {
        let events = with_field(|app, field| {
            app.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("猫\r\ndog".into())));
            press(app, field, "cmd-v")?;
            field.update(app, |field, _, _| assert_eq!(field.text(), "猫 dog"))?;
            press(app, field, "shift-left")?;
            press(app, field, "cmd-c")?;
            app.update(|cx| {
                assert_eq!(
                    cx.read_from_clipboard()
                        .and_then(|item| item.text())
                        .as_deref(),
                    Some("g")
                );
            });
            press(app, field, "t")?;
            field.update(app, |field, _, _| assert_eq!(field.text(), "猫 dot"))
        })?;
        assert_eq!(events, [FieldEvent::Changed, FieldEvent::Changed]);
        Ok(())
    }

    #[test]
    fn ime_replaces_a_utf16_selection_and_reports_only_the_commit() -> gpui::Result<()> {
        let events = with_field(|app, field| {
            field.update(app, |field, window, cx| {
                field.set_text("a🙂z", cx);
                let mut actual = None;
                assert_eq!(
                    field
                        .text_for_range(2..3, &mut actual, window, cx)
                        .as_deref(),
                    Some("🙂")
                );
                assert_eq!(actual, Some(1..3));
                field.set_selected_text_range(1..3, window, cx);
                field.replace_and_mark_text_in_range(None, "あ🙂", Some(1..3), window, cx);
                assert_eq!(field.text(), "a🙂z");
                assert_eq!(field.marked_text_range(window, cx), Some(1..4));
                assert_eq!(
                    field.selected_text_range(false, window, cx).unwrap().range,
                    2..4
                );
                field.replace_and_mark_text_in_range(Some(1..3), "い", Some(1..1), window, cx);
                assert_eq!(field.marked_text_range(window, cx), Some(2..3));
                field.replace_text_in_range(None, "伊", window, cx);
                assert_eq!(field.text(), "aあ伊z");
                assert_eq!(field.marked_text_range(window, cx), None);
                field.replace_and_mark_text_in_range(None, "う", None, window, cx);
                field.replace_and_mark_text_in_range(None, "", None, window, cx);
                assert_eq!(field.text(), "aあ伊z");
            })
        })?;
        assert_eq!(events, [FieldEvent::Changed]);
        Ok(())
    }
}
