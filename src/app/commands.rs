use super::{Sidebar, WritingWindow, sidebar::destinations::Destination, vim::ShellKey};
use crate::field::{Field, FieldEvent, single_line};
use gpui::{prelude::*, *};
use noiets_core::{TEMPLATES, TrashTarget};
use noiets_editor::theme::Palette;
use noiets_store::Settings;
use std::path::Path;

mod docs;
mod icons;
#[cfg(all(test, target_os = "macos"))]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Note,
    Folder,
    NoteFromTemplate,
    OpenTrash,
    Sidebar,
    Transparency,
    Reveal,
    Docs,
    Save,
    ExportPdf,
    TrashNote,
    Restore,
    ToggleVim,
}

impl Command {
    pub(super) fn icon(self, palette: Palette) -> Option<Svg> {
        icons::item(&Target::Command(self), palette)
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Note => "Add Note",
            Self::Folder => "Add Folder",
            Self::NoteFromTemplate => "Add Note from Template",
            Self::Sidebar => "Toggle Sidebar",
            Self::Transparency => "Toggle transparency",
            Self::Reveal => "Reveal in Finder",
            Self::Docs => "Open Docs",
            Self::Save => "Save Note",
            Self::ExportPdf => "Export as PDF…",
            Self::OpenTrash => "Open Trash",
            Self::TrashNote => "Move to trash",
            Self::Restore => "Restore from Trash",
            Self::ToggleVim => "Toggle Vim",
        }
    }

    fn matches(self, query: &str) -> bool {
        if self == Self::Transparency {
            let aliases = "toggle glass editor background transparent transparency translucent blur blurred setting";
            query.split_whitespace().all(|word| aliases.contains(word))
        } else {
            self.label().to_lowercase().contains(query)
        }
    }
}

struct Item {
    title: String,
    subtitle: Option<String>,
    target: Target,
}

enum Target {
    Command(Command),
    Destination(Destination),
    Folder(Option<usize>),
}

enum Mode {
    Palette {
        quick: bool,
    },
    Move {
        targets: Vec<TrashTarget>,
        folders: Vec<TrashTarget>,
        selection: super::sidebar::VisualSelection,
    },
    Rename {
        target: Rename,
        title: String,
    },
}

enum Rename {
    Layout(usize),
    Items(Vec<TrashTarget>),
}

impl Rename {
    fn batch_size(&self) -> Option<usize> {
        match self {
            Self::Items(items) if items.len() > 1 => Some(items.len()),
            _ => None,
        }
    }
}

pub(super) struct Panel {
    mode: Mode,
    field: Entity<Field>,
    previous: Option<FocusHandle>,
    rows: Vec<Item>,
    cursor: usize,
    scroll: ScrollHandle,
    _blur: Subscription,
}

impl WritingWindow {
    fn enabled_commands(
        &self,
        focus: Option<&FocusHandle>,
        cx: &App,
    ) -> impl Iterator<Item = Command> + use<> {
        let sidebar = self.sidebar.is_some();
        let templates = self.creation_parent(focus) == Some(Path::new(TEMPLATES));
        let preview = self.sidebar.as_ref().is_some_and(Sidebar::previewing);
        let note = !preview && self.editor.read(cx).vault().current_path().is_some();
        [
            sidebar.then_some(Command::Note),
            (sidebar && !templates).then_some(Command::Folder),
            (sidebar && !templates).then_some(Command::NoteFromTemplate),
            sidebar.then_some(Command::OpenTrash),
            sidebar.then_some(Command::Sidebar),
            Some(Command::Transparency),
            note.then_some(Command::Reveal),
            Some(Command::Docs),
            note.then_some(Command::Save),
            #[cfg(target_os = "macos")]
            (note && self.pdf_export.is_none()).then_some(Command::ExportPdf),
            (sidebar && note).then_some(Command::TrashNote),
            preview.then_some(Command::Restore),
            Some(Command::ToggleVim),
        ]
        .into_iter()
        .flatten()
    }

    fn palette_rows(
        &self,
        quick: bool,
        query: &str,
        focus: Option<&FocusHandle>,
        cx: &App,
    ) -> Vec<Item> {
        let query = query.trim();
        if !quick && !query.starts_with('#') {
            let query = query.to_lowercase();
            return self
                .enabled_commands(focus, cx)
                .filter(|c| c.matches(&query))
                .map(|c| Item {
                    title: c.label().into(),
                    subtitle: None,
                    target: Target::Command(c),
                })
                .collect();
        }
        let Some(bar) = &self.sidebar else {
            return Vec::new();
        };
        let vault = self.editor.read(cx).vault();
        let rows = if quick {
            bar.quick_open(vault, query)
        } else {
            bar.tag_results(vault, &query[1..])
        };
        rows.into_iter()
            .map(|row| Item {
                title: single_line(&row.title).into_owned(),
                subtitle: Some(single_line(&row.subtitle).into_owned()),
                target: Target::Destination(row.destination),
            })
            .collect()
    }

