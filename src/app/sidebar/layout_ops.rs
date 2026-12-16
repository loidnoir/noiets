use super::*;

impl Sidebar {
    fn save_layout_change(&mut self, layouts: Vec<SavedLayout>, verb: &str) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        match store.save_if_unchanged(&self.layouts, &layouts) {
            Ok(()) => {
                self.layouts = layouts;
                self.message = None;
                true
            }
            Err(err) => {
                self.message = Some(format!("Cannot {verb} layout: {err}"));
                false
            }
        }
    }
}

impl WritingWindow {
    pub(super) fn request_rename_layout(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.prompting
            && self
                .sidebar
                .as_ref()
                .is_some_and(|bar| bar.visible && index < bar.layouts.len())
        {
            self.show_rename_layout(index, window, cx);
        }
    }

    pub(in crate::app) fn rename_layout(
        &mut self,
        index: usize,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.sidebar.as_mut().filter(|bar| bar.visible) else {
            return;
        };
        let Some(current) = bar.layouts.get(index) else {
            return;
        };
        let name = name.trim();
        if name == current.name {
            bar.message = None;
        } else if name.is_empty()
            || bar
                .layouts
                .iter()
                .enumerate()
                .any(|(i, layout)| i != index && layout.name.eq_ignore_ascii_case(name))
        {
            bar.message = Some("Choose a unique layout name.".into());
        } else {
            let mut layouts = bar.layouts.clone();
            layouts[index].name = name.to_owned();
            if bar.save_layout_change(layouts, "rename") && bar.tree_focus.is_focused(window) {
                bar.reveal_tree_cursor();
            }
        }
        cx.notify();
    }

