use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use gpui::{Context, Focusable, Window};
use noiets_core::{NoteSummary, Vault, is_template};

use super::{Location, Sidebar, WritingWindow, sort_key};

const QUICK_OPEN_LIMIT: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum Destination {
    Layout(usize),
    Note(PathBuf),
    Tag(String),
}

pub(in crate::app) struct ResultRow {
    pub(in crate::app) title: String,
    pub(in crate::app) subtitle: String,
    pub(in crate::app) destination: Destination,
}

impl Sidebar {
    pub(in crate::app) fn quick_open(&self, vault: &Vault, query: &str) -> Vec<ResultRow> {
        if vault.is_single_file() {
            return Vec::new();
        }
        let query = query.trim().to_lowercase();
        let mut layouts: Vec<_> = self
            .layouts
            .iter()
            .enumerate()
            .filter_map(|(index, layout)| {
                let name = layout.name.to_lowercase();
                let rank = if query.is_empty() || name == query {
                    0
                } else if name.starts_with(&query) {
                    1
                } else if name.contains(&query) {
                    2
                } else {
                    return None;
                };
                Some((rank, index, layout))
            })
            .collect();
        layouts.sort_by_key(|&(rank, _, _)| rank);
        let mut rows: Vec<_> = layouts
            .into_iter()
            .take(QUICK_OPEN_LIMIT)
            .map(|(_, index, layout)| ResultRow {
                title: layout.name.clone(),
                subtitle: layout.query.clone(),
                destination: Destination::Layout(index),
            })
            .collect();
        let remaining = QUICK_OPEN_LIMIT - rows.len();
        if remaining == 0 {
            return rows;
        }
        let nested = format!("/{query}");
        let mut notes: Vec<_> = effective_summaries(vault)
            .filter_map(|item| {
                if query.is_empty() {
                    return Some((0, item));
                }
                let title = item.note.name.to_lowercase();
                let stem = item
                    .note
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                let rank = if title.starts_with(&query) || stem.starts_with(&query) {
                    0
                } else if title.contains(&query) || stem.contains(&query) {
                    1
                } else {
                    let path = item.note.path.to_string_lossy().to_lowercase();
                    if path.starts_with(&query) {
                        2
                    } else if path.contains(&nested) {
                        3
                    } else {
                        return None;
                    }
                };
                Some((rank, item))
            })
            .collect();
        notes.sort_unstable_by(|(left, a), (right, b)| {
            (left, sort_key(a)).cmp(&(right, sort_key(b)))
        });
        rows.extend(
            notes
                .into_iter()
                .take(remaining)
                .map(|(_, item)| ResultRow {
                    title: item.note.name.clone(),
                    subtitle: item.note.path.to_string_lossy().into_owned(),
                    destination: Destination::Note(item.note.path.clone()),
                }),
        );
        rows
    }

    pub(in crate::app) fn tag_results(&self, vault: &Vault, filter: &str) -> Vec<ResultRow> {
        if vault.is_single_file() {
            return Vec::new();
        }
        let filter = filter.to_lowercase();
        let mut counts = HashMap::<String, usize>::new();
        for item in effective_summaries(vault) {
            let tags: HashSet<_> = item
                .note
                .tags
                .iter()
                .map(|tag| tag.to_lowercase())
                .filter(|tag| !tag.is_empty() && tag.contains(&filter))
                .collect();
            for tag in tags {
                *counts.entry(tag).or_default() += 1;
            }
        }
        let mut tags: Vec<_> = counts.into_iter().collect();
        tags.sort_unstable_by(|(a, x), (b, y)| (Reverse(x), a).cmp(&(Reverse(y), b)));
        tags.into_iter()
            .map(|(tag, count)| ResultRow {
                title: format!("#{tag}"),
                subtitle: format!("{count} {}", if count == 1 { "note" } else { "notes" }),
                destination: Destination::Tag(tag),
            })
            .collect()
    }
}

