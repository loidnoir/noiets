use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, FileType, Mode, OFlags, RenameFlags, Stat},
    io::Errno,
};
use unicode_normalization::UnicodeNormalization;

use super::{PartialRelocation, RenameBaseline, TrashEntry, TrashTarget};
use crate::{
    NoteSummary, TEMPLATES, Vault, is_template,
    native_fs::{
        DIRECTORY, exact_directory, names, open_regular_file, require_exact_name, vault_directory,
        visible,
    },
    storage::markdown,
    templates::native as templates,
};

mod relocation;
pub(crate) use relocation::{
    active_rename_target, move_destination, move_visible, move_visible_to, rename_visible,
};

const TRASH: &str = ".trash";
const MANAGED: &str = ".noiets";

struct Location {
    parent: OwnedFd,
    name: OsString,
}

impl Location {
    fn at(anchor: &OwnedFd, path: &Path, mkdir: Option<Mode>) -> io::Result<Self> {
        Ok(Self {
            parent: directory(anchor, path.parent().ok_or_else(invalid_path)?, mkdir)?,
            name: path.file_name().ok_or_else(invalid_path)?.to_owned(),
        })
    }

    fn visible_at(anchor: &OwnedFd, path: &Path) -> io::Result<Self> {
        let parent = if is_template(path) {
            templates::directory(anchor)?
        } else {
            exact_directory(anchor, path.parent().ok_or_else(invalid_path)?)?
        };
        let name = path.file_name().ok_or_else(invalid_path)?;
        require_exact_name(&parent, name)?;
        Ok(Self {
            parent,
            name: name.to_owned(),
        })
    }

    fn stat(&self) -> io::Result<Stat> {
        Ok(fs::statat(
            &self.parent,
            &self.name,
            AtFlags::SYMLINK_NOFOLLOW,
        )?)
    }

    fn open_note(&self) -> io::Result<File> {
        open_regular_file(&self.parent, &self.name, OFlags::RDONLY)
    }

    fn rename_to(&self, target: &Self) -> io::Result<()> {
        fs::renameat_with(
            &self.parent,
            &self.name,
            &target.parent,
            &target.name,
            RenameFlags::NOREPLACE,
        )?;
        Ok(())
    }
}

fn invalid_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected a visible vault-relative folder or Markdown path",
    )
}

fn visible_path(path: &Path) -> io::Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(invalid_path());
    }
    path.components()
        .map(|part| match part {
            Component::Normal(name) if visible(name) => Ok(name),
            _ => Err(invalid_path()),
        })
        .collect()
}

fn walk_directories(
    anchor: &OwnedFd,
    path: &Path,
    mut missing: impl FnMut(OwnedFd, &OsStr) -> io::Result<OwnedFd>,
) -> io::Result<OwnedFd> {
    let mut dir = fs::openat(anchor, ".", DIRECTORY, Mode::empty())?;
    for name in path {
        dir = match fs::openat(&dir, name, DIRECTORY, Mode::empty()) {
            Err(Errno::NOENT) => missing(dir, name)?,
            result => result?,
        };
    }
    Ok(dir)
}

fn make_directory(dir: &OwnedFd, name: &OsStr, mode: Mode) -> io::Result<(OwnedFd, bool)> {
    let created = match fs::mkdirat(dir, name, mode) {
        Ok(()) => true,
        Err(Errno::EXIST) => false,
        Err(err) => return Err(err.into()),
    };
    Ok((fs::openat(dir, name, DIRECTORY, Mode::empty())?, created))
}

fn directory(anchor: &OwnedFd, path: &Path, mkdir: Option<Mode>) -> io::Result<OwnedFd> {
    walk_directories(anchor, path, |dir, name| {
        let mode = mkdir.ok_or(io::ErrorKind::NotFound)?;
        Ok(make_directory(&dir, name, mode)?.0)
    })
}

#[derive(Default)]
struct RestoreParents(Vec<(Location, Stat)>);

impl RestoreParents {
    fn open(&mut self, anchor: &OwnedFd, path: &Path) -> io::Result<OwnedFd> {
        walk_directories(anchor, path, |parent, name| {
            let (dir, created) = make_directory(&parent, name, Mode::from_raw_mode(0o777))?;
            if created {
                let at = Location {
                    parent,
                    name: name.to_owned(),
                };
                self.0.push((at, fs::fstat(&dir)?));
            }
            Ok(dir)
        })
    }

