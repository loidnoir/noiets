use super::*;

pub(super) fn open_directory(path: &Path) -> io::Result<Vault> {
    let mut vault = Vault::open(path)?;
    if vault.current_path().is_none() {
        for note in vault.notes()? {
            match vault.open_note(note.path) {
                Ok(_) => break,
                Err(err) if err.kind() == io::ErrorKind::InvalidData => continue,
                Err(err) => return Err(err),
            }
        }
    }
    Ok(vault)
}

pub(super) fn initial_title(vault: &Vault) -> SharedString {
    vault
        .current_path()
        .and_then(Path::file_stem)
        .or_else(|| vault.root().file_name())
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
        .into()
}

impl WritingWindow {
    pub(super) fn open_vault(
        &mut self,
        _: &OpenVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting {
            return;
        }
        self.dismiss_context_menu(window, cx);
        self.dismiss_commands(window, cx);
        self.vault_load = None;
        self.prompting = true;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Vault".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let choice = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                match choice {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.choose_vault(path, window, cx);
                        }
                    }
                    Ok(Err(err)) => this.vault_error(err, window, cx),
                    _ => (),
                }
            });
        })
        .detach();
    }

    fn choose_vault(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let check = cx.background_executor().spawn(async move {
            let path = path.canonicalize()?;
            fs::read_dir(&path).map(|_| path)
        });
        self.vault_load = Some(cx.spawn_in(window, async move |this, cx| {
            let result = check.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.vault_load = None;
                if this.prompting {
                    return;
                }
                let path = match result {
                    Ok(path) => path,
                    Err(err) => return this.vault_error(err, window, cx),
                };
                let editor = this.editor.read(cx);
                if !editor.vault().is_single_file() && editor.vault().root() == path {
                    return;
                }
                if editor.has_unsaved_changes() {
                    this.confirm_vault_switch(path, window, cx);
                } else {
                    this.load_vault(path, window, cx);
                }
            });
        }));
    }

    fn confirm_vault_switch(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.prompting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Save your changes before opening another vault?",
            Some("Save and Discard apply to all unsaved notes, including those not visible."),
            &["Save", "Cancel", "Discard"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                match answer {
                    Ok(0) if !this.editor.update(cx, |editor, cx| editor.save_all(cx)) => {
                        this.vault_error(
                            "Not all changes could be saved. Your drafts are still open.",
                            window,
                            cx,
                        );
                    }
                    Ok(0 | 2) => this.load_vault(path, window, cx),
                    _ => (),
                }
            });
        })
        .detach();
    }

    fn load_vault(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.editor.read(cx).draft_state();
        let load = cx
            .background_executor()
            .spawn(async move { open_directory(&path) });
        self.vault_load = Some(cx.spawn_in(window, async move |this, cx| {
            let result = load.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.vault_load = None;
                if this.prompting {
                    return;
                }
                let vault = match result {
                    Ok(vault) => vault,
                    Err(err) => return this.vault_error(err, window, cx),
                };
                if this.editor.read(cx).draft_state() != before {
                    return this.vault_error(
                        "The current note changed while opening the vault. Please try again.",
                        window,
                        cx,
                    );
                }
                let title = initial_title(&vault);
                window.set_window_title(&title);
                let settings_path = this.settings_path.clone();
                window.replace_root(cx, |w, cx| {
                    let mut shell = Self::with_layouts(
                        vault,
                        title,
                        noiets_store::LayoutStore::for_vault,
                        w,
                        cx,
                    );
                    shell.load_settings(settings_path, cx);
                    shell
                });
            });
        }));
    }

    fn vault_error(
        &mut self,
        err: impl std::fmt::Display,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_error("Cannot open vault", &err.to_string(), window, cx);
    }

    pub(super) fn show_error(
        &mut self,
        title: &str,
        detail: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompting = true;
        let answer = window.prompt(PromptLevel::Critical, title, Some(detail), &["OK"], cx);
        cx.spawn(async move |this, cx| {
            let _ = answer.await;
            let _ = this.update(cx, |this, _| this.prompting = false);
        })
        .detach();
    }
}
