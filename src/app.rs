use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use gpui::{prelude::*, *};
use noiets_core::Vault;
use noiets_editor::{
    Editor, LinkClicked, VimEvent,
    theme::{self, Metrics, PROSE, Palette},
};

use noiets_store::Settings;

mod commands;
mod creation;
mod links;
mod open_vault;
#[cfg(target_os = "macos")]
mod pdf;
mod sidebar;
mod sidebar_resize;
mod transparency;
#[cfg(target_os = "macos")]
mod updates;
mod vim;
use commands::{Command, Panel};
use sidebar::Sidebar;
use sidebar_resize::{SidebarPane, SidebarWidths};

actions!(
    noiets,
    [
        Close,
        Quit,
        Commands,
        QuickOpen,
        FilterNotes,
        OpenVault,
        ExportPdf,
        AddNote,
        AddFolder,
        RevealNote,
        ToggleSidebar,
        DismissPreview,
        SaveActive
    ]
);

#[cfg(target_os = "macos")]
actions!(noiets, [CheckForUpdates]);

pub fn bind_keys(cx: &mut App) {
    Editor::bind_keys(cx);
    crate::field::Field::bind_keys(cx);
    vim::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("cmd-w", Close, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-p", Commands, None),
        KeyBinding::new("cmd-o", QuickOpen, None),
        KeyBinding::new("cmd-f", FilterNotes, None),
        KeyBinding::new("ctrl-cmd-o", OpenVault, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-alt-shift-e", ExportPdf, None),
        KeyBinding::new("cmd-n", AddNote, None),
        KeyBinding::new("cmd-shift-n", AddFolder, None),
        KeyBinding::new("cmd-alt-r", RevealNote, None),
        KeyBinding::new("cmd-s", SaveActive, Some("NoietsField")),
        KeyBinding::new("cmd-s", SaveActive, Some(vim::SHELL)),
        KeyBinding::new("escape", DismissPreview, Some("TrashPreview")),
    ]);
}

pub struct WritingWindow {
    editor: Entity<Editor>,
    title: SharedString,
    drag_title: bool,
    prompting: bool,
    vault_load: Option<Task<()>>,
    pdf_export: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    update_status: Option<(&'static str, Task<()>)>,
    sidebar: Option<Sidebar>,
    sidebar_widths: SidebarWidths,
    commands: Option<Panel>,
    context_menu: Option<sidebar::ContextMenu>,
    backdrop: transparency::EditorBackdrop,
    focus_pulse: Option<(FocusHandle, std::time::Instant)>,
    settings_path: Option<PathBuf>,
}

impl WritingWindow {
    pub fn new(
        vault: Vault,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::with_layouts(
            vault,
            title,
            noiets_store::LayoutStore::for_vault,
            window,
            cx,
        );
        shell.load_settings(Settings::default_path(), cx);
        shell
    }

    pub fn with_layouts_and_settings(
        vault: Vault,
        title: SharedString,
        layouts: impl FnOnce(&Path) -> io::Result<noiets_store::LayoutStore>,
        settings_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::with_layouts(vault, title, layouts, window, cx);
        shell.load_settings(Some(settings_path), cx);
        shell
    }

    fn load_settings(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        let settings = path.as_deref().map_or_else(Settings::default, |path| {
            Settings::load(path).unwrap_or_else(|err| {
                eprintln!("Cannot load Noiets settings: {err}");
                Settings::default()
            })
        });
        self.settings_path = path;
        self.sidebar_widths.load(&settings);
        self.load_transparency(&settings);
        self.editor
            .update(cx, |editor, cx| editor.set_vim(settings.vim, cx));
    }