    fn keep(&mut self) {
        self.0.clear();
    }
}

impl Drop for RestoreParents {
    fn drop(&mut self) {
        for (at, created) in self.0.iter().rev() {
            if at.stat().is_ok_and(|found| same_item(&found, created)) {
                let _ = fs::unlinkat(&at.parent, &at.name, AtFlags::REMOVEDIR);
            }
        }
    }
}

fn kind(stat: &Stat) -> FileType {
    FileType::from_raw_mode(stat.st_mode)
}

pub(super) fn same_item(left: &Stat, right: &Stat) -> bool {
    left.st_dev == right.st_dev && left.st_ino == right.st_ino && kind(left) == kind(right)
}

fn summary(location: &Location, original: &Path) -> io::Result<NoteSummary> {
    let mut file = location.open_note()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = std::str::from_utf8(&bytes)
        .unwrap_or_else(|err| std::str::from_utf8(&bytes[..err.valid_up_to()]).unwrap());
    NoteSummary::extract(original, text, &file.metadata()?)
}

fn summaries(at: &Location, original: &Path, is_folder: bool) -> io::Result<Vec<NoteSummary>> {
    if !is_folder {
        return Ok(vec![summary(at, original)?]);
    }
    let dir = fs::openat(&at.parent, &at.name, DIRECTORY, Mode::empty())?;
    let mut todo = vec![PathBuf::new()];
    let mut notes = Vec::new();
    while let Some(path) = todo.pop() {
        let parent = directory(&dir, &path, None)?;
        for name in names(&parent)? {
            let relative = path.join(&name);
            let location = Location::at(&parent, Path::new(&name), None)?;
            match kind(&location.stat()?) {
                FileType::Directory => todo.push(relative),
                FileType::RegularFile if markdown(&relative) => {
                    notes.push(summary(&location, &original.join(relative))?);
                }
                _ => (),
            }
        }
    }
    notes.sort_unstable_by(|a, b| a.note.path.cmp(&b.note.path));
    Ok(notes)
}

fn entry(
    root: &Path,
    trash: &OwnedFd,
    id: PathBuf,
    original: PathBuf,
) -> io::Result<Option<(TrashEntry, Stat)>> {
    let location = Location::at(trash, &id, None)?;
    let stat = location.stat()?;
    let is_folder = match kind(&stat) {
        FileType::Directory if !is_template(&original) => true,
        FileType::RegularFile if markdown(&original) => false,
        _ => return Ok(None),
    };
    let (notes, preview_error) = match summaries(&location, &original, is_folder) {
        Ok(notes) => (notes, None),
        Err(err) => (Vec::new(), Some(err.to_string())),
    };
    Ok(Some((
        TrashEntry {
            original: original.clone(),
            is_folder,
            notes,
            preview_error,
            id,
            identity: TrashTarget {
                vault: root.to_owned(),
                original,
                is_folder,
                stat,
                rename_baseline: None,
            },
        },
        stat,
    )))
}

fn bucket_item(managed: &OwnedFd, bucket: &Path, depth: usize) -> io::Result<Option<PathBuf>> {
    let mut dir = match fs::openat(managed, bucket, DIRECTORY, Mode::empty()) {
        Ok(dir) => dir,
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let mut original = PathBuf::new();
    for level in 0..depth {
        let names = names(&dir)?;
        if depth == 2 && level == 0 && names.is_empty() {
            match templates::directory(&dir) {
                Ok(templates) => {
                    original.push(TEMPLATES);
                    dir = templates;
                    continue;
                }
                Err(err)
                    if err.kind() == io::ErrorKind::NotFound
                        || matches!(
                            Errno::from_io_error(&err),
                            Some(Errno::NOTDIR | Errno::LOOP)
                        ) =>
                {
                    return Ok(None);
                }
                Err(err) => return Err(err),
            }
        }
        let [name] = names.as_slice() else {
            return Ok(None);
        };
        original.push(name);
        if level + 1 < depth {
            dir = match fs::openat(&dir, name, DIRECTORY, Mode::empty()) {
                Ok(dir) => dir,
                Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => return Ok(None),
                Err(err) => return Err(err.into()),
            };
        }
    }
    if original.starts_with(TEMPLATES) && !is_template(&original) {
        return Ok(None);
    }
    Ok(Some(original))
}

pub(crate) fn list(root: &Path) -> io::Result<Vec<TrashEntry>> {
    let fd = vault_directory(root)?;
    let trash = match directory(&fd, Path::new(TRASH), None) {
        Ok(trash) => trash,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut entries = Vec::new();
    for name in names(&trash)? {
        let path = PathBuf::from(name);
        if let Some((entry, stat)) = entry(root, &trash, path.clone(), path)? {
            let stamp = (stat.st_mtime as i128) * 1_000_000_000 + (stat.st_mtime_nsec as i128);
            entries.push((stamp, entry));
        }
    }
    match fs::openat(&trash, MANAGED, DIRECTORY, Mode::empty()) {
        Ok(managed) => {
            for name in names(&managed)? {
                let Some((stamp, depth)) = name.to_str().and_then(|name| name.split_once('-'))
                else {
                    continue;
                };
                let (Ok(stamp), Ok(depth)) = (stamp.parse::<i128>(), depth.parse::<usize>()) else {
                    continue;
                };
                if depth == 0 {
                    continue;
                }
                let bucket = Path::new(&name);
                if let Some(original) = bucket_item(&managed, bucket, depth)?
                    && let Some((entry, _)) = entry(
                        root,
                        &trash,
                        Path::new(MANAGED).join(bucket).join(&original),
                        original,
                    )?
                {
                    entries.push((stamp, entry));
                }
            }
        }
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => (),
        Err(err) => return Err(err.into()),
    }
    entries.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.id.cmp(&a.1.id)));
    Ok(entries.into_iter().map(|(_, entry)| entry).collect())
}

