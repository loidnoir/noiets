use std::path::{Component, Path, PathBuf};

use gpui::{Context, Window};
use noiets_core::Vault;
use percent_encoding::percent_decode_str;
use url::{ParseError, Url};

use super::WritingWindow;

impl WritingWindow {
    pub(super) fn follow_link(
        &mut self,
        destination: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if destination.contains('\\') || destination.chars().any(char::is_control) {
            return;
        }
        match Url::parse(destination) {
            Ok(url)
                if matches!(url.scheme(), "http" | "https")
                    && destination.split_once("://").is_some_and(|(scheme, rest)| {
                        scheme.eq_ignore_ascii_case(url.scheme()) && !rest.starts_with('/')
                    }) =>
            {
                cx.open_url(url.as_str());
            }
            Err(ParseError::RelativeUrlWithoutBase) => {
                if let Some(path) = note_path(self.editor.read(cx).vault(), destination) {
                    self.choose_note(path, window, cx);
                }
            }
            _ => {}
        }
    }
}

fn note_path(vault: &Vault, destination: &str) -> Option<PathBuf> {
    if vault.is_single_file() {
        return None;
    }
    let current = vault.current_path()?;
    let reference = destination.split(['?', '#']).next()?;
    let decoded = percent_decode_str(reference).decode_utf8().ok()?;
    if decoded.is_empty() || decoded.contains('\\') || decoded.chars().any(char::is_control) {
        return None;
    }
    let mut path = current.parent()?.to_path_buf();
    for component in Path::new(decoded.as_ref()).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if path.pop() => {}
            Component::Normal(name) => path.push(name),
            _ => return None,
        }
    }
    (path != current && !noiets_core::is_template(&path) && vault.summary_index(&path).is_some())
        .then_some(path)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::super::WritingWindow;
    use gpui::{TestApp, TestAppWindow};
    use noiets_core::Vault;
    use noiets_editor::LinkClicked;
    use std::{fs, io, path::Path};

    fn emit_link(shell: &mut TestAppWindow<WritingWindow>, destination: &str) {
        shell.update(|shell, _, cx| {
            shell
                .editor
                .update(cx, |_, cx| cx.emit(LinkClicked(destination.into())));
        });
    }

    #[test]
    fn vim_ctrl_enter_follows_the_link_under_the_cursor_in_a_table() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let source = Path::new("Pier/Log.md");
        let target = Path::new("Pier/2026/April/Day 02/The Ferry Gap.md");
        let table = "| Accession | Note |\n| --- | --- |\n| [NG-01](<2026/April/Day 02/The Ferry Gap.md>) | [NG-02](Other.md) |\n";
        fs::create_dir_all(root.path().join(target.parent().unwrap()))?;
        fs::write(root.path().join(target), "Ferry")?;
        fs::write(root.path().join("Pier/Other.md"), "Other")?;
        fs::write(root.path().join(source), "Saved")?;
        let mut vault = Vault::with_cache(root.path(), state.path())?;
        vault.open_note(source)?;
        vault.edit(table)?;
        let mut app = TestApp::new();
        app.update(super::super::bind_keys);
        let mut shell = app.open_window(|w, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Log".into(),
                |_| Ok(noiets_store::LayoutStore::new(state.path())),
                state.path().join("settings.toml"),
                w,
                cx,
            )
        });
        shell.simulate_keystrokes("3 g g 0 ctrl-enter");
        assert!(!app.has_pending_prompt());
        shell.read(|s, cx| assert_eq!(s.editor.read(cx).vault().text(), Some(table)));
        shell.simulate_keystrokes("4 l ctrl-enter");
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Save");
        app.run_until_parked();
        shell.read(|s, cx| {
            let editor = s.editor.read(cx);
            assert_eq!(editor.vault().current_path(), Some(target));
            assert!(!editor.has_unsaved_changes());
        });
        assert_eq!(fs::read_to_string(root.path().join(source))?, table);
        Ok(())
    }

    #[test]
    fn preview_links_discard_the_draft_and_reopen_saved_text() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let source = Path::new("Fieldwork/North Pier/2026/April/Day 02/At the Net Rack.md");
        let target = Path::new("Fieldwork/Listening Route.md");
        let original = "[the listening route](<../../../../Listening Route.md>)";
        let draft = format!("{original}\n\nDraft");
        fs::create_dir_all(root.path().join(source.parent().unwrap()))?;
        fs::write(root.path().join(source), original)?;
        fs::write(root.path().join(target), "Route")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note(source)?;
        vault.edit(&draft)?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(
                vault,
                "At the Net Rack".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                window,
                cx,
            )
        });

        emit_link(&mut shell, "../../../../Listening Route.md");
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Discard");
        app.run_until_parked();
        shell.read(|shell, cx| {
            let editor = shell.editor.read(cx);
            assert_eq!(editor.vault().current_path(), Some(target));
            assert!(!editor.has_unsaved_changes());
        });
        assert_eq!(fs::read_to_string(root.path().join(source))?, original);
        emit_link(
            &mut shell,
            "North%20Pier/2026/April/Day%2002/At%20the%20Net%20Rack.md?from=route#excerpt",
        );
        shell.read(|shell, cx| {
            let editor = shell.editor.read(cx);
            assert_eq!(editor.vault().current_path(), Some(source));
            assert_eq!(editor.vault().text(), Some(original));
            assert!(!editor.is_dirty());
        });
        Ok(())
    }

    #[test]
    fn preview_links_reject_unsupported_and_unindexed_destinations() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("Vault");
        let source = Path::new("Writing.md");
        let target = dir.join("Other.md");
        let outside = root.path().join("Outside.md");
        fs::create_dir(&dir)?;
        fs::write(dir.join(source), "Original")?;
        fs::create_dir(dir.join(".templates"))?;
        fs::write(dir.join(".templates/Brief.md"), "Template")?;
        fs::write(&target, "Other")?;
        fs::write(&outside, "Outside")?;
        let mut vault = Vault::with_cache(&dir, root.path().join("Cache"))?;
        vault.open_note(source)?;
        fs::write(dir.join("Unindexed.md"), "Unindexed")?;
        fs::remove_file(&target)?;
        std::os::unix::fs::symlink(&outside, &target)?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(
                vault,
                "Writing".into(),
                |_| Ok(noiets_store::LayoutStore::new(&root.path().join("Cache"))),
                window,
                cx,
            )
        });

        for destination in [
            "Other.md",
            "Missing.md",
            "Unindexed.md",
            ".templates/Brief.md",
            "../Outside.md",
            "%2e%2e/Outside.md",
            "/Writing.md",
            "file:///tmp/Outside.md",
            "javascript:alert(1)",
            "https:Other.md",
            "//example.org/Other.md",
        ] {
            emit_link(&mut shell, destination);
            shell.read(|shell, cx| {
                assert_eq!(shell.editor.read(cx).vault().current_path(), Some(source));
            });
            assert_eq!(app.opened_url(), None, "{destination}");
        }
        Ok(())
    }

    #[test]
    fn preview_links_keep_single_file_scope_but_allow_web_urls() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let source = Path::new("Writing.md");
        fs::write(root.path().join(source), "Original")?;
        fs::write(root.path().join("Other.md"), "Other")?;
        let vault = Vault::open_file(root.path().join(source))?;
        let mut app = TestApp::new();
        let mut shell = app.open_window(|window, cx| {
            WritingWindow::with_layouts(vault, "Writing".into(), |_| unreachable!(), window, cx)
        });

        emit_link(&mut shell, "Other.md");
        assert_eq!(app.opened_url(), None);
        for url in ["http://example.org/note", "https://example.org/note?q=x#y"] {
            emit_link(&mut shell, url);
            assert_eq!(app.opened_url().as_deref(), Some(url));
        }
        shell.read(|shell, cx| {
            assert_eq!(shell.editor.read(cx).vault().current_path(), Some(source));
        });
        Ok(())
    }
}
