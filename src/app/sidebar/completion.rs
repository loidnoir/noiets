use std::{collections::BTreeMap, ops::Range};

use super::{Field, Location, Query, Sidebar, WritingWindow};
use gpui::{prelude::*, *};
use noiets_core::{TEMPLATES, Vault, is_template};
use noiets_editor::theme::Palette;

const KEYS: [&str; 4] = ["tag:", "title:", "folder:", "sort:"];
const SORT_VALUES: [&str; 4] = ["date:desc", "date:asc", "modified:desc", "modified:asc"];
const LIMIT: usize = 8;
pub(super) const ROW_HEIGHT: Pixels = px(23.);
const POPUP_GAP: Pixels = px(3.);
const POPUP_PADDING: Pixels = px(3.);

pub(super) struct Completion {
    selected: usize,
    dismissed: bool,
    _keys: Subscription,
}

impl Completion {
    pub(super) fn new(
        field: &Entity<Field>,
        window: &mut Window,
        cx: &mut Context<WritingWindow>,
    ) -> Self {
        cx.observe_in(field, window, |this, field, window, cx| {
            if let Some(bar) = &mut this.sidebar {
                bar.completion.reset();
                if field.focus_handle(cx).is_focused(window) {
                    cx.notify();
                }
            }
        })
        .detach();
        cx.on_blur(&field.focus_handle(cx), window, |this, _, cx| {
            if let Some(bar) = &mut this.sidebar {
                bar.completion.reset();
                cx.notify();
            }
        })
        .detach();
        let owner = window.window_handle();
        let shell = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let key = &event.keystroke;
            if window.window_handle() == owner
                && key.modifiers.number_of_modifiers() == 0
                && matches!(key.key.as_str(), "up" | "down" | "enter" | "tab" | "escape")
            {
                let _ = shell.update(cx, |this, cx| {
                    this.filter_completion_key(&key.key, window, cx)
                });
            }
        });
        Self {
            selected: 0,
            dismissed: false,
            _keys: keys,
        }
    }

    fn reset(&mut self) {
        self.selected = 0;
        self.dismissed = false;
    }
}

struct Suggestions {
    caret: usize,
    range: Range<usize>,
    entries: Vec<String>,
}

fn term_at(text: &str, caret: usize) -> Range<usize> {
    let mut start = 0;
    let mut quoted = false;
    for (i, ch) in text.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch.is_whitespace() {
            if i >= caret {
                return start..i;
            }
            start = i + ch.len_utf8();
        }
    }
    start..text.len()
}

