use std::path::{Path, PathBuf};

use gpui::{prelude::*, *};
use noiets_core::{TEMPLATES, Vault, is_template};
use noiets_editor::theme::{Metrics, Palette};

use super::switching::SwitchDestination;
use super::view::{FIELD_HEIGHT, TEMPLATE, search_field};
use super::{Field, FieldEvent, Sidebar, WritingWindow, completion, single_line};

const ROW_HEIGHT: Pixels = completion::ROW_HEIGHT;
const VISIBLE_ROWS: f32 = 8.;

pub(super) struct Picker {
    parent: PathBuf,
    destination: SwitchDestination,
    previous: Option<FocusHandle>,
    field: Entity<Field>,
    scroll: ScrollHandle,
    selected: usize,
    _events: Subscription,
    _blur: Subscription,
}

pub(super) fn template_name(path: &Path) -> String {
    single_line(&path.file_stem().unwrap_or_default().to_string_lossy()).into_owned()
}

fn matching_templates<'a>(vault: &'a Vault, query: &str) -> Vec<&'a Path> {
    let prefix = query.trim().to_lowercase();
    let mut matches: Vec<_> = vault
        .summaries()
        .iter()
        .map(|summary| summary.note.path.as_path())
        .filter(|path| is_template(path))
        .filter_map(|path| {
            let name = template_name(path).to_lowercase();
            name.contains(&prefix).then_some((name, path))
        })
        .collect();
    matches.sort_unstable();
    matches.into_iter().map(|(_, path)| path).collect()
}

impl Sidebar {
    pub(super) fn template_field(
        &self,
        vault: &Vault,
        colors: Palette,
        window: &Window,
        cx: &Context<WritingWindow>,
    ) -> Div {
        let Some(picker) = &self.picker else {
            return div();
        };
        let focused = picker.field.focus_handle(cx).is_focused(window);
        search_field(colors, TEMPLATE, focused, &picker.field, false)
            .on_key_down(cx.listener(WritingWindow::template_arrow))
            .when(focused, |field| {
                let available = window.viewport_size().height
                    - px(Metrics::TITLEBAR)
                    - FIELD_HEIGHT
                    - completion::popup_chrome_height();
                field.child(picker.popup(vault, colors, available, cx))
            })
    }
}

impl Picker {
    fn popup(
        &self,
        vault: &Vault,
        colors: Palette,
        available: Pixels,
        cx: &Context<WritingWindow>,
    ) -> Deferred {
        let query = self.field.read(cx).text();
        let matches = matching_templates(vault, query);
        let selected = self.selected.min(matches.len().saturating_sub(1));
        let rows = matches.iter().enumerate().map(|(index, &path)| {
            let field = self.field.entity_id();
            let name = template_name(path);
            let path = path.to_owned();
            div()
                .id(("template-choice", index))
                .h(ROW_HEIGHT)
                .px(px(5.))
                .rounded_sm()
                .truncate()
                .cursor_pointer()
                .when(index == selected, |row| row.bg(rgb(colors.selection)))
                .hover(|row| row.bg(rgb(colors.marker).opacity(0.18)))
                .child(name)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.choose_template(field, &path, w, cx);
                    cx.stop_propagation();
                }))
        });
        let list = div()
            .id("template-choices")
            .max_h(available.clamp(ROW_HEIGHT, ROW_HEIGHT * VISIBLE_ROWS))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(matches.is_empty(), |list| {
                list.child(
                    div()
                        .h(ROW_HEIGHT)
                        .px(px(5.))
                        .text_color(rgb(colors.muted))
                        .truncate()
                        .child(if query.trim().is_empty() {
                            "No templates"
                        } else {
                            "No matching templates"
                        }),
                )
            })
            .children(rows);
        completion::popup(colors, std::iter::once(list))
    }
}

