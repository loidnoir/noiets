use super::*;
use crate::app::Command;
use noiets_core::TrashTarget;

#[derive(Clone, Copy)]
enum Action {
    File(Command),
    RenameLayout,
    DeleteLayout,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::File(command) => command.label(),
            Self::RenameLayout => "Rename Layout",
            Self::DeleteLayout => "Delete Layout",
        }
    }

    fn icon(self, palette: Palette) -> Option<Svg> {
        match self {
            Self::File(command) => command.icon(palette),
            _ => None,
        }
    }
}

const FILE_ACTIONS: [Action; 4] = [
    Action::File(Command::Note),
    Action::File(Command::Folder),
    Action::File(Command::Reveal),
    Action::File(Command::TrashNote),
];
const TEMPLATE_ACTIONS: [Action; 3] = [
    Action::File(Command::Note),
    Action::File(Command::Reveal),
    Action::File(Command::TrashNote),
];
const LAYOUT_ACTIONS: [Action; 2] = [Action::RenameLayout, Action::DeleteLayout];

#[derive(Clone)]
enum Target {
    Templates,
    File(Option<TrashTarget>),
    Layout(usize, SavedLayout),
}

pub(in crate::app) struct ContextMenu {
    target: Target,
    position: Point<Pixels>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    selected: usize,
    _blur: Subscription,
}

impl ContextMenu {
    fn actions(&self) -> &'static [Action] {
        match &self.target {
            Target::Templates => &TEMPLATE_ACTIONS[..1],
            Target::File(Some(item)) if is_template(item.path()) => &TEMPLATE_ACTIONS,
            Target::File(None) => &FILE_ACTIONS[..2],
            Target::File(Some(_)) => &FILE_ACTIONS,
            Target::Layout(..) => &LAYOUT_ACTIONS,
        }
    }

    pub(in crate::app) fn view(
        &self,
        palette: Palette,
        window: &Window,
        cx: &Context<WritingWindow>,
    ) -> Div {
        let size = window.viewport_size();
        let (width, height) = match &self.target {
            Target::Templates => (99., 38.),
            Target::File(Some(item)) if is_template(item.path()) => (128., 112.),
            Target::File(None) => (99., 66.),
            Target::File(Some(_)) => (128., 140.),
            Target::Layout(..) => (125., 66.),
        };
        let left = self.position.x.min(size.width - px(width + 4.)).max(px(4.));
        let top = self
            .position
            .y
            .min(size.height - px(height + 4.))
            .max(px(4.));
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| this.dismiss_context_menu(w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, w, cx| this.dismiss_context_menu(w, cx)),
            )
            .child(
                div()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(px(width))
                    .rounded_lg()
                    .p(px(4.))
                    .shadow_lg()
                    .bg(rgb(palette.bg))
                    .border_1()
                    .border_color(rgb(palette.marker).opacity(0.5))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                        let Some(menu) = &mut this.context_menu else {
                            return;
                        };
                        if event.keystroke.modifiers != Modifiers::default() {
                            return;
                        }
                        let i = menu.selected;
                        match event.keystroke.key.as_str() {
                            "escape" => this.dismiss_context_menu(w, cx),
                            "down" | "j" => menu.selected = (i + 1).min(menu.actions().len() - 1),
                            "up" | "k" => menu.selected = i.saturating_sub(1),
                            "enter" | "l" if !event.is_held => this.run_context_item(i, w, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .children(
                        self.actions()
                            .iter()
                            .copied()
                            .enumerate()
                            .map(|(i, action)| {
                                div()
                                    .when(i >= 2, |s| {
                                        s.child(
                                            div()
                                                .h(px(1.))
                                                .my(px(4.))
                                                .bg(rgb(palette.marker).opacity(0.25)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("context-item", i))
                                            .h(px(28.))
                                            .rounded_md()
                                            .px(px(if matches!(action, Action::File(_)) {
                                                2.
                                            } else {
                                                8.
                                            }))
                                            .flex()
                                            .items_center()
                                            .gap(px(3.))
                                            .text_size(px(13.))
                                            .cursor_pointer()
                                            .when(i == self.selected, |s| {
                                                s.bg(rgb(palette.heading).opacity(0.15))
                                            })
                                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                                if let Some(menu) = &mut this.context_menu
                                                    && menu.selected != i
                                                {
                                                    menu.selected = i;
                                                    cx.notify();
                                                }
                                            }))
                                            .children(action.icon(palette).map(|s| s.size(px(15.))))
                                            .child(action.label())
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.run_context_item(i, w, cx)
                                            })),
                                    )
                            }),
                    ),
            )
    }
}