impl Sidebar {
    fn filter_suggestions(&self, vault: &Vault, window: &Window, cx: &App) -> Option<Suggestions> {
        if !self.visible
            || self.completion.dismissed
            || !self.filter.focus_handle(cx).is_focused(window)
        {
            return None;
        }
        let field = self.filter.read(cx);
        let caret = field.completion_caret()?;
        let text = field.text();
        let range = term_at(text, caret);
        let prefix = &text[range.start..caret];
        if prefix.is_empty() {
            return None;
        }
        let trash = self.location == Location::Trash;
        let templates = self.location == Location::Templates;
        let entries = if let Some((key, value)) = prefix.split_once(':') {
            let key = key.to_ascii_lowercase();
            let notes = (0..vault.summaries().len())
                .filter(|_| !trash)
                .map(|ix| &self.summary(vault, ix).note)
                .filter(|note| is_template(&note.path) == templates)
                .chain(
                    self.trash
                        .entries
                        .iter()
                        .filter(|_| trash)
                        .flat_map(|entry| entry.notes.iter().map(|summary| &summary.note)),
                );
            let at_end = caret == range.end;
            match key.as_str() {
                "tag" => value_entries(
                    &key,
                    value,
                    at_end,
                    notes.flat_map(|note| note.tags.iter().map(String::as_str)),
                ),
                "title" => value_entries(
                    &key,
                    value,
                    at_end,
                    notes.flat_map(|note| {
                        let stem = note
                            .path
                            .file_stem()
                            .filter(|_| templates)
                            .and_then(|s| s.to_str());
                        std::iter::once(note.name.as_str()).chain(stem)
                    }),
                ),
                "folder" if trash => value_entries(
                    &key,
                    value,
                    at_end,
                    self.trash.entries.iter().flat_map(|entry| {
                        entry
                            .original
                            .ancestors()
                            .skip(usize::from(!entry.is_folder))
                            .chain(
                                entry
                                    .notes
                                    .iter()
                                    .flat_map(|summary| summary.note.path.ancestors().skip(1)),
                            )
                            .filter_map(|path| path.to_str())
                    }),
                ),
                "folder" => value_entries(
                    &key,
                    value,
                    at_end,
                    vault
                        .folders()
                        .iter()
                        .filter(|path| path.starts_with(TEMPLATES) == templates)
                        .filter_map(|path| path.to_str()),
                ),
                "sort" if !trash => {
                    let prefix = Query::unquote(value);
                    let complete = at_end && value.matches('"').count().is_multiple_of(2);
                    SORT_VALUES
                        .into_iter()
                        .filter(|option| {
                            option.starts_with(&prefix) && (!complete || *option != prefix)
                        })
                        .map(|option| Query::value(&key, option))
                        .collect()
                }
                _ => return None,
            }
        } else if prefix.chars().all(|ch| ch.is_ascii_alphabetic()) {
            let lower = prefix.to_ascii_lowercase();
            KEYS.into_iter()
                .filter(|key| {
                    (!trash || *key != "sort:")
                        && key.starts_with(&lower)
                        && !key.eq_ignore_ascii_case(&text[range.clone()])
                })
                .map(str::to_owned)
                .collect()
        } else {
            return None;
        };
        (!entries.is_empty()).then_some(Suggestions {
            caret,
            range,
            entries,
        })
    }

    pub(super) fn filter_completion_popup(
        &self,
        vault: &Vault,
        colors: Palette,
        window: &Window,
        cx: &Context<WritingWindow>,
    ) -> Option<Deferred> {
        let suggestions = self.filter_suggestions(vault, window, cx)?;
        let source = SharedString::from(self.filter.read(cx).text().to_owned());
        let selected = self.completion.selected.min(suggestions.entries.len() - 1);
        let rows = suggestions
            .entries
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let entry = SharedString::from(entry);
                let picked = entry.clone();
                let source = source.clone();
                let range = suggestions.range.clone();
                div()
                    .id(("filter-suggestion", ix))
                    .h(ROW_HEIGHT)
                    .px(px(5.))
                    .rounded_sm()
                    .truncate()
                    .cursor_pointer()
                    .when(ix == selected, |row| row.bg(rgb(colors.selection)))
                    .hover(|row| row.bg(rgb(colors.marker).opacity(0.18)))
                    .child(entry)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let Some(bar) = &this.sidebar else { return };
                        if bar.visible && bar.filter.focus_handle(cx).is_focused(w) {
                            bar.filter.update(cx, |field, cx| {
                                if field.text() == source.as_ref()
                                    && field.completion_caret() == Some(suggestions.caret)
                                {
                                    field.replace_completion(range.clone(), &picked, w, cx);
                                }
                            });
                        }
                        cx.stop_propagation();
                    }))
            });
        Some(popup(colors, rows))
    }
}

pub(super) fn popup_chrome_height() -> Pixels {
    POPUP_GAP + (POPUP_PADDING + px(1.)) * 2.
}

pub(super) fn popup(colors: Palette, rows: impl IntoIterator<Item = impl IntoElement>) -> Deferred {
    deferred(
        div()
            .absolute()
            .top(relative(1.))
            .left_0()
            .w_full()
            .pt(POPUP_GAP)
            .child(
                div()
                    .occlude()
                    .p(POPUP_PADDING)
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors.marker).opacity(0.30))
                    .bg(rgb(colors.bg))
                    .text_color(rgb(colors.text))
                    .text_size(px(12.))
                    .line_height(ROW_HEIGHT)
                    .shadow_sm()
                    .children(rows),
            ),
    )
}