fn effective_summaries(vault: &Vault) -> impl Iterator<Item = Cow<'_, NoteSummary>> {
    let dirty: HashSet<_> = vault.dirty_notes().collect();
    vault
        .summaries()
        .iter()
        .filter(|item| !is_template(&item.note.path))
        .map(move |item| {
            let path = item.note.path.as_path();
            if dirty.contains(path)
                && let Some(text) = vault.draft_text(path)
            {
                Cow::Owned(item.with_text(text))
            } else {
                Cow::Borrowed(item)
            }
        })
}

impl WritingWindow {
    pub(super) fn focus_destination(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.sidebar else { return };
        if !bar.visible {
            window.focus(&self.editor.focus_handle(cx), cx);
        } else if self.editor.read(cx).vim_enabled() {
            bar.focus_list(window, cx);
        } else if bar.location == Location::Search {
            window.focus(&bar.filter.focus_handle(cx), cx);
        } else {
            window.focus(&self.content_focus(cx), cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn open_destination(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &self.sidebar else { return };
        if self.prompting || self.editor.read(cx).vault().is_single_file() {
            return;
        }
        match destination {
            Destination::Note(path) => {
                if self.editor.read(cx).vault().summary_index(&path).is_some() {
                    self.switch_note(super::switching::NoteTarget::Reveal(path), window, cx);
                }
            }
            Destination::Layout(index) if index < bar.layouts.len() => {
                self.set_location(Location::Layout(index), cx);
                self.focus_destination(window, cx);
            }
            Destination::Tag(tag) => {
                self.set_location(Location::Search, cx);
                let bar = self.sidebar.as_mut().unwrap();
                let query = super::Query::value("tag", &tag);
                bar.filter
                    .update(cx, |field, cx| field.set_text(&query, cx));
                bar.refresh(self.editor.read(cx).vault(), bar.filter.read(cx).text());
                self.focus_destination(window, cx);
            }
            Destination::Layout(_) => {}
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use gpui::TestApp;
    use noiets_store::{LayoutStore, SavedLayout};
    use std::{
        fs, io,
        path::Path,
        time::{Duration, UNIX_EPOCH},
    };

    #[test]
    fn quick_open_and_tags_rank_current_vault_metadata_from_trash() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir(dir.join("Work"))?;
        let older = "Work/Port Log.md";
        let recent = "Latest.md";
        for (path, markdown, seconds) in [
            (
                older,
                "---\nname: Before edit\ntags: [obsolete]\n---\nBody",
                100,
            ),
            (
                recent,
                "---\nname: North Port\ntags: [working, amber]\n---\nBody",
                200,
            ),
        ] {
            fs::write(dir.join(path), markdown)?;
            fs::File::open(dir.join(path))?.set_times(
                fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(seconds)),
            )?;
        }
        let store = LayoutStore::new(state.path());
        store.save(&["Old Port", "Port Index", "Port"].map(|name| SavedLayout {
            name: name.into(),
            query: "tag:working".into(),
        }))?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note(older)?;
        vault.edit("---\nname: Draft Atlas\ntags: [Working, working, 'sea port']\n---\nBody")?;
        vault.open_note(recent)?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(vault, "Latest".into(), |_| Ok(store), window, cx)
        });
        shell.update(|shell, window, cx| shell.browse(Location::Trash, window, cx));
        shell.read(|shell, cx| {
            let bar = shell.sidebar.as_ref().unwrap();
            let vault = shell.editor.read(cx).vault();
            let rows = bar.quick_open(vault, "  PORT  ");
            assert_eq!(
                rows.iter()
                    .map(|row| row.destination.clone())
                    .collect::<Vec<_>>(),
                [
                    Destination::Layout(2),
                    Destination::Layout(1),
                    Destination::Layout(0),
                    Destination::Note(older.into()),
                    Destination::Note(recent.into())
                ]
            );
            assert_eq!(
                (&*rows[0].title, &*rows[0].subtitle),
                ("Port", "tag:working")
            );
            assert_eq!(
                (&*rows[3].title, &*rows[3].subtitle),
                ("Draft Atlas", older)
            );
            assert_eq!(
                bar.quick_open(vault, "")[3].destination,
                Destination::Note(recent.into())
            );
            assert_eq!(
                bar.quick_open(vault, "atlas")[0].destination,
                Destination::Note(older.into())
            );
            assert!(bar.quick_open(vault, "before edit").is_empty());
            let tags = bar.tag_results(vault, "");
            assert_eq!(
                tags.iter()
                    .map(|row| (&*row.title, &*row.subtitle))
                    .collect::<Vec<_>>(),
                [
                    ("#working", "2 notes"),
                    ("#amber", "1 note"),
                    ("#sea port", "1 note")
                ]
            );
            let tags = bar.tag_results(vault, "KING");
            assert_eq!(tags.len(), 1);
            assert_eq!(tags[0].destination, Destination::Tag("working".into()));
        });
        shell.update(|shell, window, cx| {
            let created = shell
                .editor
                .update(cx, |editor, cx| editor.add_note(None, window, cx))
                .unwrap();
            let bar = shell.sidebar.as_ref().unwrap();
            let vault = shell.editor.read(cx).vault();
            assert_eq!(bar.location, Location::Trash);
            assert_eq!(
                bar.quick_open(vault, "untitled")[0].destination,
                Destination::Note(created)
            );
        });
        Ok(())
    }

    #[test]
    fn destinations_keep_sidebar_hidden_and_preserve_undo_after_save() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let dir = root.path();
        let home = Path::new("Home.md");
        let target = Path::new("Work/Plans/Note.md");
        let original = "---\nname: Home\n---\nOriginal";
        let draft = "---\nname: New home\n---\nDraft";
        let target_text = "---\ntags: ['sea port']\n---\nNote";
        fs::create_dir_all(dir.join(target.parent().unwrap()))?;
        fs::write(dir.join(home), original)?;
        fs::write(dir.join(target), target_text)?;
        let store = LayoutStore::new(state.path());
        store.save(&[SavedLayout {
            name: "Ports".into(),
            query: "tag:\"sea port\"".into(),
        }])?;
        let mut vault = Vault::with_cache(dir, state.path())?;
        vault.open_note(home)?;
        vault.edit(draft)?;
        let mut app = TestApp::new();
        app.update(super::super::super::bind_keys);
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(vault, "Home".into(), |_| Ok(store), window, cx)
        });
        shell.update(|shell, window, cx| {
            shell.open_trash(window, cx);
            shell.toggle_sidebar(window, cx);
            shell.open_destination(Destination::Tag("sea port".into()), window, cx);
            let bar = shell.sidebar.as_ref().unwrap();
            assert!(!bar.visible);
            assert_eq!(bar.location, Location::Search);
            assert_eq!(bar.filter.read(cx).text(), "tag:\"sea port\"");
            assert_eq!(bar.results.len(), 1);
            assert!(shell.editor.focus_handle(cx).is_focused(window));
            shell.open_destination(Destination::Layout(0), window, cx);
            assert_eq!(
                shell.sidebar.as_ref().unwrap().location,
                Location::Layout(0)
            );
            assert_eq!(shell.editor.read(cx).vault().current_path(), Some(home));
        });
        assert!(!app.has_pending_prompt());
        shell.update(|shell, window, cx| {
            shell.open_trash(window, cx);
            shell.toggle_sidebar(window, cx);
            shell.open_destination(Destination::Note(target.into()), window, cx);
        });
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Save");
        app.run_until_parked();
        shell.update(|shell, window, cx| {
            let bar = shell.sidebar.as_ref().unwrap();
            assert!(!bar.visible);
            assert_eq!(
                bar.location,
                Location::Folder(target.parent().unwrap().into())
            );
            assert!(bar.expanded.contains(Path::new("Work")));
            let vault = shell.editor.read(cx).vault();
            assert_eq!(vault.current_path(), Some(target));
            assert_eq!(vault.text(), Some(target_text));
            shell.open_destination(Destination::Note(home.into()), window, cx);
            assert_eq!(shell.editor.read(cx).vault().text(), Some(draft));
        });
        assert!(!app.has_pending_prompt());
        shell.simulate_keystroke("cmd-z");
        shell.read(|shell, cx| {
            let editor = shell.editor.read(cx);
            assert_eq!(editor.vault().current_path(), Some(home));
            assert_eq!(editor.vault().text(), Some(original));
            assert!(editor.is_dirty());
        });
        assert_eq!(fs::read_to_string(dir.join(home))?, draft);
        Ok(())
    }
}
