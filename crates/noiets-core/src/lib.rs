mod creation;
mod frontmatter;
mod images;
mod index;
mod metadata;
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod native_fs;
mod storage;
mod summary;
mod templates;
mod trash;

pub use frontmatter::{frontmatter_range, frontmatter_tags};
pub use images::ImageSource;
pub use metadata::Note;
pub use summary::NoteSummary;
pub use templates::{TEMPLATES, is_template};
pub use trash::{PartialRelocation, TrashEntry, TrashTarget};

use index::Index;
use noiets_history::{Change, EditKind, History, Selection};
use noiets_store::VaultStore;
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};
use trash::NoteIdentity;

struct Draft {
    saved: String,
    history: History,
    identity: NoteIdentity,
}

impl Draft {
    fn new(saved: String, identity: NoteIdentity) -> Self {
        let history = History::new(saved.clone());
        Self {
            saved,
            history,
            identity,
        }
    }

    fn is_dirty(&self) -> bool {
        self.history.text() != self.saved
    }
}

pub struct Vault {
    root: PathBuf,
    image_root: images::ImageRoot,
    index: Index,
    cache_dir: Option<PathBuf>,
    single_file: Option<PathBuf>,
    folders: Vec<PathBuf>,
    summaries: Vec<NoteSummary>,
    summary_identities: Vec<NoteIdentity>,
    drafts: BTreeMap<PathBuf, Draft>,
    current: Option<PathBuf>,
}