impl WritingWindow {
    pub(in crate::app) fn pick_template(
        &mut self,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &mut self.sidebar else { return };
        if self.prompting || bar.picker.is_some() {
            return;
        }
        let vault = self.editor.read(cx).vault();
        if parent.starts_with(TEMPLATES)
            || !parent.as_os_str().is_empty() && vault.folders().binary_search(&parent).is_err()
        {
            return;
        }
        let Ok(destination) = SwitchDestination::capture(vault, &parent) else {
            return;
        };
        if !bar.visible {
            bar.toggle(cx);
        }
        let field = cx.new(|cx| Field::new("Choose a template", cx));
        let focus = field.focus_handle(cx);
        let field_id = field.entity_id();
        let events = cx.subscribe_in(&field, window, move |this, _, event, w, cx| {
            this.template_event(field_id, *event, w, cx);
        });
        let blur = cx.on_blur(&focus, window, move |this, _, cx| {
            if let Some(bar) = &mut this.sidebar
                && bar
                    .picker
                    .as_ref()
                    .is_some_and(|picker| picker.field.entity_id() == field_id)
            {
                bar.picker = None;
                cx.notify();
            }
        });
        bar.picker = Some(Picker {
            parent,
            destination,
            previous: window.focused(cx),
            field,
            scroll: ScrollHandle::new(),
            selected: 0,
            _events: events,
            _blur: blur,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::app) fn dismiss_template_picker(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(picker) = self.sidebar.as_mut().and_then(|bar| bar.picker.take()) {
            w.focus(
                &picker.previous.unwrap_or_else(|| self.content_focus(cx)),
                cx,
            );
            cx.notify();
        }
    }

    fn active_picker(&mut self, w: &Window, cx: &App) -> Option<&mut Picker> {
        let bar = self.sidebar.as_mut().filter(|bar| bar.visible)?;
        bar.picker
            .as_mut()
            .filter(|picker| picker.field.focus_handle(cx).is_focused(w))
    }

    fn template_event(
        &mut self,
        field: EntityId,
        event: FieldEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.clone();
        let Some(picker) = self
            .active_picker(w, cx)
            .filter(|picker| picker.field.entity_id() == field)
        else {
            return;
        };
        match event {
            FieldEvent::Changed => {
                picker.selected = 0;
                picker.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
            FieldEvent::Cancel => self.dismiss_template_picker(w, cx),
            FieldEvent::Submit => {
                let matches =
                    matching_templates(editor.read(cx).vault(), picker.field.read(cx).text());
                let path = matches
                    .get(picker.selected.min(matches.len().saturating_sub(1)))
                    .map(|path| path.to_path_buf());
                if let Some(path) = path {
                    self.choose_template(field, &path, w, cx);
                }
            }
        }
    }

    fn template_arrow(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.number_of_modifiers() != 0 || !matches!(key.key.as_str(), "up" | "down") {
            return;
        }
        let editor = self.editor.clone();
        let Some(picker) = self.active_picker(w, cx) else {
            return;
        };
        let field = picker.field.read(cx);
        if field.is_composing() {
            return;
        }
        let count = matching_templates(editor.read(cx).vault(), field.text()).len();
        if count > 0 {
            let selected = picker.selected.min(count - 1);
            picker.selected = if key.key == "up" {
                (selected + count - 1) % count
            } else {
                (selected + 1) % count
            };
            picker.scroll.scroll_to_item(picker.selected);
            cx.notify();
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn choose_template(
        &mut self,
        field: EntityId,
        template: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting {
            return;
        }
        let editor = self.editor.clone();
        let Some(picker) = self
            .active_picker(w, cx)
            .filter(|picker| picker.field.entity_id() == field)
        else {
            return;
        };
        let vault = editor.read(cx).vault();
        if !is_template(template) || vault.summary_index(template).is_none() {
            return;
        }
        let parent = picker
            .destination
            .is_current()
            .then(|| picker.parent.clone());
        self.dismiss_template_picker(w, cx);
        if let Some(parent) = parent {
            self.add_note_from_template(&parent, template, w, cx);
        } else if let Some(bar) = &mut self.sidebar {
            bar.message = Some("The destination folder changed. Choose it again.".into());
            cx.notify();
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::{fs, io, path::Path};

    use gpui::{
        Bounds, Focusable, MouseButton, TestApp, TestAppWindow, WindowBounds, WindowOptions, point,
        px, size,
    };
    use noiets_core::{TEMPLATES, Vault};

    use super::{ROW_HEIGHT, WritingWindow};
    use crate::app::sidebar::LayoutStore;

    fn fixture(
        count: usize,
    ) -> io::Result<(
        tempfile::TempDir,
        tempfile::TempDir,
        TestAppWindow<WritingWindow>,
    )> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        fs::create_dir(root.path().join("Work"))?;
        fs::create_dir(root.path().join(TEMPLATES))?;
        for i in 0..count {
            fs::write(
                root.path().join(TEMPLATES).join(format!("Form {i:02}.md")),
                format!("---\nname: Overridden name\n---\nContent {i:02}\n"),
            )?;
        }
        fs::write(root.path().join("Form 99.md"), "Not a template")?;
        let vault = Vault::with_cache(root.path(), state.path())?;
        let mut app = TestApp::new();
        app.update(crate::app::bind_keys);
        let mut shell = app.open_window_with_options(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1120.), px(240.)),
                ))),
                ..Default::default()
            },
            |w, cx| {
                WritingWindow::with_layouts_and_settings(
                    vault,
                    "Vault".into(),
                    |_| Ok(LayoutStore::new(state.path())),
                    state.path().join("settings.toml"),
                    w,
                    cx,
                )
            },
        );
        shell.update(|_, w, _| w.activate_window());
        app.run_until_parked();
        Ok((root, state, shell))
    }