fn folder_basename(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn value_entries<'a>(
    key: &str,
    value: &str,
    at_end: bool,
    values: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let prefix = Query::unquote(value);
    let bare_folder = key == "folder" && !prefix.contains('/');
    let rooted = key == "folder" && prefix.starts_with('/');
    let prefix = if rooted {
        prefix.trim_start_matches('/')
    } else {
        prefix.as_str()
    };
    let complete = at_end && value.matches('"').count().is_multiple_of(2);
    let mut entries = BTreeMap::new();
    for value in values {
        if value.is_empty() || value.chars().any(char::is_control) {
            continue;
        }
        let lower = value.to_lowercase();
        if !bare_folder && complete && lower == prefix {
            return Vec::new();
        }
        let matches = if bare_folder {
            folder_basename(&lower).contains(prefix)
        } else {
            lower.starts_with(prefix)
        };
        if matches {
            entries.entry(lower).or_insert(value);
            if !bare_folder && entries.len() > LIMIT {
                entries.pop_last();
            }
        }
    }
    let exact_folder = if bare_folder && complete {
        entries.get_key_value(prefix)
    } else {
        None
    };
    if exact_folder.is_some() && entries.len() == 1 {
        return Vec::new();
    }
    exact_folder
        .into_iter()
        .chain(entries.iter().filter(|entry| Some(*entry) != exact_folder))
        .take(LIMIT)
        .map(|(lower, value)| {
            let ambiguous_root = bare_folder
                && !lower.contains('/')
                && entries
                    .keys()
                    .any(|path| path != lower && folder_basename(path).contains(lower));
            if rooted || ambiguous_root {
                Query::value(key, &format!("/{value}"))
            } else {
                Query::value(key, value)
            }
        })
        .collect()
}