    pub fn with_layouts(
        vault: Vault,
        title: SharedString,
        layouts: impl FnOnce(&Path) -> io::Result<noiets_store::LayoutStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(vault, cx);
            editor.set_vim(false, cx);
            editor
        });
        window.focus(&editor.focus_handle(cx), cx);
        let sidebar = Sidebar::new(&editor, layouts, window, cx);
        cx.subscribe_in(
            &editor,
            window,
            |this, _, link: &LinkClicked, window, cx| {
                this.follow_link(&link.0, window, cx);
            },
        )
        .detach();
        cx.subscribe_in(
            &editor,
            window,
            |this, _, event: &VimEvent, window, cx| match event {
                VimEvent::PaneLeft => this.transfer_pane(true, window, cx),
                VimEvent::PaneRight => this.transfer_pane(false, window, cx),
                VimEvent::Quit => this.close(window, cx),
            },
        )
        .detach();
        cx.observe(&editor, |this, editor, cx| {
            if let Some(bar) = &mut this.sidebar {
                bar.sync(editor.read(cx), cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                if this.sidebar_widths.cancel() {
                    cx.notify();
                }
                this.dismiss_context_menu(window, cx);
                this.dismiss_commands(window, cx);
            }
        })
        .detach();
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |this, cx| this.close(window, cx));
            false
        });
        Self {
            editor,
            title,
            drag_title: false,
            prompting: false,
            vault_load: None,
            pdf_export: None,
            #[cfg(target_os = "macos")]
            update_status: None,
            sidebar,
            sidebar_widths: SidebarWidths::default(),
            commands: None,
            context_menu: None,
            backdrop: Default::default(),
            focus_pulse: None,
            settings_path: None,
        }
    }

    fn titlebar(cx: &Context<Self>) -> Div {
        div()
            .w_full()
            .h(px(Metrics::TITLEBAR))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, _| {
                    if event.click_count == 2 {
                        window.titlebar_double_click();
                    } else {
                        this.drag_title = true;
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if std::mem::take(&mut this.drag_title)
                    && event.pressed_button == Some(MouseButton::Left)
                {
                    window.start_window_move();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag_title = false),
            )
    }

    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar_widths.defer_toggle() {
            return;
        }
        if let Some(bar) = &mut self.sidebar {
            bar.toggle(cx);
        }
        window.focus(&self.content_focus(cx), cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompting {
            return;
        }
        self.vault_load = None;
        let editor = self.editor.read(cx);
        if !editor.has_unsaved_changes() {
            window.remove_window();
            return;
        }
        self.prompting = true;
        let other_drafts = editor
            .vault()
            .dirty_notes()
            .any(|path| Some(path) != editor.vault().current_path());
        let answer = window.prompt(
            PromptLevel::Warning,
            "Save your changes before closing?",
            Some(if other_drafts {
                "Save and Discard apply to all unsaved notes, including those not visible."
            } else {
                &self.title
            }),
            &["Save", "Cancel", "Discard"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                if answer == Some(2)
                    || (answer == Some(0)
                        && this.editor.update(cx, |editor, cx| editor.save_all(cx)))
                {
                    window.remove_window();
                }
            });
        })
        .detach();
    }
}