    #[test]
    fn picker_matches_filename_substrings_and_creates_in_the_pinned_folder() -> io::Result<()> {
        let (_root, _state, mut shell) = fixture(12)?;
        shell.update(|s, w, cx| {
            s.focus_filter(w, cx);
        });
        shell.simulate_input("prior search");
        shell.update(|s, w, cx| s.pick_template("Work".into(), w, cx));
        shell.simulate_input("RM 1");
        shell.read(|s, cx| {
            assert_eq!(
                s.sidebar.as_ref().unwrap().filter.read(cx).text(),
                "prior search"
            );
        });
        shell.simulate_keystrokes("down enter");
        shell.read(|s, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert!(bar.picker.is_none());
            let vault = s.editor.read(cx).vault();
            assert_eq!(
                vault.current_path().and_then(Path::parent),
                Some(Path::new("Work"))
            );
            assert!(vault.text().unwrap().contains("Content 11"));
        });
        Ok(())
    }

    #[test]
    fn picker_reveals_arrow_selection_and_clicks_after_wheel_scrolling() -> io::Result<()> {
        let (_root, _state, mut shell) = fixture(12)?;
        let viewport = shell.update(|s, w, cx| {
            s.pick_template("Work".into(), w, cx);
            w.viewport_size()
        });
        assert_eq!(viewport.height, px(240.));
        shell.draw();
        shell.simulate_keystroke("up");
        shell.draw();
        let scroll = shell.read(|s, _| {
            s.sidebar
                .as_ref()
                .unwrap()
                .picker
                .as_ref()
                .unwrap()
                .scroll
                .clone()
        });
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
        assert!(scroll.max_offset().y > px(0.));
        let bounds = scroll.bounds();
        assert!(bounds.bottom() <= viewport.height, "{bounds:?}");
        let row = point(bounds.left() + px(8.), bounds.top() + ROW_HEIGHT / 2.);
        shell.simulate_scroll(row, point(px(0.), px(500.)));
        shell.draw();
        assert_eq!(scroll.offset().y, px(0.));
        shell.simulate_scroll(row, point(px(0.), px(-500.)));
        shell.draw();
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
        shell.simulate_click(
            point(row.x, bounds.bottom() - ROW_HEIGHT / 2.),
            MouseButton::Left,
        );
        shell.read(|s, cx| {
            assert!(s.sidebar.as_ref().unwrap().picker.is_none());
            assert!(
                s.editor
                    .read(cx)
                    .vault()
                    .text()
                    .unwrap()
                    .contains("Content 11")
            );
        });
        Ok(())
    }

    #[test]
    fn picker_dismisses_on_escape_or_blur_and_never_selects_an_empty_result() -> io::Result<()> {
        for count in [0, 1] {
            let (_root, _state, mut shell) = fixture(count)?;
            let pane = shell.update(|s, w, cx| {
                let pane = s.sidebar.as_ref().unwrap().list_focus.clone();
                w.focus(&pane, cx);
                s.pick_template("Work".into(), w, cx);
                pane
            });
            if count == 1 {
                shell.simulate_input("Overridden name");
            }
            shell.simulate_keystroke("enter");
            shell.read(|s, cx| {
                assert!(s.sidebar.as_ref().unwrap().picker.is_some());
                assert!(s.editor.read(cx).vault().current_path().is_none());
            });
            shell.simulate_keystroke("escape");
            shell.update(|s, w, _| {
                assert!(s.sidebar.as_ref().unwrap().picker.is_none());
                assert!(pane.is_focused(w));
            });
            shell.update(|s, w, cx| s.pick_template("Work".into(), w, cx));
            shell.draw();
            shell.update(|s, w, cx| s.choose_note("Form 99.md".into(), w, cx));
            shell.draw();
            shell.read(|s, cx| {
                assert!(s.sidebar.as_ref().unwrap().picker.is_none());
                assert_eq!(
                    s.editor.read(cx).vault().current_path(),
                    Some(Path::new("Form 99.md"))
                );
            });
        }
        Ok(())
    }

    #[test]
    fn picker_reopens_a_hidden_sidebar_and_restores_editor_focus() -> io::Result<()> {
        let (_root, _state, mut shell) = fixture(1)?;
        let editor = shell.update(|s, w, cx| {
            let editor = s.content_focus(cx);
            s.toggle_sidebar(w, cx);
            assert!(!s.sidebar.as_ref().unwrap().visible);
            s.pick_template(Default::default(), w, cx);
            let bar = s.sidebar.as_ref().unwrap();
            assert!(bar.visible);
            assert!(
                bar.picker
                    .as_ref()
                    .unwrap()
                    .field
                    .focus_handle(cx)
                    .is_focused(w)
            );
            editor
        });
        shell.simulate_keystroke("escape");
        shell.update(|s, w, _| {
            assert!(s.sidebar.as_ref().unwrap().picker.is_none());
            assert!(editor.is_focused(w));
        });
        shell.update(|s, w, cx| {
            s.pick_template(Default::default(), w, cx);
            s.toggle_sidebar(w, cx);
            let bar = s.sidebar.as_ref().unwrap();
            assert!(!bar.visible);
            assert!(bar.picker.is_none());
            assert!(editor.is_focused(w));
        });
        Ok(())
    }

    #[test]
    fn picker_rejects_invalid_or_replaced_destination_folders() -> io::Result<()> {
        let (root, _state, mut shell) = fixture(1)?;
        for invalid in [TEMPLATES, "Form 99.md", "Missing", "Work/.."] {
            shell.update(|s, w, cx| {
                s.pick_template(invalid.into(), w, cx);
                assert!(s.sidebar.as_ref().unwrap().picker.is_none());
            });
        }
        shell.update(|s, w, cx| s.pick_template("Work".into(), w, cx));
        fs::rename(root.path().join("Work"), root.path().join("Former Work"))?;
        fs::create_dir(root.path().join("Work"))?;
        shell.simulate_keystroke("enter");
        shell.read(|s, cx| {
            assert!(s.sidebar.as_ref().unwrap().picker.is_none());
            assert!(s.editor.read(cx).vault().current_path().is_none());
        });
        assert_eq!(fs::read_dir(root.path().join("Work"))?.count(), 0);
        Ok(())
    }
}