impl Sidebar {
    fn tree_creation_parent(&self) -> Option<&Path> {
        match &self.tree_cursor {
            Location::Folder(path) if self.folder_is_visible(path) => Some(path),
            Location::Templates => Some(Path::new(TEMPLATES)),
            _ => None,
        }
    }

    pub(in crate::app) fn creation_parent(&self, focus: Option<&FocusHandle>) -> Option<&Path> {
        if self.visible
            && focus == Some(&self.tree_focus)
            && let Some(parent) = self.tree_creation_parent()
        {
            return Some(parent);
        }
        self.selected_folder()
    }
}

impl WritingWindow {
    pub(super) fn show_context_menu(
        &mut self,
        path: PathBuf,
        folder: bool,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting || self.commands.is_some() {
            return;
        }
        if folder && path == Path::new(TEMPLATES) {
            return self.open_context_menu(Target::Templates, position, w, cx);
        }
        let target = if path.as_os_str().is_empty() {
            None
        } else {
            let Some(target) = self.snapshot_trash_target(&path, folder, true, cx) else {
                return;
            };
            Some(target)
        };
        self.open_context_menu(Target::File(target), position, w, cx);
    }

    pub(super) fn show_layout_context_menu(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting || self.commands.is_some() {
            return;
        }
        let Some(layout) = self
            .sidebar
            .as_ref()
            .filter(|bar| bar.visible)
            .and_then(|bar| bar.layouts.get(index))
        else {
            return;
        };
        self.open_context_menu(Target::Layout(index, layout.clone()), position, w, cx);
    }