    pub(super) fn toggle_commands(
        &mut self,
        quick: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting || quick && self.sidebar.is_none() {
            return;
        }
        if self.commands.as_ref().is_some_and(
            |panel| matches!(panel.mode, Mode::Palette { quick: open } if open == quick),
        ) {
            self.dismiss_context_menu(window, cx);
            self.dismiss_commands(window, cx);
            return;
        }
        let placeholder = if quick {
            "Open view or note…"
        } else {
            "Type a command or # for tags…"
        };
        self.show_panel(Mode::Palette { quick }, placeholder, "", window, cx);
    }

    pub(in crate::app) fn show_rename_layout(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.sidebar.as_ref().and_then(|bar| bar.layouts.get(index)) else {
            return;
        };
        let name = layout.name.clone();
        self.show_rename_panel(Rename::Layout(index), &name, window, cx);
    }

    pub(in crate::app) fn show_item_panel(
        &mut self,
        targets: Vec<TrashTarget>,
        moving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        if targets.is_empty() {
            return;
        }
        let selection = bar.take_visual_selection();
        let name = if let [target] = targets.as_slice() {
            let part = if target.is_folder() {
                target.path().file_name()
            } else {
                target.path().file_stem()
            };
            part.unwrap_or_default().to_string_lossy().into_owned()
        } else {
            String::new()
        };
        if moving {
            let placeholder = if targets.len() == 1 {
                format!("Move “{}” to…", single_line(&name))
            } else {
                format!("Move {} items to…", targets.len())
            };
            let vault = self.editor.read(cx).vault();
            let selected: Vec<_> = targets
                .iter()
                .filter(|item| item.is_folder())
                .map(TrashTarget::path)
                .collect();
            let folders = vault
                .folders()
                .iter()
                .filter(|path| !selected.iter().any(|source| path.starts_with(source)))
                .filter_map(|path| vault.move_destination(path).ok())
                .collect();
            let mode = Mode::Move {
                targets,
                folders,
                selection,
            };
            self.show_panel(mode, placeholder, "", window, cx);
        } else {
            self.show_rename_panel(Rename::Items(targets), &name, window, cx);
        }
    }