    pub(super) fn request_delete_layout(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting {
            return;
        }
        let Some(layout) = self
            .sidebar
            .as_ref()
            .filter(|bar| bar.visible)
            .and_then(|bar| bar.layouts.get(index))
            .cloned()
        else {
            return;
        };
        let root = self.editor.read(cx).vault().root().to_owned();
        self.prompting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Delete layout “{}”?", layout.name),
            Some("This removes the saved search only. Notes are not affected."),
            &["Delete Layout", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = answer.await == Ok(0);
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                if confirmed && this.editor.read(cx).vault().root() == root {
                    this.delete_layout(index, &layout, window, cx);
                }
            });
        })
        .detach();
    }

    fn delete_layout(
        &mut self,
        index: usize,
        layout: &SavedLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.sidebar.as_mut() else {
            return;
        };
        if bar.layouts.get(index) != Some(layout) {
            bar.message =
                Some("Cannot delete layout: the layout changed before confirmation.".into());
            cx.notify();
            return;
        }
        let mut layouts = bar.layouts.clone();
        layouts.remove(index);
        if bar.save_layout_change(layouts, "delete") {
            if let Location::Layout(current) = &mut bar.location {
                match (*current).cmp(&index) {
                    std::cmp::Ordering::Equal => bar.location = Location::Search,
                    std::cmp::Ordering::Greater => *current -= 1,
                    std::cmp::Ordering::Less => {}
                }
            }
            if let Location::Layout(current) = &mut bar.tree_cursor {
                match (*current).cmp(&index) {
                    std::cmp::Ordering::Equal => {
                        bar.tree_cursor = bar
                            .layouts
                            .len()
                            .checked_sub(1)
                            .map_or(Location::Search, |last| Location::Layout(index.min(last)));
                    }
                    std::cmp::Ordering::Greater => *current -= 1,
                    std::cmp::Ordering::Less => {}
                }
            }
            bar.cancel_tree_operator();
            if bar.tree_focus.is_focused(window) {
                bar.reveal_tree_cursor();
            }
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{LayoutStore, Location, SavedLayout, Vault, WritingWindow};
    use gpui::{Focusable, MouseButton, TestApp, point, px};
    use std::{fs, io};

    #[test]
    fn layout_menu_renames_and_deletes_only_the_saved_search() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let note = root.path().join("Home.md");
        fs::write(&note, "Saved")?;
        let mut vault = Vault::with_cache(root.path(), state.path())?;
        vault.open_note("Home.md")?;
        vault.edit("Draft")?;
        let store = LayoutStore::new(state.path());
        let mut layouts = [
            SavedLayout {
                name: "First".into(),
                query: "other".into(),
            },
            SavedLayout {
                name: "Second".into(),
                query: "home".into(),
            },
        ];
        store.save(&layouts)?;
        let mut app = TestApp::new();
        app.update(super::super::super::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Home".into(),
                |_| Ok(LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.update(|s, w, cx| s.browse(Location::Layout(1), w, cx));
        let first_layout = point(px(40.), px(160.));
        shell.simulate_click(first_layout, MouseButton::Right);
        assert!(shell.read(|s, _| s.context_menu.is_some()));
        shell.simulate_keystroke("enter");
        assert!(shell.read(|s, _| s.commands.is_some()));
        shell.simulate_input("Renamed");
        shell.simulate_keystroke("enter");
        layouts[0].name = "Renamed".into();
        assert_eq!(store.load()?, layouts);
        for answer in ["Cancel", "Delete Layout"] {
            shell.simulate_click(first_layout, MouseButton::Right);
            assert!(shell.read(|s, _| s.context_menu.is_some()));
            shell.simulate_keystrokes("down enter");
            assert!(app.has_pending_prompt());
            assert_eq!(store.load()?, layouts);
            app.simulate_prompt_answer(answer);
            app.run_until_parked();
        }
        assert_eq!(store.load()?, layouts[1..]);
        shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert_eq!(bar.location, Location::Layout(0));
            assert_eq!(bar.tree_cursor, Location::Layout(0));
            assert_eq!(bar.filter.read(cx).text(), "home");
            assert!(bar.filter.focus_handle(cx).is_focused(w));
            s.request_delete_layout(0, w, cx);
        });
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Delete Layout");
        app.run_until_parked();
        assert!(store.load()?.is_empty());
        shell.read(|s, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            assert_eq!(bar.location, Location::Search);
            assert_eq!(bar.tree_cursor, Location::Search);
            assert_eq!(bar.filter.read(cx).text(), "home");
            assert_eq!(s.editor.read(cx).vault().text(), Some("Draft"));
        });
        assert_eq!(fs::read_to_string(note)?, "Saved");
        Ok(())
    }

    #[test]
    fn layout_rename_preserves_the_query_and_stale_edits_do_not_overwrite_disk() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let store = LayoutStore::new(state.path());
        let mut layouts = [
            SavedLayout {
                name: "First".into(),
                query: "one".into(),
            },
            SavedLayout {
                name: "Second".into(),
                query: "two".into(),
            },
        ];
        store.save(&layouts)?;
        let vault = Vault::with_cache(root.path(), state.path())?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts(
                vault,
                "Vault".into(),
                |_| Ok(LayoutStore::new(state.path())),
                w,
                cx,
            )
        });
        for invalid in [" ", " SECOND "] {
            shell.update(|s, w, cx| s.rename_layout(0, invalid, w, cx));
            assert!(shell.read(|s, _| s.sidebar.as_ref().unwrap().message.is_some()));
            assert_eq!(store.load()?, layouts);
        }
        shell.update(|s, w, cx| s.rename_layout(0, " Updated ", w, cx));
        layouts[0].name = "Updated".into();
        assert_eq!(store.load()?, layouts);

        shell.update(|s, w, cx| s.request_delete_layout(0, w, cx));
        assert!(app.has_pending_prompt());
        let mut external = layouts.clone();
        external[0].name = "Elsewhere".into();
        store.save(&external)?;
        app.simulate_prompt_answer("Delete Layout");
        app.run_until_parked();
        assert_eq!(store.load()?, external);
        shell.read(|s, _| {
            let bar = s.sidebar.as_ref().unwrap();
            assert_eq!(bar.layouts, layouts);
            assert!(
                bar.message
                    .as_deref()
                    .unwrap()
                    .starts_with("Cannot delete layout:")
            );
        });
        shell.update(|s, w, cx| s.rename_layout(0, "Different", w, cx));
        assert_eq!(store.load()?, external);
        shell.read(|s, _| {
            let bar = s.sidebar.as_ref().unwrap();
            assert_eq!(bar.layouts, layouts);
            assert!(
                bar.message
                    .as_deref()
                    .unwrap()
                    .starts_with("Cannot rename layout:")
            );
        });
        Ok(())
    }
}