impl Render for WritingWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        let blurred = self.render_transparency(window);
        self.editor
            .update(cx, |editor, _| editor.set_blurred_backdrop(blurred));
        window.set_window_edited(self.editor.read(cx).has_unsaved_changes());
        let vim = self.editor.read(cx).vim_enabled();
        let pulse = self.focus_border(palette, window, cx);
        let preview = self
            .sidebar
            .as_ref()
            .and_then(|bar| bar.trash_view(palette, vim, blurred, window, cx));
        let previewing = preview.is_some();
        let has_note = !previewing && self.editor.read(cx).vault().current_path().is_some();
        let viewport = window.viewport_size().width;
        let fraction = self
            .sidebar
            .as_mut()
            .map_or(0., |bar| bar.reveal_fraction(window, cx));
        let (navigation, notes) = self.sidebar.as_ref().map_or_default(|_| {
            (
                self.sidebar_widths.width(SidebarPane::Navigation, viewport),
                self.sidebar_widths.width(SidebarPane::Notes, viewport),
            )
        });
        let total = navigation + notes;
        let writing = viewport * 0.8;
        let closed = if self.sidebar.is_some() && writing < px(Metrics::WIDTH) {
            (writing + px(2. * Metrics::GUTTER)).min(viewport)
        } else {
            viewport
        };
        let column = closed + (viewport - total - closed) * fraction;
        let sidebar = self
            .sidebar
            .as_ref()
            .filter(|bar| bar.visible || fraction > 0.);
        let settled = sidebar.is_some_and(|bar| bar.visible && fraction == 1.);
        let status = if self.pdf_export.is_some() {
            Some("Exporting PDF…".to_owned())
        } else {
            self.vim_status(window, cx)
        };
        #[cfg(target_os = "macos")]
        let status = self
            .update_status
            .as_ref()
            .map(|(text, _)| (*text).to_owned())
            .or(status);
        let editor = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(Self::titlebar(cx).when(previewing, |bar| {
                bar.text_color(rgb(palette.muted))
                    .text_size(px(Metrics::LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div().flex_1().min_w_0().flex().justify_center().child(
                            div()
                                .max_w(relative(0.85))
                                .truncate()
                                .child("Trash · Read Only"),
                        ),
                    )
            }))
            .relative()
            .child(if let Some(preview) = preview {
                preview.w(column).self_center()
            } else if has_note {
                div()
                    .flex_1()
                    .min_h_0()
                    .w(column)
                    .self_center()
                    .child(self.editor.clone())
            } else {
                div()
                    .track_focus(&self.editor.focus_handle(cx))
                    .when(vim, |view| view.key_context(vim::SHELL))
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(palette.muted))
                    .child(if self.editor.read(cx).vault().summaries().is_empty() {
                        "No Markdown notes in this vault"
                    } else {
                        "Select a note to start writing"
                    })
            })
            .when_some(status, |pane, status| {
                pane.child(
                    div()
                        .flex_none()
                        .self_end()
                        .mr(px(14.))
                        .mb(px(12.))
                        .max_w(relative(0.85))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .px(px(10.))
                        .rounded(px(9.))
                        .bg(rgb(palette.table_bg))
                        .border_1()
                        .border_color(rgb(palette.marker).opacity(0.18))
                        .text_color(rgb(palette.muted))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_ellipsis_middle()
                                .child(status),
                        ),
                )
            });
        div()
            .size_full()
            .flex()
            .relative()
            .bg(rgb(palette.bg).opacity(if blurred { 0.78 } else { 1.0 }))
            .font_family(PROSE)
            .text_color(rgb(palette.text))
            .on_action(cx.listener(|this, _: &DismissPreview, w, cx| {
                this.dismiss_preview(w, cx);
                this.pulse_focus(w, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveActive, w, cx| this.save_active(w, cx)))
            .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &Commands, w, cx| this.toggle_commands(false, w, cx)))
            .on_action(cx.listener(|this, _: &QuickOpen, w, cx| this.toggle_commands(true, w, cx)))
            .on_action(cx.listener(|this, _: &FilterNotes, w, cx| this.focus_filter(w, cx)))
            .on_action(cx.listener(WritingWindow::open_vault))
            .when(
                cfg!(target_os = "macos") && has_note && self.pdf_export.is_none(),
                |row| {
                    row.on_action(cx.listener(|this, _: &ExportPdf, w, cx| {
                        this.run_command(Command::ExportPdf, w, cx)
                    }))
                },
            )
            .on_action(
                cx.listener(|this, _: &AddNote, w, cx| this.run_command(Command::Note, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &AddFolder, w, cx| this.run_command(Command::Folder, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &RevealNote, w, cx| this.run_command(Command::Reveal, w, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleSidebar, w, cx| this.toggle_sidebar(w, cx)))
            .on_action(cx.listener(|this, key: &vim::ShellKey, w, cx| this.shell_key(*key, w, cx)))
            .when(settled, |row| row.child(self.sidebar_resize_events(cx)))
            .when_some(sidebar, |row, bar| {
                let vault = self.editor.read(cx).vault();
                row.child(
                    bar.navigation(vault, navigation, palette, vim, window, cx)
                        .ml(total * (fraction - 1.))
                        .relative()
                        .children(pulse(vim::Pane::Tree)),
                )
                .child(
                    bar.list(vault, notes, palette, vim, window, cx)
                        .relative()
                        .children(pulse(vim::Pane::List)),
                )
            })
            .child(editor.children(pulse(vim::Pane::Content)))
            .when(sidebar.is_some() && !settled, |row| {
                row.child(
                    div()
                        .absolute()
                        .inset_0()
                        .w(total * fraction)
                        .block_mouse_except_scroll(),
                )
            })
            .when(
                settled && self.commands.is_none() && self.context_menu.is_none(),
                |row| {
                    row.child(Self::sidebar_divider(
                        SidebarPane::Navigation,
                        navigation,
                        navigation,
                        cx,
                    ))
                    .child(Self::sidebar_divider(
                        SidebarPane::Notes,
                        navigation + notes,
                        notes,
                        cx,
                    ))
                },
            )
            .when_some(self.context_menu.as_ref(), |root, menu| {
                root.child(menu.view(palette, window, cx))
            })
            .when_some(self.commands.as_ref(), |root, panel| {
                root.child(panel.view(palette, cx))
            })
    }
}

fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("Noiets").items([
            #[cfg(target_os = "macos")]
            MenuItem::action("Check for Updates…", CheckForUpdates),
            #[cfg(target_os = "macos")]
            MenuItem::separator(),
            MenuItem::action("Quit Noiets", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open Vault…", OpenVault),
            #[cfg(target_os = "macos")]
            MenuItem::action(Command::ExportPdf.label(), ExportPdf),
        ]),
    ]);
}

