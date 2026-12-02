use editor_core::{Granularity, Movement};
use gpui::{Action, App, ClipboardItem, Context, KeyBinding, Window};

use crate::Editor;

pub(crate) const KEY_CONTEXT: &str = "Editor";

#[derive(Clone, Copy, Debug, PartialEq, Action)]
#[action(namespace = editor, no_json)]
pub(crate) struct Navigate {
    target: Target,
    extend: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Core(Movement),
    RowEdge { end: bool },
    Vertical { down: bool, page: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Action)]
#[action(namespace = editor, no_json)]
pub(crate) enum Edit {
    Newline,
    Tab,
    Backspace(Granularity),
    Delete(Granularity),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

pub fn init(cx: &mut App) {
    use Movement::*;
    use Target::*;
    macro_rules! navigation_bindings {
        ($($key:literal => $target:expr),+ $(,)?) => {
            [$ (
                KeyBinding::new($key, Navigate { target: $target, extend: false }, Some(KEY_CONTEXT)),
                KeyBinding::new(concat!("shift-", $key), Navigate { target: $target, extend: true }, Some(KEY_CONTEXT)),
            )+]
        };
    }
    cx.bind_keys(navigation_bindings![
        "left" => Core(Left),
        "right" => Core(Right),
        "alt-left" => Core(WordLeft),
        "alt-right" => Core(WordRight),
        "cmd-left" => RowEdge { end: false },
        "cmd-right" => RowEdge { end: true },
        "home" => RowEdge { end: false },
        "end" => RowEdge { end: true },
        "cmd-up" => Core(DocumentStart),
        "cmd-down" => Core(DocumentEnd),
        "up" => Vertical { down: false, page: false },
        "down" => Vertical { down: true, page: false },
        "pageup" => Vertical { down: false, page: true },
        "pagedown" => Vertical { down: true, page: true },
    ]);
    cx.bind_keys(
        [
            ("enter", Edit::Newline),
            ("tab", Edit::Tab),
            ("backspace", Edit::Backspace(Granularity::Grapheme)),
            ("delete", Edit::Delete(Granularity::Grapheme)),
            ("alt-backspace", Edit::Backspace(Granularity::Word)),
            ("alt-delete", Edit::Delete(Granularity::Word)),
            ("cmd-backspace", Edit::Backspace(Granularity::Line)),
            ("cmd-a", Edit::SelectAll),
            ("cmd-c", Edit::Copy),
            ("cmd-x", Edit::Cut),
            ("cmd-v", Edit::Paste),
            ("cmd-z", Edit::Undo),
            ("cmd-shift-z", Edit::Redo),
        ]
        .map(|(key, action)| KeyBinding::new(key, action, Some(KEY_CONTEXT))),
    );
}

impl Editor {
    pub(crate) fn navigate(
        &mut self,
        action: &Navigate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Target::Core(movement) = action.target {
            self.change_with_layout(window, cx, |core, layout| {
                let previous = core.selection().head;
                core.move_to(movement, action.extend);
                let selection = core.selection();
                if selection.head != previous {
                    let offset =
                        layout.snap(core.buffer(), selection.head, selection.head > previous);
                    if offset != selection.head {
                        core.set_selection(editor_core::Selection {
                            anchor: if selection.is_empty() && !action.extend {
                                offset
                            } else {
                                selection.anchor
                            },
                            head: offset,
                        });
                    }
                }
            });
            return;
        }
        let Some(viewport) = self.viewport() else {
            return;
        };
        self.sync_layout(cx.text_system());
        let buffer = self.core.buffer();
        let head = self.head();
        let hit = match action.target {
            Target::Core(_) => unreachable!(),
            Target::RowEdge { end } => {
                self.goal_x = None;
                self.layout.row_edge(buffer, head, end)
            }
            Target::Vertical { down, page } => {
                let caret = self.layout.caret_bounds(buffer, head);
                let x = *self.goal_x.get_or_insert(caret.left());
                self.layout.vertical_hit(
                    buffer,
                    head,
                    x,
                    down,
                    page.then_some(viewport.size.height),
                    self.preview_options.always_preview || self.layout.freeze_active,
                )
            }
        };
        self.place(hit, action.extend, true, window, cx);
    }

    pub(crate) fn paste_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |core| {
            core.unmark();
            core.transact(|core| core.insert(text));
        });
    }

    pub(crate) fn edit(&mut self, action: &Edit, window: &mut Window, cx: &mut Context<Self>) {
        match *action {
            Edit::Copy | Edit::Cut => {
                if !self.core.selection().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.core.selected_text()));
                    if *action == Edit::Cut {
                        let range = self.core.selection().range();
                        self.change(window, cx, |core| {
                            core.unmark();
                            core.transact(|core| core.replace(Some(range), ""));
                        });
                    }
                }
            }
            Edit::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.paste_text(&text, window, cx);
                }
            }
            Edit::Newline => self.change_with_layout(window, cx, crate::editing::newline),
            action => self.change(window, cx, |core| match action {
                Edit::Tab => core.insert("\t"),
                Edit::Backspace(granularity) => core.delete_backward(granularity),
                Edit::Delete(granularity) => core.delete_forward(granularity),
                Edit::SelectAll => core.select_all(),
                Edit::Undo => {
                    core.undo();
                }
                Edit::Redo => {
                    core.redo();
                }
                _ => unreachable!(),
            }),
        }
    }
}