impl Vault {
    pub fn open_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let root = path
            .parent()
            .ok_or(io::ErrorKind::InvalidInput)?
            .canonicalize()?;
        let image_root = images::ImageRoot::capture(&root)?;
        let name = Path::new(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
        let (saved, summary, identity) = read_note(&root, name)?;
        let mut index = Index::open(None)?;
        index.upsert(&summary.note)?;
        Ok(Self {
            root,
            image_root,
            index,
            cache_dir: None,
            single_file: Some(name.to_owned()),
            folders: Vec::new(),
            summaries: vec![summary],
            summary_identities: vec![identity],
            current: Some(name.to_owned()),
            drafts: BTreeMap::from([(name.to_owned(), Draft::new(saved, identity))]),
        })
    }

    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref().canonicalize()?;
        let image_root = images::ImageRoot::capture(&root)?;
        let cache_dir = dirs::cache_dir().and_then(|base| Self::cache_directory(&root, &base).ok());
        let index = match cache_dir.as_deref().map(Self::file_index) {
            Some(Ok(index)) => index,
            _ => Index::open(None)?,
        };
        Self::load(root, image_root, index, cache_dir)
    }

    pub fn with_cache(root: impl AsRef<Path>, cache_dir: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref().canonicalize()?;
        let image_root = images::ImageRoot::capture(&root)?;
        let cache_dir = Self::cache_directory(&root, cache_dir.as_ref())?;
        let index = Self::file_index(&cache_dir)?;
        Self::load(root, image_root, index, Some(cache_dir))
    }

    fn cache_directory(root: &Path, base: &Path) -> io::Result<PathBuf> {
        let base = std::path::absolute(base)?;
        let mut existing = base.as_path();
        loop {
            match existing.symlink_metadata() {
                Ok(_) => break,
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    existing = existing.parent().ok_or(err)?;
                }
                Err(err) => return Err(err),
            }
        }
        let missing = base.strip_prefix(existing).unwrap();
        if missing
            .components()
            .any(|part| part == Component::ParentDir)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut dir = existing.canonicalize()?;
        Self::check_cache_location(root, &dir)?;
        let mut key = DefaultHasher::new();
        root.hash(&mut key);
        let key = format!("{:016x}", key.finish());
        for name in missing
            .iter()
            .chain(["noiets-core-v1".as_ref(), key.as_ref()])
        {
            dir.push(name);
            match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    if !dir.symlink_metadata()?.is_dir() || dir.canonicalize()? != dir {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "cache path is not a regular directory",
                        ));
                    }
                    Self::check_cache_location(root, &dir)?;
                }
                Err(err) => return Err(err),
            }
        }
        Ok(dir)
    }

    fn check_cache_location(root: &Path, dir: &Path) -> io::Result<()> {
        let outside_error = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "cache must be outside the vault",
            )
        };
        if dir.starts_with(root) {
            return Err(outside_error());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let root = root.metadata()?;
            for ancestor in dir.ancestors() {
                let meta = ancestor.metadata()?;
                if (meta.dev(), meta.ino()) == (root.dev(), root.ino()) {
                    return Err(outside_error());
                }
            }
        }
        Ok(())
    }

    fn file_index(cache_dir: &Path) -> io::Result<Index> {
        for name in [
            "index.sqlite",
            "index.sqlite-journal",
            "index.sqlite-wal",
            "index.sqlite-shm",
        ] {
            match cache_dir.join(name).symlink_metadata() {
                Ok(meta) if meta.is_file() => {}
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "cache index path is not a regular file",
                    ));
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        Index::open(Some(&cache_dir.join("index.sqlite")))
    }

    fn cache_store(root: &Path, cache_dir: &Path) -> Option<VaultStore> {
        if cache_dir.canonicalize().ok()? != cache_dir {
            return None;
        }
        Self::check_cache_location(root, cache_dir).ok()?;
        Some(VaultStore::new(cache_dir))
    }

    fn load(
        root: PathBuf,
        image_root: images::ImageRoot,
        index: Index,
        cache_dir: Option<PathBuf>,
    ) -> io::Result<Self> {
        let mut vault = Self {
            root,
            image_root,
            index,
            cache_dir: None,
            single_file: None,
            folders: Vec::new(),
            summaries: Vec::new(),
            summary_identities: Vec::new(),
            current: None,
            drafts: BTreeMap::new(),
        };
        vault.rescan()?;
        if let Some(dir) = cache_dir.as_deref()
            && let Some(store) = Self::cache_store(&vault.root, dir)
            && let Ok(Some(path)) = store.last_note()
            && !is_template(&path)
        {
            let _ = vault.open_note(path);
        }
        vault.cache_dir = cache_dir;
        Ok(vault)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_single_file(&self) -> bool {
        self.single_file.is_some()
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn summaries(&self) -> &[NoteSummary] {
        &self.summaries
    }

    pub fn summary_index(&self, path: &Path) -> Option<usize> {
        self.summary_position(path).ok()
    }

    pub fn rescan(&mut self) -> io::Result<()> {
        self.rescan_checked(|_| Ok(()))
    }

    fn rescan_checked<T>(
        &mut self,
        verify: impl FnOnce(&BTreeMap<PathBuf, Draft>) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut folders = Vec::new();
        let mut listed = Vec::new();
        if let Some(path) = &self.single_file {
            match read_note(&self.root, path) {
                Ok((_, summary, identity)) => listed.push((summary, identity)),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        } else {
            let mut dirs = vec![self.root.clone()];
            while let Some(dir) = dirs.pop() {
                for entry in fs::read_dir(dir)? {
                    let entry = entry?;
                    if entry.file_name().as_encoded_bytes().starts_with(b".") {
                        continue;
                    }
                    let path = entry.path();
                    let relative = path.strip_prefix(&self.root).unwrap();
                    let kind = entry.file_type()?;
                    if kind.is_dir() {
                        folders.push(relative.to_owned());
                        dirs.push(path);
                    } else if kind.is_file() && storage::markdown(&path) {
                        let mut file = File::open(&path)?;
                        let attrs = file.metadata()?;
                        let mut bytes = Vec::new();
                        file.read_to_end(&mut bytes)?;
                        let text = std::str::from_utf8(&bytes).unwrap_or_else(|err| {
                            std::str::from_utf8(&bytes[..err.valid_up_to()]).unwrap()
                        });
                        listed.push((
                            NoteSummary::extract(relative, text, &attrs)?,
                            NoteIdentity::from_metadata(&attrs),
                        ));
                    }
                }
            }
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            listed.extend(templates::native::scan(&self.root)?);
            folders.sort_unstable();
            listed.sort_unstable_by(|(left, _), (right, _)| left.note.path.cmp(&right.note.path));
        }
        let notes = listed
            .iter()
            .filter_map(|(summary, _)| (!is_template(&summary.note.path)).then_some(&summary.note));
        let verified = self.index.replace_all(notes, || verify(&self.drafts))?;
        self.folders = folders;
        (self.summaries, self.summary_identities) = listed.into_iter().unzip();
        Ok(verified)
    }

    pub fn trash_entries(&self) -> io::Result<Vec<TrashEntry>> {
        self.require_trash()?;
        trash::list(&self.root)
    }

    pub fn read_trashed(&self, entry: &TrashEntry, path: &Path) -> io::Result<String> {
        self.require_trash()?;
        trash::read(&self.root, entry, path)
    }

    pub fn trash_target(&self, path: &Path) -> io::Result<TrashTarget> {
        self.require_trash()?;
        trash::target(&self.root, path)
    }

    pub fn listed_trash_target(&self, path: &Path) -> io::Result<TrashTarget> {
        let target = self.trash_target(path)?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        {
            let pos = self.summary_position(target.path()).map_err(|_| {
                io::Error::new(io::ErrorKind::NotFound, "note is not listed in the vault")
            })?;
            if !target.matches_note(self.summary_identities[pos]) {
                return Err(io::Error::other("listed note changed on disk"));
            }
        }
        Ok(target)
    }

    pub fn listed_rename_target(&self, path: &Path) -> io::Result<TrashTarget> {
        self.require_relocation()?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        if self.current_path() == Some(path)
            && let Some(pos) = self.summary_index(path)
            && let Some(draft) = self.drafts.get(path)
        {
            return trash::active_rename_target(
                &self.root,
                path,
                self.summary_identities[pos],
                draft,
            );
        }
        self.listed_trash_target(path)
    }

    pub fn rename_item(&mut self, target: &TrashTarget, name: &str) -> io::Result<PathBuf> {
        self.require_relocation()?;
        trash::rename_visible(self, target, name)
    }

    pub fn move_item(&mut self, target: &TrashTarget, folder: &Path) -> io::Result<PathBuf> {
        self.require_relocation()?;
        trash::move_visible(self, target, folder)
    }

    pub fn move_destination(&self, folder: &Path) -> io::Result<TrashTarget> {
        self.require_relocation()?;
        trash::move_destination(self, folder)
    }

    pub fn move_item_to(
        &mut self,
        target: &TrashTarget,
        folder: &TrashTarget,
    ) -> io::Result<PathBuf> {
        self.require_relocation()?;
        trash::move_visible_to(self, target, folder)
    }

    fn require_relocation(&self) -> io::Result<()> {
        if self.is_single_file() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "rename and move are unavailable in single-file mode",
            ));
        }
        Ok(())
    }

    pub fn move_to_trash(&mut self, path: &Path, save_dirty: bool) -> io::Result<()> {
        self.move_confirmed_to_trash(&self.trash_target(path)?, save_dirty)
    }

    pub fn move_confirmed_to_trash(
        &mut self,
        target: &TrashTarget,
        save_dirty: bool,
    ) -> io::Result<()> {
        self.require_trash()?;
        trash::move_item(self, target, save_dirty)
    }

    pub fn restore_from_trash(&mut self, entry: &TrashEntry) -> io::Result<PathBuf> {
        self.require_trash()?;
        trash::restore(self, entry)
    }

    fn require_trash(&self) -> io::Result<()> {
        if self.is_single_file() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "trash is unavailable in single-file mode",
            ));
        }
        Ok(())
    }

    pub fn notes(&self) -> io::Result<Vec<Note>> {
        self.index.notes(None).map_err(io::Error::other)
    }

    pub fn notes_with_tag(&self, tag: &str) -> io::Result<Vec<Note>> {
        self.index.notes(Some(tag)).map_err(io::Error::other)
    }

    pub fn current_path(&self) -> Option<&Path> {
        self.current.as_deref()
    }

    pub fn text(&self) -> Option<&str> {
        self.draft_text(self.current_path()?)
    }

    pub fn draft_text(&self, path: &Path) -> Option<&str> {
        self.drafts.get(path).map(|draft| draft.history.text())
    }

    pub fn dirty_notes(&self) -> impl Iterator<Item = &Path> {
        self.drafts
            .iter()
            .filter(|(_, draft)| draft.is_dirty())
            .map(|(path, _)| path.as_path())
    }

    pub fn is_dirty(&self) -> bool {
        self.current
            .as_ref()
            .and_then(|path| self.drafts.get(path))
            .is_some_and(Draft::is_dirty)
    }

    pub fn open_note(&mut self, path: impl AsRef<Path>) -> io::Result<&str> {
        let normalized: PathBuf = path.as_ref().components().collect();
        let path = normalized.as_path();
        let template = is_template(path);
        if self.is_single_file() && template {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let draft = self.drafts.get(path);
        if !draft.is_some_and(Draft::is_dirty) {
            let (saved, summary, identity) = read_note(&self.root, path)?;
            if let Some(draft) = self.drafts.get_mut(path).filter(|draft| {
                draft.saved == saved && (!template || draft.identity.same_file(identity))
            }) {
                if draft.identity.same_file(identity) {
                    draft.identity = identity;
                }
            } else {
                self.drafts
                    .insert(path.to_owned(), Draft::new(saved, identity));
            }
            self.update_summary(summary, identity);
        }
        self.select(path);
        Ok(self.text().unwrap())
    }

    fn select(&mut self, path: &Path) {
        if let Some(prev) = self.current.replace(path.to_owned())
            && prev != path
            && let Some(draft) = self.drafts.get_mut(&prev)
        {
            draft.history.break_group();
            if !draft.history.can_undo()
                && !draft.history.can_redo()
                && draft.history.selection() == Selection::default()
                && !draft.is_dirty()
            {
                self.drafts.remove(&prev);
            }
        }
        if !is_template(path)
            && let Some(dir) = self.cache_dir.as_deref()
            && let Some(store) = Self::cache_store(&self.root, dir)
        {
            let _ = store.set_last_note(path);
        }
    }

    pub fn history(&mut self) -> io::Result<&mut History> {
        self.current
            .as_ref()
            .and_then(|path| self.drafts.get_mut(path))
            .map(|draft| &mut draft.history)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no note open"))
    }

    pub fn edit(&mut self, text: &str) -> io::Result<()> {
        let history = self.history()?;
        if history.text() == text {
            return Ok(());
        }
        history.apply(
            EditKind::Command,
            &[Change {
                range: 0..history.text().len(),
                text,
            }],
            Selection::caret(text.len()),
        )
    }

    pub fn discard_inactive_draft(&mut self, path: &Path) {
        if self.current_path() != Some(path) {
            self.drafts.remove(path);
        }
    }

    pub fn discard_changes(&mut self) -> io::Result<()> {
        let path = self
            .current
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no note open"))?;
        match read_note(&self.root, path) {
            Ok((saved, summary, identity)) => {
                self.drafts
                    .insert(path.clone(), Draft::new(saved, identity));
                self.update_summary(summary, identity);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.drafts.remove(path);
                if let Ok(pos) = self.summary_position(path) {
                    self.summaries.remove(pos);
                    self.summary_identities.remove(pos);
                }
                self.current = None;
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    pub fn save_changes(&mut self) -> io::Result<()> {
        let path = self
            .current
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no note open"))?;
        self.save_draft(&path)
    }

    pub fn save_all_changes(&mut self) -> io::Result<()> {
        let paths = self.dirty_notes().map(Path::to_owned).collect::<Vec<_>>();
        let mut failures = Vec::new();
        for path in paths {
            if let Err(err) = self.save_draft(&path) {
                failures.push(format!("{}: {err}", path.display()));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(failures.join("; ")))
        }
    }

    fn save_draft(&mut self, path: &Path) -> io::Result<()> {
        let draft = self.drafts.get_mut(path).unwrap();
        draft.history.break_group();
        if !draft.is_dirty() {
            return Ok(());
        }
        let text = draft.history.text();
        let file = if is_template(path) {
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            {
                templates::native::write(&self.root, path, text, &draft.saved, draft.identity)?
            }
            #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
            return Err(io::ErrorKind::Unsupported.into());
        } else {
            let destination = storage::note_path(&self.root, path)?;
            storage::write_note(&destination, text, Some((&draft.saved, draft.identity)))?
        };
        draft.saved = text.to_owned();
        self.index_saved(path, &file)
    }

    pub fn create(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let normalized: PathBuf = path.as_ref().components().collect();
        let path = normalized.as_path();
        let destination = storage::note_path(&self.root, path)?;
        if self.drafts.get(path).is_some_and(Draft::is_dirty) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "note has unsaved changes",
            ));
        }
        let saved = metadata::NEW_NOTE_TEMPLATE.to_owned();
        let file = storage::write_note(&destination, &saved, None)?;
        let attrs = file.metadata()?;
        self.drafts.insert(
            path.to_owned(),
            Draft::new(saved, NoteIdentity::from_metadata(&attrs)),
        );
        self.select(path);
        self.index_saved(path, &file)
    }

    fn index_saved(&mut self, path: &Path, file: &File) -> io::Result<()> {
        let index_error = |e| io::Error::other(format!("note was saved; indexing failed: {e}"));
        let attrs = file.metadata().map_err(index_error)?;
        let identity = NoteIdentity::from_metadata(&attrs);
        let draft = self.drafts.get_mut(path).unwrap();
        draft.identity = identity;
        let summary = NoteSummary::extract(path, &draft.saved, &attrs).map_err(index_error)?;
        self.record_saved_summary(summary, identity)
            .map_err(index_error)
    }

    fn record_saved_summary(
        &mut self,
        summary: NoteSummary,
        identity: NoteIdentity,
    ) -> io::Result<()> {
        let indexed = if is_template(&summary.note.path) {
            Ok(())
        } else {
            self.index.upsert(&summary.note)
        };
        self.update_summary(summary, identity);
        indexed
    }

    fn summary_position(&self, path: &Path) -> Result<usize, usize> {
        self.summaries
            .binary_search_by(|summary| summary.note.path.as_path().cmp(path))
    }

    fn update_summary(&mut self, summary: NoteSummary, identity: NoteIdentity) {
        match self.summary_position(&summary.note.path) {
            Ok(pos) => {
                self.summaries[pos] = summary;
                self.summary_identities[pos] = identity;
            }
            Err(pos) => {
                self.summaries.insert(pos, summary);
                self.summary_identities.insert(pos, identity);
            }
        }
    }
}

fn read_note(root: &Path, path: &Path) -> io::Result<(String, NoteSummary, NoteIdentity)> {
    let (saved, attrs) = if is_template(path) {
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        {
            templates::native::read(root, path)?
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        return Err(io::ErrorKind::Unsupported.into());
    } else {
        let mut file = File::open(storage::note_path(root, path)?)?;
        let attrs = file.metadata()?;
        let mut saved = String::new();
        file.read_to_string(&mut saved)?;
        (saved, attrs)
    };
    let summary = NoteSummary::extract(path, &saved, &attrs)?;
    Ok((saved, summary, NoteIdentity::from_metadata(&attrs)))
}
