use super::*;

pub(super) enum NoteTarget {
    Open(PathBuf),
    Reveal(PathBuf),
    Create(Option<PathBuf>),
}

impl WritingWindow {
    pub(in crate::app) fn choose_note(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_note(NoteTarget::Open(path), window, cx);
    }

    pub(in crate::app) fn add_note_in(
        &mut self,
        parent: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_note(NoteTarget::Create(parent.map(Path::to_owned)), window, cx);
    }

    pub(super) fn switch_note(
        &mut self,
        target: NoteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompting {
            return;
        }
        let editor = self.editor.read(cx);
        let current = editor.vault().current_path();
        let same = matches!(&target, NoteTarget::Open(path) | NoteTarget::Reveal(path) if current == Some(path));
        let Some(source) = current.filter(|_| !same && editor.is_dirty()) else {
            self.finish_note_switch(target, None, window, cx);
            return;
        };
        let source = source.to_owned();
        let before = editor.draft_state();
        let destination = match &target {
            NoteTarget::Open(path) | NoteTarget::Reveal(path) => Some(path),
            NoteTarget::Create(parent) => parent.as_ref().filter(|p| !p.as_os_str().is_empty()),
        }
        .map(|path| editor.vault().trash_target(path));
        self.prompting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!(
                "Save changes to “{}” before switching notes?",
                source.display()
            ),
            Some("If you discard your changes, they will be lost."),
            &["Save", "Cancel", "Discard"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                let editor = this.editor.read(cx);
                if !matches!(answer, Ok(0 | 2))
                    || editor.draft_state() != before
                    || editor.vault().current_path() != Some(&source)
                {
                    return;
                }
                if destination.is_some_and(|target| !target.is_ok_and(|item| item.is_current())) {
                    return this.show_error("Cannot switch notes", "The destination changed. Your draft is still open. Choose the destination again.", window, cx);
                }
                if matches!(answer, Ok(0)) && !this.editor.update(cx, |editor, cx| editor.save(cx)) {
                    return this.show_error("Cannot save the current note", "Your changes are still open. Check the file on disk before trying again.", window, cx);
                }
                let discard = matches!(answer, Ok(2)).then_some(source);
                this.finish_note_switch(target, discard, window, cx);
            });
        })
        .detach();
    }

    fn finish_note_switch(
        &mut self,
        target: NoteTarget,
        discard: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reveal = !matches!(target, NoteTarget::Open(_));
        let path = self.editor.update(cx, |editor, cx| {
            let path = match target {
                NoteTarget::Open(path) | NoteTarget::Reveal(path) => {
                    editor.open_note(&path, cx).then_some(path)?
                }
                NoteTarget::Create(parent) => editor.add_note(parent.as_deref(), window, cx)?,
            };
            if let Some(previous) = discard {
                editor.discard_inactive_draft(&previous, cx);
            }
            Some(path)
        });
        let Some(path) = path else { return };
        if reveal {
            self.reveal_note(&path, cx);
        } else if let Some(bar) = &mut self.sidebar {
            bar.note_cursor = None;
        }
        self.title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
            .into();
        window.set_window_title(&self.title);
        window.focus(&self.editor.focus_handle(cx), cx);
        cx.notify();
    }
}