pub fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let target = args.next().map(PathBuf::from);
    if args.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: noiets [note.md | vault-directory]",
        ));
    }
    let vault = match target {
        Some(path) if path.is_dir() => open_vault::open_directory(&path)?,
        Some(path) => Vault::open_file(path)?,
        None => {
            let root = dirs::data_local_dir()
                .ok_or(io::ErrorKind::NotFound)?
                .join("noiets/Scratchpad");
            fs::create_dir_all(&root)?;
            let mut vault = Vault::open(&root)?;
            if vault.current_path().is_none() {
                match vault.open_note("Writing.md") {
                    Ok(_) => (),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        if !root.join(".trash").try_exists()? {
                            vault.create("Writing.md")?;
                            vault.edit(include_str!("writing.md"))?;
                            vault.save_changes()?;
                            vault.discard_changes()?;
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
            vault
        }
    };
    let title = open_vault::initial_title(&vault);
    #[cfg(target_os = "macos")]
    let updater = updates::prepare();
    gpui_platform::application().run(move |cx| {
        if let Err(err) = theme::register_fonts(cx) {
            eprintln!("Could not register Libron: {err}");
        }
        bind_keys(cx);
        set_menus(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1120.), px(800.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(360.), px(240.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.clone()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: Some(point(px(18.), px(17.))),
                }),
                app_owns_titlebar_drag: cfg!(target_os = "macos"),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| WritingWindow::new(vault, title, window, cx)),
        );
        match opened {
            Err(error) => {
                eprintln!("Cannot open Noiets: {error}");
                std::process::exit(1);
            }
            Ok(_window) => {
                #[cfg(target_os = "macos")]
                updates::register(updater, _window, cx);
                cx.activate(true);
            }
        }
    });
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{Editor, Quit, Vault, WritingWindow, fs, io};
    use gpui::{KeyBinding, TestApp};

    #[test]
    fn open_vault_chooses_one_directory_and_protects_unseen_drafts() -> io::Result<()> {
        use gpui::TestAppContext;
        use noiets_store::LayoutStore;
        let state = tempfile::tempdir()?;
        let old = tempfile::tempdir()?;
        let next = tempfile::tempdir()?;
        let original = old.path().join("One.md");
        let settings = state.path().join("settings.toml");
        fs::write(&settings, "vim = false\nnavigation_width = 185\n")?;
        fs::write(&original, "Saved")?;
        fs::write(old.path().join("Two.md"), "Current")?;
        fs::write(next.path().join("Arrival.md"), "New vault")?;
        let mut vault = Vault::with_cache(old.path(), state.path())?;
        vault.open_note("One.md")?;
        vault.edit("Unsaved")?;
        vault.open_note("Two.md")?;
        let mut app = TestAppContext::single();
        app.update(super::bind_keys);
        app.update(super::set_menus);
        let action = app
            .read(|cx| cx.get_menus().unwrap())
            .into_iter()
            .find(|menu| menu.name == "File")
            .unwrap()
            .items
            .into_iter()
            .find_map(|item| match item {
                gpui::OwnedMenuItem::Action {
                    name,
                    action,
                    disabled: false,
                    ..
                } if name == "Open Vault…" => Some(action),
                _ => None,
            })
            .unwrap();
        let shell = app.add_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Two".into(),
                |_| Ok(LayoutStore::new(state.path())),
                settings.clone(),
                w,
                cx,
            )
        });
        shell
            .update(&mut app, |_, w, cx| w.dispatch_action(action, cx))
            .unwrap();
        app.run_until_parked();
        app.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files && !options.multiple);
            None
        });
        app.run_until_parked();
        assert!(!app.has_pending_prompt());
        app.simulate_keystrokes(shell.into(), "cmd-p d o c s enter");
        let help = app.read(|cx| {
            cx.windows()
                .into_iter()
                .find(|w| w.downcast::<WritingWindow>().is_none())
                .unwrap()
        });
        app.simulate_keystrokes(help, "ctrl-cmd-o");
        app.simulate_path_prompt_response(|_| Some(vec![old.path().to_owned()]));
        app.run_until_parked();
        assert!(!app.has_pending_prompt());
        let choose = |app: &mut TestAppContext, path, answer| {
            app.simulate_keystrokes(shell.into(), "ctrl-cmd-o");
            app.simulate_path_prompt_response(|_| Some(vec![path]));
            app.run_until_parked();
            assert!(app.has_pending_prompt());
            app.simulate_prompt_answer(answer);
            app.run_until_parked();
        };
        choose(&mut app, next.path().join("Missing"), "OK");
        let moved = tempfile::tempdir()?;
        app.simulate_keystrokes(shell.into(), "ctrl-cmd-o");
        app.simulate_path_prompt_response(|_| Some(vec![moved.path().to_owned()]));
        app.run_until_parked();
        moved.close()?;
        app.simulate_prompt_answer("Discard");
        app.run_until_parked();
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("OK");
        app.run_until_parked();
        choose(&mut app, next.path().to_owned(), "Cancel");
        assert_eq!(fs::read_to_string(&original)?, "Saved");
        fs::write(&original, "Changed elsewhere")?;
        choose(&mut app, next.path().to_owned(), "Save");
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("OK");
        app.run_until_parked();
        assert_eq!(fs::read_to_string(&original)?, "Changed elsewhere");
        shell
            .update(&mut app, |s, _, cx| {
                assert!(!s.prompting);
                assert_eq!(
                    s.editor.read(cx).vault().draft_text("One.md".as_ref()),
                    Some("Unsaved")
                );
            })
            .unwrap();
        fs::write(&original, "Saved")?;
        choose(&mut app, next.path().to_owned(), "Save");
        assert_eq!(fs::read_to_string(&original)?, "Unsaved");
        shell
            .update(&mut app, |s, w, cx| {
                use gpui::{Focusable, px};
                assert_eq!(s.title.as_ref(), "Arrival");
                assert_eq!(s.settings_path.as_ref(), Some(&settings));
                assert!(!s.editor.read(cx).vim_enabled());
                assert_eq!(
                    s.sidebar_widths
                        .width(super::SidebarPane::Navigation, px(1000.)),
                    px(185.)
                );
                assert!(s.sidebar.is_some());
                assert!(s.editor.focus_handle(cx).is_focused(w));
                assert_eq!(s.editor.read(cx).vault().text(), Some("New vault"));
            })
            .unwrap();
        Ok(())
    }

    #[test]
    fn open_vault_from_a_single_file_shows_the_saved_or_discarded_version() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let note = root.path().join("Log.md");
        fs::write(root.path().join("Bad.md"), [0xff])?;
        for (answer, expected) in [("Discard", "Original"), ("Save", "Draft")] {
            fs::write(&note, "Original")?;
            let mut vault = Vault::open_file(&note)?;
            vault.edit("Draft")?;
            let mut app = gpui::TestAppContext::single();
            app.update(super::bind_keys);
            let shell = app.add_window(|w, cx| {
                WritingWindow::with_layouts(vault, "Log".into(), |_| unreachable!(), w, cx)
            });
            app.simulate_keystrokes(shell.into(), "ctrl-cmd-o");
            app.simulate_path_prompt_response(|_| Some(vec![root.path().to_owned()]));
            app.run_until_parked();
            app.simulate_prompt_answer(answer);
            app.run_until_parked();
            app.simulate_keystrokes(shell.into(), "cmd-o");
            shell
                .update(&mut app, |s, _, cx| {
                    assert!(s.commands.is_some());
                    assert!(s.sidebar.is_some());
                    assert_eq!(s.editor.read(cx).vault().text(), Some(expected));
                })
                .unwrap();
            assert_eq!(fs::read_to_string(&note)?, expected);
        }
        Ok(())
    }

    #[test]
    fn closing_a_dirty_window_respects_cancel_conflicts_save_and_discard() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let note = root.path().join("Writing.md");
        fs::write(&note, "Original")?;
        let mut app = TestApp::new();
        app.update(|cx| {
            Editor::bind_keys(cx);
            cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        });
        for discard in [false, true] {
            let mut vault = Vault::open_file(&note)?;
            vault.edit("Draft")?;
            let mut shell = app.open_window(|window, cx| {
                WritingWindow::with_layouts(vault, "Writing".into(), |_| unreachable!(), window, cx)
            });
            shell.simulate_keystroke("cmd-q");
            assert!(app.has_pending_prompt());
            app.simulate_prompt_answer("Cancel");
            app.run_until_parked();
            assert_eq!(app.windows().len(), 1);
            assert_eq!(fs::read(&note)?, b"Original");
            fs::write(&note, "Changed elsewhere")?;
            shell.simulate_keystroke("cmd-q");
            app.simulate_prompt_answer("Save");
            app.run_until_parked();
            assert_eq!(app.windows().len(), 1);
            assert!(shell.read(|shell, cx| shell.editor.read(cx).is_dirty()));
            assert_eq!(fs::read(&note)?, b"Changed elsewhere");
            fs::write(&note, "Original")?;
            shell.simulate_keystroke("cmd-q");
            app.simulate_prompt_answer(if discard { "Discard" } else { "Save" });
            app.run_until_parked();
            assert!(app.windows().is_empty());
            assert_eq!(
                fs::read_to_string(&note)?,
                if discard { "Original" } else { "Draft" }
            );
            fs::write(&note, "Original")?;
        }
        Ok(())
    }
}
