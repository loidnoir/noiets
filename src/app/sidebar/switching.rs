use std::io;

use super::*;
use noiets_core::TrashTarget;

pub(super) enum NoteTarget {
    Open(PathBuf),
    Reveal(PathBuf),
    Create(Option<PathBuf>),
    CreateFromTemplate { parent: PathBuf, template: PathBuf },
}

impl NoteTarget {
    fn snapshot_destination(&self, vault: &Vault) -> io::Result<SwitchDestination> {
        match self {
            Self::Open(path) | Self::Reveal(path) => vault
                .trash_target(path)
                .map(|target| SwitchDestination(DestinationIdentity::Existing(target))),
            Self::Create(parent) => {
                SwitchDestination::capture(vault, parent.as_deref().unwrap_or(Path::new("")))
            }
            Self::CreateFromTemplate { parent, .. } => SwitchDestination::capture(vault, parent),
        }
    }
}

struct DirectorySnapshot(PathBuf, Option<(u64, u64)>);

impl DirectorySnapshot {
    fn capture(path: PathBuf, allow_missing: bool) -> io::Result<Self> {
        let identity = Self::identity(&path)?;
        if !allow_missing && identity.is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Self(path, identity))
    }

    fn is_current(&self) -> bool {
        Self::identity(&self.0).is_ok_and(|identity| identity == self.1)
    }

    #[cfg(unix)]
    fn identity(path: &Path) -> io::Result<Option<(u64, u64)>> {
        use std::os::unix::fs::MetadataExt;

        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() => Ok(Some((metadata.dev(), metadata.ino()))),
            Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    #[cfg(not(unix))]
    fn identity(_: &Path) -> io::Result<Option<(u64, u64)>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub(super) struct SwitchDestination(DestinationIdentity);

enum DestinationIdentity {
    Existing(TrashTarget),
    SpecialFolder {
        root: DirectorySnapshot,
        templates: Option<DirectorySnapshot>,
    },
}

impl SwitchDestination {
    pub(super) fn capture(vault: &Vault, path: &Path) -> io::Result<Self> {
        let in_templates = path == Path::new(TEMPLATES);
        if path.as_os_str().is_empty() || in_templates {
            let root = DirectorySnapshot::capture(vault.root().to_owned(), false)?;
            let templates = in_templates
                .then(|| DirectorySnapshot::capture(vault.root().join(path), true))
                .transpose()?;
            return Ok(Self(DestinationIdentity::SpecialFolder { root, templates }));
        }
        let target = vault.trash_target(path)?;
        if !target.is_folder() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Self(DestinationIdentity::Existing(target)))
    }

    pub(super) fn is_current(&self) -> bool {
        match &self.0 {
            DestinationIdentity::Existing(target) => target.is_current(),
            DestinationIdentity::SpecialFolder { root, templates } => {
                root.is_current() && templates.as_ref().is_none_or(DirectorySnapshot::is_current)
            }
        }
    }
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

    pub(super) fn add_note_from_template(
        &mut self,
        parent: &Path,
        template: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_note(
            NoteTarget::CreateFromTemplate {
                parent: parent.to_owned(),
                template: template.to_owned(),
            },
            window,
            cx,
        );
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
        self.dismiss_template_picker(window, cx);
        let editor = self.editor.read(cx);
        let current = editor.vault().current_path();
        let same = matches!(&target, NoteTarget::Open(path) | NoteTarget::Reveal(path) if current == Some(path));
        let Some(source) = current.filter(|_| !same && editor.is_dirty()) else {
            self.finish_note_switch(target, None, window, cx);
            return;
        };
        let source = source.to_owned();
        let before = editor.draft_state();
        let destination = target.snapshot_destination(editor.vault());
        let template = match &target {
            NoteTarget::CreateFromTemplate { template, .. } => {
                Some(editor.vault().trash_target(template))
            }
            _ => None,
        };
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
                let destination_is_current = || {
                    destination.as_ref().is_ok_and(SwitchDestination::is_current)
                };
                let template_is_current = || {
                    template.as_ref().is_none_or(|target| target.as_ref().is_ok_and(TrashTarget::is_current))
                };
                if !destination_is_current() || !template_is_current() {
                    return this.switch_destination_changed(window, cx);
                }
                if matches!(answer, Ok(0)) {
                    if !this.editor.update(cx, |editor, cx| editor.save(cx)) {
                        return this.show_error("Cannot save the current note", "Your changes are still open. Check the file on disk before trying again.", window, cx);
                    }
                    let saved_template = template.as_ref().is_some_and(|target| target.as_ref().is_ok_and(|item| item.path() == source));
                    if !destination_is_current() || !saved_template && !template_is_current() {
                        return this.switch_destination_changed(window, cx);
                    }
                }
                let discard = matches!(answer, Ok(2)).then_some(source);
                this.finish_note_switch(target, discard, window, cx);
            });
        })
        .detach();
    }

    fn switch_destination_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_error(
            "Cannot switch notes",
            "The destination or template changed. Your draft is still open. Choose it again.",
            window,
            cx,
        );
    }

    fn finish_note_switch(
        &mut self,
        target: NoteTarget,
        discard: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reveal = !matches!(target, NoteTarget::Open(_));
        let created = matches!(
            target,
            NoteTarget::Create(_) | NoteTarget::CreateFromTemplate { .. }
        );
        let result = self.editor.update(cx, |editor, cx| -> io::Result<_> {
            let path = match target {
                NoteTarget::Open(path) | NoteTarget::Reveal(path) => {
                    editor.open_note(&path, cx).then_some(path)
                }
                NoteTarget::Create(parent) => {
                    Some(editor.add_note(parent.as_deref(), window, cx)?)
                }
                NoteTarget::CreateFromTemplate { parent, template } => {
                    Some(editor.add_note_from_template(Some(&parent), &template, window, cx)?)
                }
            };
            if let Some(previous) = discard.filter(|_| path.is_some()) {
                editor.discard_inactive_draft(&previous, cx);
            }
            Ok(path)
        });
        let path = match result {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(err) => return self.show_error("Cannot create note", &err.to_string(), window, cx),
        };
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
        if created {
            match self.editor.read(cx).vault().listed_rename_target(&path) {
                Ok(target) => self.show_item_panel(vec![target], false, window, cx),
                Err(err) => {
                    self.show_error("Cannot name the new note", &err.to_string(), window, cx)
                }
            }
        }
        cx.notify();
    }
}