fn stored_location(root: &Path, dir: &OwnedFd, entry: &TrashEntry) -> io::Result<Location> {
    if root != entry.identity.vault {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "trash entry belongs to a different vault",
        ));
    }
    let location = Location::at(dir, &Path::new(TRASH).join(entry.id()), None)?;
    if !same_item(&location.stat()?, &entry.identity.stat) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "trash entry was replaced",
        ));
    }
    Ok(location)
}

pub(crate) fn read(root: &Path, entry: &TrashEntry, path: &Path) -> io::Result<String> {
    let path = item_path(path)?;
    if !markdown(&path) {
        return Err(invalid_path());
    }
    let fd = vault_directory(root)?;
    let at = stored_location(root, &fd, entry)?;
    let original = &entry.identity.original;
    let mut file = if entry.identity.is_folder {
        let relative = path.strip_prefix(original).map_err(|_| invalid_path())?;
        let dir = fs::openat(&at.parent, &at.name, DIRECTORY, Mode::empty())?;
        if !same_item(&fs::fstat(&dir)?, &entry.identity.stat) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Location::visible_at(&dir, relative)?.open_note()?
    } else if path == *original {
        let file = at.open_note()?;
        if !same_item(&fs::fstat(&file)?, &entry.identity.stat) {
            return Err(io::ErrorKind::NotFound.into());
        }
        file
    } else {
        return Err(invalid_path());
    };
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

fn allocate_bucket(managed: &OwnedFd, depth: usize) -> io::Result<PathBuf> {
    let mut stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    loop {
        let name = format!("{stamp:039}-{depth}");
        match fs::mkdirat(managed, &name, Mode::RWXU) {
            Ok(()) => return Ok(name.into()),
            Err(Errno::EXIST) => stamp += 1,
            Err(err) => return Err(err.into()),
        }
    }
}

fn prune(vault: &OwnedFd, stored: &Path) {
    let managed = Path::new(TRASH).join(MANAGED);
    for parent in stored
        .ancestors()
        .skip(1)
        .take_while(|p| **p != managed && p.starts_with(&managed))
    {
        let Ok(at) = Location::at(vault, parent, None) else {
            break;
        };
        if fs::unlinkat(&at.parent, &at.name, AtFlags::REMOVEDIR).is_err() {
            break;
        }
    }
}

enum RelocationError {
    NotMoved(io::Error),
    RolledBack(io::Error),
    Moved(io::Error),
}

impl RelocationError {
    fn into_io(self) -> io::Error {
        match self {
            Self::NotMoved(err) | Self::RolledBack(err) | Self::Moved(err) => err,
        }
    }
}

fn relocate(
    vault: &mut Vault,
    source: &Location,
    target: &Location,
    stat: &Stat,
) -> Result<(), RelocationError> {
    relocate_checked(source, target, stat, || vault.rescan())
}

fn relocate_checked<T>(
    source: &Location,
    target: &Location,
    stat: &Stat,
    verify: impl FnOnce() -> io::Result<T>,
) -> Result<T, RelocationError> {
    let before = source.stat().map_err(RelocationError::NotMoved)?;
    if !same_item(&before, stat) {
        return Err(RelocationError::NotMoved(io::Error::other(
            "source changed before relocation",
        )));
    }
    source
        .rename_to(target)
        .map_err(RelocationError::NotMoved)?;
    let result = target.stat().and_then(|after| {
        if !same_item(&after, stat) {
            return Err(io::Error::other("item replaced during relocation"));
        }
        verify()
    });
    match result {
        Ok(value) => Ok(value),
        Err(refresh) => {
            let rollback = target.stat().and_then(|found| {
                if !same_item(&found, stat) {
                    return Err(io::Error::other("relocated item was replaced"));
                }
                target.rename_to(source)
            });
            match rollback {
                Ok(()) => Err(RelocationError::RolledBack(refresh)),
                Err(err) => Err(RelocationError::Moved(io::Error::other(format!(
                    "refresh failed: {refresh}; rollback failed: {err}"
                )))),
            }
        }
    }
}

fn item_path(path: &Path) -> io::Result<PathBuf> {
    if is_template(path) {
        Ok(path.components().collect())
    } else {
        visible_path(path)
    }
}

pub(crate) fn target(root: &Path, path: &Path) -> io::Result<TrashTarget> {
    let path = item_path(path)?;
    let stat = Location::visible_at(&vault_directory(root)?, &path)?.stat()?;
    let is_folder = match kind(&stat) {
        FileType::Directory if !is_template(&path) => true,
        FileType::RegularFile if markdown(&path) => false,
        _ => return Err(invalid_path()),
    };
    Ok(TrashTarget {
        vault: root.to_owned(),
        original: path,
        is_folder,
        stat,
        rename_baseline: None,
    })
}

pub(crate) fn move_item(vault: &mut Vault, item: &TrashTarget, save_dirty: bool) -> io::Result<()> {
    move_item_with_save(vault, item, save_dirty, Vault::save_draft)
}

fn move_item_with_save(
    vault: &mut Vault,
    item: &TrashTarget,
    save_dirty: bool,
    mut save: impl FnMut(&mut Vault, &Path) -> io::Result<()>,
) -> io::Result<()> {
    if item.rename_baseline.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a Trash target",
        ));
    }
    let path = item.path();
    let fd = vault_directory(&vault.root)?;
    let source = Location::visible_at(&fd, path)?;
    let stat = source.stat()?;
    if vault.root != item.vault || !same_item(&item.stat, &stat) {
        return Err(io::Error::other(
            "item changed since confirmation was requested",
        ));
    }
    let is_folder = item.is_folder;
    let affected = |note: &Path| {
        if is_folder {
            note.starts_with(path)
        } else {
            note == path
        }
    };
    for note in vault.dirty_notes().chain(vault.current_path()) {
        if !affected(note) && reserves(note, path) {
            let prefix: PathBuf = note.iter().take(path.iter().count()).collect();
            if let Ok(found) = Location::at(&fd, &prefix, None).and_then(|at| at.stat())
                && same_item(&found, &stat)
            {
                return Err(io::Error::other("an open note's path changed on disk"));
            }
        }
    }
    let dirty = vault
        .dirty_notes()
        .filter(|note| affected(note))
        .map(Path::to_owned)
        .collect::<Vec<_>>();
    if !dirty.is_empty() && !save_dirty {
        return Err(io::Error::other("item contains unsaved changes"));
    }
    for note in &dirty {
        let mut disk = Vec::new();
        Location::at(&fd, note, None)?
            .open_note()?
            .read_to_end(&mut disk)?;
        if disk != vault.drafts[note].saved.as_bytes() {
            return Err(io::Error::other(format!(
                "{}: note changed on disk since opening",
                note.display()
            )));
        }
    }
    let managed_path = Path::new(TRASH).join(MANAGED);
    let managed = directory(&fd, &managed_path, Some(Mode::RWXU))?;
    let stored = managed_path
        .join(allocate_bucket(&managed, path.components().count())?)
        .join(path);
    let result = (|| {
        let target =
            Location::at(&fd, &stored, Some(Mode::RWXU)).map_err(RelocationError::NotMoved)?;
        for note in &dirty {
            save(vault, note).map_err(RelocationError::NotMoved)?;
        }
        let refreshed = source.stat().map_err(RelocationError::NotMoved)?;
        let changed = if is_template(path) && !dirty.is_empty() {
            !vault.drafts[path].identity.matches_selection(&refreshed)
        } else {
            (is_folder || dirty.is_empty()) && !same_item(&refreshed, &stat)
        };
        if kind(&refreshed) != kind(&stat) || changed {
            return Err(RelocationError::NotMoved(io::Error::other(
                "source changed before moving to trash",
            )));
        }
        relocate(vault, &source, &target, &refreshed)
    })();
    if matches!(&result, Ok(()) | Err(RelocationError::Moved(_))) {
        vault.drafts.retain(|note, _| !affected(note));
        if vault.current_path().is_some_and(affected) {
            vault.current = None;
        }
    } else {
        prune(&fd, &stored);
    }
    result.map_err(RelocationError::into_io)
}