    fn open_context_menu(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_template_picker(w, cx);
        let focus = cx.focus_handle();
        let blur = cx.on_blur(&focus, w, |this, _, cx| {
            this.context_menu = None;
            cx.notify();
        });
        self.context_menu = Some(ContextMenu {
            target,
            position,
            previous: w.focused(cx),
            focus: focus.clone(),
            selected: 0,
            _blur: blur,
        });
        w.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::app) fn dismiss_context_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.context_menu.take() {
            w.focus(&menu.previous.unwrap_or_else(|| self.content_focus(cx)), cx);
            cx.notify();
        }
    }

    fn run_context_item(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.context_menu else {
            return;
        };
        let Some(&action) = menu.actions().get(index) else {
            return;
        };
        let target = menu.target.clone();
        self.dismiss_context_menu(w, cx);
        if self.prompting {
            return;
        }
        let target = match target {
            Target::Templates => return self.add_note_in(Some(Path::new(TEMPLATES)), w, cx),
            Target::Layout(index, layout) => {
                if self.sidebar.as_ref().and_then(|bar| bar.layouts.get(index)) == Some(&layout) {
                    match action {
                        Action::RenameLayout => self.request_rename_layout(index, w, cx),
                        Action::DeleteLayout => self.request_delete_layout(index, w, cx),
                        Action::File(_) => unreachable!(),
                    }
                }
                return;
            }
            Target::File(target) => target,
        };
        let Action::File(action) = action else {
            unreachable!()
        };
        let path = target.as_ref().map_or(Path::new(""), TrashTarget::path);
        let parent = match &target {
            Some(item) if !item.is_folder() => path.parent().unwrap_or(Path::new("")),
            _ => path,
        };
        match action {
            Command::Note => self.add_note_in(Some(parent), w, cx),
            Command::Folder => self.create_subfolder(parent, w, cx),
            Command::Reveal => cx.reveal_path(&self.editor.read(cx).vault().root().join(path)),
            Command::TrashNote => {
                if let Some(target) = target {
                    self.confirm_trash(
                        trash::TrashRequest::Item {
                            target,
                            tree_row: None,
                        },
                        w,
                        cx,
                    );
                }
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn create_at_cursor(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let template = key.key == "t";
        if key.key != "a" && !template
            || template && key.modifiers.shift
            || key.modifiers.control
            || key.modifiers.platform
            || key.modifiers.alt
        {
            return;
        }
        let Some(bar) = self.sidebar.as_mut().filter(|bar| bar.visible) else {
            return;
        };
        cx.stop_propagation();
        w.prevent_default();
        if event.is_held || self.prompting {
            return;
        }
        let parent = if bar.tree_focus.is_focused(w) {
            bar.cancel_tree_operator();
            let Some(path) = bar.tree_creation_parent() else {
                return;
            };
            path.to_owned()
        } else if bar.list_focus.is_focused(w) && bar.location != Location::Trash {
            bar.note_keys = Default::default();
            if bar.location == Location::Templates {
                PathBuf::from(TEMPLATES)
            } else if let Some(row) = bar.focused_note() {
                let vault = self.editor.read(cx).vault();
                let path = &vault.summaries()[bar.results[row]].note.path;
                path.parent().unwrap_or(Path::new("")).to_owned()
            } else if let Location::Folder(path) = &bar.location {
                path.clone()
            } else {
                return;
            }
        } else {
            return;
        };
        if parent == Path::new(TEMPLATES) {
            bar.cancel_tree_operator();
            bar.note_keys = Default::default();
            if !key.modifiers.shift && !template {
                self.add_note_in(Some(&parent), w, cx);
            }
        } else if template {
            self.pick_template(parent, w, cx);
        } else if key.modifiers.shift {
            self.create_subfolder(&parent, w, cx);
        } else {
            self.add_note_in(Some(&parent), w, cx);
        }
    }

    fn create_subfolder(&mut self, parent: &Path, w: &mut Window, cx: &mut Context<Self>) {
        let Some(created) = self
            .editor
            .update(cx, |editor, cx| editor.add_folder(Some(parent), cx))
        else {
            return;
        };
        let Some(bar) = &mut self.sidebar else { return };
        for dir in parent.ancestors() {
            bar.set_folder_expanded(dir, true, self.editor.read(cx).vault(), cx);
        }
        self.set_location(Location::Folder(created), cx);
        let bar = self.sidebar.as_ref().unwrap();
        bar.reveal_tree_cursor();
        if self.editor.read(cx).vim_enabled() {
            w.focus(&bar.tree_focus, cx);
        } else {
            w.focus(&self.editor.focus_handle(cx), cx);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::{fs, io};

    use gpui::{Focusable, TestApp, point, px};
    use noiets_core::{TEMPLATES, Vault};
    use noiets_store::LayoutStore;

    use super::WritingWindow;

    #[test]
    fn escaping_the_context_menu_opened_over_the_template_picker_returns_to_the_editor()
    -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        fs::write(root.path().join("Home.md"), "Home")?;
        let mut vault = Vault::with_cache(root.path(), state.path())?;
        vault.open_note("Home.md")?;
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts(
                vault,
                "Home".into(),
                |_| Ok(LayoutStore::new(state.path())),
                w,
                cx,
            )
        });
        shell.update(|s, w, cx| s.pick_template(Default::default(), w, cx));
        shell.draw();
        shell.update(|s, w, cx| {
            assert!(!s.editor.focus_handle(cx).is_focused(w));
            s.show_context_menu(TEMPLATES.into(), true, point(px(20.), px(100.)), w, cx);
        });
        assert!(shell.read(|s, _| s.context_menu.is_some()));
        shell.simulate_keystroke("escape");
        shell.update(|s, w, cx| assert!(s.editor.focus_handle(cx).is_focused(w)));
        Ok(())
    }
}