    fn show_rename_panel(
        &mut self,
        target: Rename,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, placeholder) = if let Some(count) = target.batch_size() {
            (format!("Rename {count} items"), "Base name")
        } else {
            (format!("Rename “{}”", single_line(name)), "Name")
        };
        self.show_panel(
            Mode::Rename { target, title },
            placeholder,
            name,
            window,
            cx,
        );
    }

    fn panel_rows(
        &self,
        mode: &Mode,
        query: &str,
        focus: Option<&FocusHandle>,
        cx: &App,
    ) -> Vec<Item> {
        match mode {
            Mode::Palette { quick } => self.palette_rows(*quick, query, focus, cx),
            Mode::Move { folders, .. } => {
                let vault = self.editor.read(cx).vault();
                let root = vault
                    .root()
                    .file_name()
                    .map_or("Vault".into(), |name| name.to_string_lossy());
                let query = query.trim().to_lowercase();
                std::iter::once((None, root))
                    .chain(
                        folders
                            .iter()
                            .enumerate()
                            .map(|(i, folder)| (Some(i), folder.path().to_string_lossy())),
                    )
                    .filter_map(|(index, title)| {
                        let title = single_line(&title);
                        title.to_lowercase().contains(&query).then(|| Item {
                            title: title.into_owned(),
                            subtitle: None,
                            target: Target::Folder(index),
                        })
                    })
                    .collect()
            }
            Mode::Rename { .. } => Vec::new(),
        }
    }

    fn show_panel(
        &mut self,
        mode: Mode,
        placeholder: impl Into<SharedString>,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting {
            return;
        }
        self.dismiss_context_menu(window, cx);
        self.dismiss_commands(window, cx);
        self.dismiss_template_picker(window, cx);
        let field = cx.new(|cx| Field::new(placeholder, cx).with_font_size(px(17.)));
        if !initial.is_empty() {
            field.update(cx, |field, cx| {
                field.set_text(initial, cx);
                field.set_selected_text_range(0..field.text().encode_utf16().count(), window, cx);
            });
        }
        let focus = field.focus_handle(cx);
        cx.subscribe_in(&field, window, |this, field, event: &FieldEvent, w, cx| {
            let Some(panel) = this.commands.as_ref().filter(|p| p.field == *field) else {
                return;
            };
            match event {
                FieldEvent::Changed if !matches!(panel.mode, Mode::Rename { .. }) => {
                    let rows = this.panel_rows(
                        &panel.mode,
                        field.read(cx).text(),
                        panel.previous.as_ref(),
                        cx,
                    );
                    let panel = this.commands.as_mut().unwrap();
                    panel.rows = rows;
                    panel.cursor = 0;
                    panel.scroll = ScrollHandle::new();
                    cx.notify();
                }
                FieldEvent::Changed => {}
                FieldEvent::Cancel => this.dismiss_commands(w, cx),
                FieldEvent::Submit => this.submit_panel(w, cx),
            }
        })
        .detach();
        let blur = cx.on_blur(&focus, window, |this, _, cx| {
            this.commands = None;
            cx.notify();
        });
        let previous = window.focused(cx);
        self.commands = Some(Panel {
            field,
            rows: self.panel_rows(&mode, "", previous.as_ref(), cx),
            mode,
            previous,
            cursor: 0,
            scroll: ScrollHandle::new(),
            _blur: blur,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn dismiss_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Mode::Move { selection, .. }) = self.close_panel(window, cx)
            && let Some(bar) = self.sidebar.as_mut()
        {
            bar.restore_selection(selection, window);
        }
    }

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Mode> {
        let panel = self.commands.take()?;
        let handle = panel.previous.unwrap_or_else(|| self.content_focus(cx));
        window.focus(&handle, cx);
        cx.notify();
        Some(panel.mode)
    }

    fn submit_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.commands.as_ref() else {
            return;
        };
        if !matches!(panel.mode, Mode::Rename { .. }) {
            self.activate_item(panel.cursor, window, cx);
            return;
        }
        let name = panel.field.read(cx).text().trim().to_owned();
        let Some(Mode::Rename { target, .. }) = self.close_panel(window, cx) else {
            return;
        };
        if name.is_empty() {
            return;
        }
        match target {
            Rename::Layout(index) => self.rename_layout(index, &name, window, cx),
            Rename::Items(items) => self.rename_items(items, &name, window, cx),
        }
    }

    fn activate_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.commands else {
            return;
        };
        if index >= panel.rows.len() {
            return;
        }
        let target = panel.rows.swap_remove(index).target;
        let mode = self.close_panel(window, cx);
        match target {
            Target::Destination(item) => self.open_destination(item, window, cx),
            Target::Command(command) => self.run_command(command, window, cx),
            Target::Folder(folder) => {
                if let Some(Mode::Move {
                    targets, folders, ..
                }) = mode
                {
                    self.move_items(targets, folder.map(|i| &folders[i]), window, cx);
                }
            }
        }
    }

    pub(super) fn run_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting {
            return;
        }
        let focus = self
            .commands
            .as_ref()
            .and_then(|panel| panel.previous.clone())
            .or_else(|| window.focused(cx));
        if !self
            .enabled_commands(focus.as_ref(), cx)
            .any(|enabled| command == enabled)
        {
            return;
        }
        self.dismiss_context_menu(window, cx);
        self.dismiss_commands(window, cx);
        match command {
            Command::Note => self.add_note(window, cx),
            Command::Folder => self.add_folder(window, cx),
            Command::NoteFromTemplate => {
                let parent = self
                    .creation_parent(focus.as_ref())
                    .unwrap_or(Path::new(""));
                self.pick_template(parent.to_owned(), window, cx);
            }
            Command::Transparency => self.toggle_transparency(window, cx),
            Command::Reveal => {
                let vault = self.editor.read(cx).vault();
                if let Some(path) = vault.current_path() {
                    cx.reveal_path(&vault.root().join(path));
                }
            }
            Command::Docs => docs::open(cx),
            Command::Save => self.save_active(window, cx),
            Command::ExportPdf => {
                #[cfg(target_os = "macos")]
                self.export_pdf(window, cx);
            }
            Command::Sidebar => self.toggle_sidebar(window, cx),
            Command::OpenTrash => self.open_trash(window, cx),
            Command::TrashNote => {
                let path = self.editor.read(cx).vault().current_path();
                if let Some(path) = path.map(Path::to_owned) {
                    window.focus(&self.content_focus(cx), cx);
                    self.request_trash(path, window, cx);
                }
            }
            Command::Restore => self.restore_trash(window, cx),
            Command::ToggleVim => {
                let enabled = !self.editor.read(cx).vim_enabled();
                if let Some(path) = &self.settings_path
                    && let Err(err) = Settings::update(path, |s| s.vim = enabled)
                {
                    eprintln!("Cannot save Noiets settings: {err}");
                    return;
                }
                self.editor
                    .update(cx, |editor, cx| editor.set_vim(enabled, cx));
                if !enabled
                    && self
                        .sidebar
                        .as_ref()
                        .is_some_and(|bar| bar.vim_focused(window))
                {
                    window.focus(&self.content_focus(cx), cx);
                }
            }
        }
    }
}