impl WritingWindow {
    fn filter_completion_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.sidebar else { return };
        let Some(suggestions) = bar.filter_suggestions(self.editor.read(cx).vault(), window, cx)
        else {
            return;
        };
        let count = suggestions.entries.len();
        let selected = bar.completion.selected.min(count - 1);
        match key {
            "up" => bar.completion.selected = (selected + count - 1) % count,
            "down" => bar.completion.selected = (selected + 1) % count,
            "escape" => bar.completion.dismissed = true,
            "enter" | "tab" => bar.filter.update(cx, |field, cx| {
                field.replace_completion(
                    suggestions.range,
                    &suggestions.entries[selected],
                    window,
                    cx,
                );
            }),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::super::{LayoutStore, Location, Vault, WritingWindow, view};
    use gpui::{Focusable, MouseButton, TestApp, TestAppWindow, point, px};
    use std::{fs, io, path::Path};

    struct Fixture {
        root: tempfile::TempDir,
        state: tempfile::TempDir,
        shell: TestAppWindow<WritingWindow>,
    }

    impl Fixture {
        fn new() -> io::Result<Self> {
            Self::with_extra_notes(&[])
        }

        fn with_extra_notes(notes: &[(&str, &str)]) -> io::Result<Self> {
            let root = tempfile::tempdir()?;
            let state = tempfile::tempdir()?;
            fs::create_dir_all(root.path().join("Work Space/Empty"))?;
            for (path, note) in [
                ("Zones/Studio/North Pier/April", "Day.md"),
                ("Zones/Notes/North Pier", "Log.md"),
            ]
            .into_iter()
            .chain(notes.iter().copied())
            {
                let dir = root.path().join(path);
                fs::create_dir_all(&dir)?;
                let text = if path == ".templates" {
                    "---\nname: Boilerplate\n---\nRecording"
                } else {
                    "Recording"
                };
                fs::write(dir.join(note), text)?;
            }
            fs::write(root.path().join("Home.md"), "Home")?;
            fs::write(
                root.path().join("Work Space/Other.md"),
                "---\nname: Saved name\ntags: [apricot]\n---\nBody",
            )?;
            let mut vault = Vault::with_cache(root.path(), state.path())?;
            vault.open_note("Home.md")?;
            vault.edit("---\nname: Draft Title\ntags: [apple, 'apricot jam']\n---\nDraft")?;
            let mut app = TestApp::new();
            app.update(crate::app::bind_keys);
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
            shell.update(|s, w, cx| s.browse(Location::Search, w, cx));
            Ok(Self { root, state, shell })
        }

        fn text(&self) -> String {
            self.shell.read(|s, cx| {
                s.sidebar
                    .as_ref()
                    .unwrap()
                    .filter
                    .read(cx)
                    .text()
                    .to_owned()
            })
        }

        fn filter_focused(&mut self) -> bool {
            self.shell.update(|s, w, cx| {
                s.sidebar
                    .as_ref()
                    .unwrap()
                    .filter
                    .focus_handle(cx)
                    .is_focused(w)
            })
        }
    }

    #[test]
    fn folder_search_finds_names_at_any_depth_and_completes_distinct_paths() -> io::Result<()> {
        let mut fixture = Fixture::new()?;
        fixture.shell.simulate_input("folder:piER");
        fixture.shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            let entries = bar
                .filter_suggestions(s.editor.read(cx).vault(), w, cx)
                .unwrap()
                .entries;
            assert_eq!(bar.results.len(), 2);
            assert_eq!(
                entries,
                [
                    "folder:\"Zones/Notes/North Pier\"",
                    "folder:\"Zones/Studio/North Pier\""
                ]
            );
        });
        fixture.shell.simulate_keystrokes("down tab");
        assert_eq!(fixture.text(), "folder:\"Zones/Studio/North Pier\"");
        fixture.shell.read(|s, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            let vault = s.editor.read(cx).vault();
            assert_eq!(bar.results.len(), 1);
            assert_eq!(bar.summary(vault, bar.results[0]).note.name, "Day");
        });
        fixture.shell.simulate_keystrokes("cmd-a backspace");
        fixture.shell.simulate_input("folder:\"north pier\"");
        assert_eq!(
            fixture
                .shell
                .read(|s, _| s.sidebar.as_ref().unwrap().results.len()),
            2
        );
        Ok(())
    }

    #[test]
    fn exact_folder_name_completes_both_root_and_nested_paths() -> io::Result<()> {
        let mut fixture =
            Fixture::with_extra_notes(&[("Work", "Root.md"), ("Archive/Work", "Nested.md")])?;
        for (keys, query, note) in [
            ("tab", "folder:/Work", "Root"),
            ("down tab", "folder:Archive/Work", "Nested"),
        ] {
            fixture.shell.simulate_input("folder:Work");
            fixture.shell.update(|s, w, cx| {
                let bar = s.sidebar.as_ref().unwrap();
                let entries = bar
                    .filter_suggestions(s.editor.read(cx).vault(), w, cx)
                    .unwrap()
                    .entries;
                assert_eq!(bar.results.len(), 3);
                assert_eq!(
                    entries,
                    [
                        "folder:/Work",
                        "folder:Archive/Work",
                        "folder:\"Work Space\""
                    ]
                );
            });
            fixture.shell.simulate_keystrokes(keys);
            assert_eq!(fixture.text(), query);
            fixture.shell.update(|s, w, cx| {
                let bar = s.sidebar.as_ref().unwrap();
                let vault = s.editor.read(cx).vault();
                assert_eq!(bar.results.len(), 1);
                assert_eq!(bar.summary(vault, bar.results[0]).note.name, note);
                assert!(bar.filter_suggestions(vault, w, cx).is_none());
            });
            fixture.shell.simulate_keystrokes("cmd-a backspace");
        }
        Ok(())
    }

    #[test]
    fn template_completions_are_isolated_from_regular_search() -> io::Result<()> {
        let mut fixture = Fixture::with_extra_notes(&[(".templates", "Draft Template.md")])?;
        for (location, expected) in [
            (Location::Search, "title:\"Draft Title\""),
            (Location::Templates, "title:\"Draft Template\""),
        ] {
            fixture.shell.update(|s, w, cx| {
                s.browse(location, w, cx);
                s.focus_filter(w, cx);
            });
            fixture.shell.simulate_input("title:Dra");
            fixture.shell.update(|s, w, cx| {
                let bar = s.sidebar.as_ref().unwrap();
                let entries = bar
                    .filter_suggestions(s.editor.read(cx).vault(), w, cx)
                    .unwrap()
                    .entries;
                assert_eq!(entries, [expected]);
                assert_eq!(bar.results.len(), 1);
            });
        }
        Ok(())
    }

    #[test]
    fn trash_folder_completion_includes_ancestors_of_contained_notes() -> io::Result<()> {
        let mut fixture = Fixture::new()?;
        fixture.shell.update(|s, w, cx| {
            let target = s.editor.read(cx).vault().trash_target(Path::new("Zones"))?;
            s.editor
                .update(cx, |editor, cx| editor.move_to_trash(&target, false, cx))?;
            s.browse(Location::Trash, w, cx);
            Ok::<_, io::Error>(())
        })?;
        fixture.shell.simulate_keystroke("cmd-f");
        for query in ["so", "sort:"] {
            fixture.shell.simulate_input(query);
            fixture.shell.update(|s, w, cx| {
                let bar = s.sidebar.as_ref().unwrap();
                assert!(
                    bar.filter_suggestions(s.editor.read(cx).vault(), w, cx)
                        .is_none(),
                    "unexpected popup in Trash for {query:?}"
                );
            });
            fixture.shell.simulate_keystrokes("cmd-a backspace");
        }
        fixture.shell.simulate_input("folder:Studio");
        fixture.shell.simulate_keystroke("tab");
        assert_eq!(fixture.text(), "folder:Zones/Studio");
        fixture.shell.read(|s, _| {
            let bar = s.sidebar.as_ref().unwrap();
            assert_eq!(bar.results.len(), 1);
            assert_eq!(
                bar.trash.entries[bar.results[0]].original,
                Path::new("Zones")
            );
        });
        Ok(())
    }

    #[test]
    fn sort_completion_accepts_the_key_and_ordered_value_prefixes() -> io::Result<()> {
        let mut fixture = Fixture::new()?;
        fixture.shell.simulate_input("so");
        fixture.shell.simulate_keystroke("tab");
        assert_eq!(fixture.text(), "sort:");
        fixture.shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            let entries = bar
                .filter_suggestions(s.editor.read(cx).vault(), w, cx)
                .unwrap()
                .entries;
            assert_eq!(
                entries,
                [
                    "sort:date:desc",
                    "sort:date:asc",
                    "sort:modified:desc",
                    "sort:modified:asc"
                ]
            );
        });
        fixture.shell.simulate_input("\"DATE:d");
        fixture.shell.simulate_keystroke("tab");
        assert_eq!(fixture.text(), "sort:date:desc");
        fixture.shell.simulate_keystroke("escape");
        assert!(!fixture.filter_focused());
        Ok(())
    }

    #[test]
    fn filter_completion_keys_accept_vault_values_and_keep_the_open_draft() -> io::Result<()> {
        let mut fixture = Fixture::new()?;
        fixture.shell.simulate_input("ta");
        fixture.shell.simulate_keystroke("tab");
        assert_eq!(fixture.text(), "tag:");
        fixture.shell.simulate_input("ap");
        fixture.shell.simulate_keystrokes("up down up enter");
        assert_eq!(fixture.text(), "tag:\"apricot jam\"");
        assert!(fixture.filter_focused());
        fixture.shell.read(|s, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            let vault = s.editor.read(cx).vault();
            assert_eq!(bar.results.len(), 1);
            assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
            assert!(vault.is_dirty());
        });
        assert_eq!(
            fs::read_to_string(fixture.root.path().join("Home.md"))?,
            "Home"
        );
        assert!(LayoutStore::new(fixture.state.path()).load()?.is_empty());
        Ok(())
    }

    #[test]
    fn filter_completion_replaces_only_the_quoted_term_at_the_caret() -> io::Result<()> {
        let mut fixture = Fixture::new()?;
        fixture
            .shell
            .simulate_input("lead title:\"Draft Tjunk\" after");
        fixture.shell.simulate_keystrokes(&["left"; 11].join(" "));
        fixture.shell.simulate_keystroke("enter");
        assert_eq!(fixture.text(), "lead title:\"Draft Title\" after");
        fixture.shell.simulate_input("!");
        assert_eq!(fixture.text(), "lead title:\"Draft Title\"! after");
        Ok(())
    }

    #[test]
    fn filter_completion_dismisses_before_filter_escape_and_leaves_cmd_enter_alone()
    -> io::Result<()> {
        let mut fixture = Fixture::new()?;
        for query in ["", "Body", "text:B", "sort:desc"] {
            fixture.shell.simulate_keystrokes("cmd-a backspace");
            fixture.shell.simulate_input(query);
            fixture.shell.simulate_keystroke("escape");
            assert!(!fixture.filter_focused(), "unexpected popup for {query:?}");
            fixture.shell.update(|s, w, cx| s.focus_filter(w, cx));
        }
        fixture.shell.simulate_keystrokes("cmd-a backspace");
        fixture.shell.simulate_input("folder:W");
        fixture.shell.simulate_keystroke("escape");
        assert!(fixture.filter_focused());
        fixture.shell.simulate_keystroke("escape");
        assert!(!fixture.filter_focused());
        fixture.shell.update(|s, w, cx| s.focus_filter(w, cx));
        fixture.shell.simulate_keystrokes("cmd-a backspace");
        fixture.shell.simulate_input("tag:apricot");
        fixture.shell.simulate_keystroke("escape");
        assert!(!fixture.filter_focused());
        fixture.shell.update(|s, w, cx| s.focus_filter(w, cx));
        fixture.shell.simulate_keystrokes("cmd-a backspace");
        fixture.shell.simulate_input("tit");
        fixture.shell.simulate_keystroke("cmd-enter");
        fixture
            .shell
            .read(|s, _| assert!(s.sidebar.as_ref().unwrap().naming));
        assert_eq!(fixture.text(), "tit");
        Ok(())
    }

    #[test]
    fn filter_completion_defers_to_marked_text_and_accepts_a_mouse_click() -> io::Result<()> {
        use gpui::EntityInputHandler;
        let mut fixture = Fixture::new()?;
        fixture.shell.simulate_input("folder:");
        fixture.shell.update(|s, w, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            bar.filter.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "仮", None, w, cx);
            });
            assert!(
                bar.filter_suggestions(s.editor.read(cx).vault(), w, cx)
                    .is_none()
            );
        });
        fixture.shell.simulate_keystroke("down");
        fixture.shell.update(|s, w, cx| {
            s.sidebar.as_ref().unwrap().filter.update(cx, |field, cx| {
                assert!(field.marked_text_range(w, cx).is_some());
                field.replace_text_in_range(None, "Work", w, cx);
            });
        });
        assert_eq!(fixture.text(), "folder:Work");
        let row = fixture.shell.update(|_, w, _| {
            point(
                w.viewport_size().width * view::NAVIGATION_WIDTH + px(24.),
                px(92.),
            )
        });
        fixture.shell.simulate_click(row, MouseButton::Left);
        assert_eq!(fixture.text(), "folder:\"Work Space\"");
        assert!(fixture.filter_focused());
        fixture.shell.read(|s, cx| {
            let bar = s.sidebar.as_ref().unwrap();
            let vault = s.editor.read(cx).vault();
            assert_eq!(bar.results.len(), 1);
            assert_eq!(bar.summary(vault, bar.results[0]).note.name, "Saved name");
            assert_eq!(vault.current_path(), Some(Path::new("Home.md")));
        });
        Ok(())
    }
}