fn restore_name(path: &Path, is_folder: bool, attempt: usize) -> OsString {
    if attempt == 0 {
        return path.file_name().unwrap().to_owned();
    }
    let mut name = if is_folder {
        path.file_name()
    } else {
        path.file_stem()
    }
    .unwrap()
    .to_owned();
    if attempt == 1 {
        name.push(" (restored)");
    } else {
        name.push(format!(" (restored {attempt})"));
    }
    if !is_folder && let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    name
}

fn folded(name: &OsStr) -> String {
    name.to_string_lossy()
        .nfkc()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .collect()
}

pub(crate) fn reserves(draft: &Path, destination: &Path) -> bool {
    let mut draft = draft.iter();
    destination.iter().all(|part| {
        draft
            .next()
            .is_some_and(|name| name == part || folded(name) == folded(part))
    })
}

pub(crate) fn restore(vault: &mut Vault, entry: &TrashEntry) -> io::Result<PathBuf> {
    let fd = vault_directory(&vault.root)?;
    let source = stored_location(&vault.root, &fd, entry)?;
    let original = &entry.identity.original;
    let parent = original.parent().unwrap();
    if vault
        .dirty_notes()
        .chain(vault.current_path())
        .any(|draft| reserves(parent, draft))
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "restore parent has unsaved changes",
        ));
    }
    let mut parents = RestoreParents::default();
    let opened = parents.open(&fd, parent)?;
    if is_template(original)
        && !same_item(
            &fs::fstat(&opened)?,
            &fs::fstat(templates::directory(&fd)?)?,
        )
    {
        return Err(invalid_path());
    }
    let mut target = Location {
        parent: opened,
        name: OsString::new(),
    };
    for attempt in 0..=usize::MAX {
        target.name = restore_name(original, entry.identity.is_folder, attempt);
        let actual = parent.join(&target.name);
        if vault
            .dirty_notes()
            .chain(vault.current_path())
            .any(|draft| reserves(draft, &actual))
        {
            continue;
        }
        match relocate(vault, &source, &target, &entry.identity.stat) {
            Ok(()) => {
                parents.keep();
                prune(&fd, &Path::new(TRASH).join(entry.id()));
                return Ok(actual);
            }
            Err(RelocationError::NotMoved(err)) if err.kind() == io::ErrorKind::AlreadyExists => (),
            Err(RelocationError::Moved(err)) => {
                parents.keep();
                prune(&fd, &Path::new(TRASH).join(entry.id()));
                return Err(err);
            }
            Err(err) => return Err(err.into_io()),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no available restore name",
    ))
}

#[cfg(test)]
mod tests {
    use std::fs as disk;

    use super::*;
    use tempfile::tempdir;

    #[test]
    fn trash_rejects_a_template_replaced_after_saving_the_dirty_draft() -> io::Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        let path = vault.create_template()?;
        let file = root.path().join(&path);
        let saved = root.path().join(".saved");
        vault.edit("saved before trash")?;
        let target = vault.trash_target(&path)?;

        let result = move_item_with_save(&mut vault, &target, true, |vault, note| {
            vault.save_draft(note)?;
            disk::rename(&file, &saved)?;
            disk::write(&file, "external replacement")
        });

        assert!(result.is_err());
        assert_eq!(disk::read(&file)?, b"external replacement");
        assert_eq!(disk::read(&saved)?, b"saved before trash");
        assert!(vault.trash_entries()?.is_empty());
        assert_eq!(vault.current_path(), Some(path.as_path()));
        assert_eq!(vault.text(), Some("saved before trash"));
        Ok(())
    }
}