impl Panel {
    pub(super) fn step(&mut self, key: ShellKey) {
        if let Some(row) = key.row(Some(self.cursor), self.rows.len()) {
            self.cursor = row;
            self.scroll.scroll_to_item(row);
        }
    }

    fn rename_actions(
        &self,
        target: &Rename,
        palette: Palette,
        cx: &Context<WritingWindow>,
    ) -> Div {
        let field = self.field.clone();
        let button = |label| {
            div()
                .id(label)
                .flex_none()
                .px(px(12.))
                .py(px(5.))
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(palette.marker).opacity(0.18)))
                .child(label)
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(18.))
            .py(px(8.))
            .text_size(px(13.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(palette.muted))
                    .when(target.batch_size().is_some(), |hint| {
                        hint.child("They become name-1, name-2, … in list order.")
                    }),
            )
            .child(
                button("Cancel")
                    .on_click(cx.listener(|this, _, w, cx| this.dismiss_commands(w, cx))),
            )
            .child(
                button("Rename")
                    .bg(rgb(palette.marker).opacity(0.12))
                    .on_click(move |_, w, cx| {
                        field.update(cx, |field, cx| field.submit(w, cx));
                    }),
            )
    }

    pub(super) fn view(&self, palette: Palette, cx: &Context<WritingWindow>) -> Div {
        let rename = match &self.mode {
            Mode::Rename { target, title } => Some((target, title)),
            _ => None,
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(96.))
            .pb(px(12.))
            .px(px(12.))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| this.dismiss_commands(w, cx)),
            )
            .child(
                div()
                    .id("commands")
                    .w(px(560.))
                    .when(rename.is_none(), |s| s.key_context("Commands").h(px(380.)))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(11.))
                    .bg(rgb(palette.bg))
                    .shadow_lg()
                    .border_1()
                    .border_color(rgb(palette.muted).opacity(0.75))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when_some(rename, |panel, (_, title)| {
                        panel.child(
                            div()
                                .px(px(18.))
                                .pt(px(12.))
                                .truncate()
                                .child(title.clone()),
                        )
                    })
                    .child(
                        div()
                            .h(px(50.))
                            .px(px(18.))
                            .flex_none()
                            .border_b_1()
                            .border_color(rgb(palette.marker).opacity(0.32))
                            .child(self.field.clone()),
                    )
                    .child(if let Some((target, _)) = rename {
                        self.rename_actions(target, palette, cx).into_any_element()
                    } else {
                        div()
                            .id("command-results")
                            .min_h_0()
                            .flex_1()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(px(9.))
                            .py(px(3.))
                            .when(self.rows.is_empty(), |s| {
                                s.child(
                                    div()
                                        .py(px(12.))
                                        .text_center()
                                        .text_color(rgb(palette.muted))
                                        .child("No matches"),
                                )
                            })
                            .children(self.rows.iter().enumerate().map(|(index, item)| {
                                let tag = match &item.target {
                                    Target::Destination(Destination::Tag(name)) => {
                                        Some(super::sidebar::tag_color(name, palette))
                                    }
                                    _ => None,
                                };
                                div()
                                    .id(("result", index))
                                    .h(px(42.))
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .px(px(11.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .when(index == self.cursor, |s| {
                                        s.bg(rgb(palette.marker).opacity(0.18))
                                    })
                                    .when(index != self.cursor, |s| {
                                        s.hover(|s| s.bg(rgb(palette.marker).opacity(0.09)))
                                    })
                                    .children(icons::item(&item.target, palette))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .when(tag.is_some(), |s| {
                                                s.flex().flex_col().items_start()
                                            })
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(15.))
                                                    .line_height(px(19.))
                                                    .when_some(tag, |title, color| {
                                                        title
                                                            .flex_none()
                                                            .max_w_full()
                                                            .px(px(5.))
                                                            .rounded_md()
                                                            .bg(color.opacity(0.10))
                                                            .text_color(color)
                                                    })
                                                    .child(item.title.clone()),
                                            )
                                            .when_some(item.subtitle.as_ref(), |row, text| {
                                                row.child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(12.))
                                                        .line_height(px(15.))
                                                        .text_color(rgb(palette.muted))
                                                        .child(text.clone()),
                                                )
                                            }),
                                    )
                                    .on_click(cx.listener(
                                        move |this, event: &ClickEvent, w, cx| {
                                            if event.click_count() == 2 {
                                                this.activate_item(index, w, cx);
                                            } else if let Some(panel) = &mut this.commands {
                                                panel.cursor = index;
                                                cx.notify();
                                            }
                                        },
                                    ))
                            }))
                            .into_any_element()
                    }),
            )
    }
}
