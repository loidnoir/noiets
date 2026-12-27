use std::collections::BTreeMap;

use super::*;
use crate::{Draft, NoteIdentity};

pub(crate) fn active_rename_target(
    root: &Path,
    path: &Path,
    listed: NoteIdentity,
    draft: &Draft,
) -> io::Result<TrashTarget> {
    let mut item = target(root, path)?;
    let anchor = vault_directory(root)?;
    let at = Location::visible_at(&anchor, item.path())?;
    let identity = verify_active_note(&at, &item.stat, draft)?;
    if !listed.same_file(identity) {
        return Err(io::Error::other("listed note changed on disk"));
    }
    item.rename_baseline = Some(RenameBaseline(draft.saved.as_str().into()));
    Ok(item)
}

pub(crate) fn rename_visible(
    vault: &mut Vault,
    item: &TrashTarget,
    name: &str,
) -> io::Result<PathBuf> {
    let name = name.trim();
    if name.is_empty()
        || !visible(OsStr::new(name))
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err(invalid_path());
    }
    let mut name = OsString::from(name);
    if !item.is_folder
        && let Some(extension) = item.path().extension()
    {
        name.push(".");
        name.push(extension);
    }
    relocate_visible(vault, item, None, name)
}

pub(crate) fn move_visible(
    vault: &mut Vault,
    item: &TrashTarget,
    folder: &Path,
) -> io::Result<PathBuf> {
    let folder = if folder.as_os_str().is_empty() {
        PathBuf::new()
    } else {
        listed_folder(vault, folder)?
    };
    move_into(vault, item, &folder, None)
}

pub(crate) fn move_destination(vault: &Vault, folder: &Path) -> io::Result<TrashTarget> {
    let original = listed_folder(vault, folder)?;
    let anchor = vault_directory(&vault.root)?;
    let stat = Location::at(&anchor, &original, None)?.stat()?;
    if kind(&stat) != FileType::Directory {
        return Err(invalid_path());
    }
    Ok(TrashTarget {
        vault: vault.root.clone(),
        original,
        is_folder: true,
        stat,
        rename_baseline: None,
    })
}

pub(crate) fn move_visible_to(
    vault: &mut Vault,
    item: &TrashTarget,
    folder: &TrashTarget,
) -> io::Result<PathBuf> {
    if vault.root != folder.vault || !folder.is_folder() {
        return Err(invalid_path());
    }
    let path = listed_folder(vault, folder.path())?;
    move_into(vault, item, &path, Some(&folder.stat))
}

fn listed_folder(vault: &Vault, folder: &Path) -> io::Result<PathBuf> {
    let folder = visible_path(folder)?;
    if vault.folders.binary_search(&folder).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "destination folder is not listed",
        ));
    }
    Ok(folder)
}

fn move_into(
    vault: &mut Vault,
    item: &TrashTarget,
    folder: &Path,
    snapshot: Option<&Stat>,
) -> io::Result<PathBuf> {
    if item.rename_baseline.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a Move target",
        ));
    }
    if is_template(item.path()) || folder.starts_with(item.path()) {
        return Err(invalid_path());
    }
    let name = item.path().file_name().ok_or_else(invalid_path)?.to_owned();
    relocate_visible(vault, item, Some((folder, snapshot)), name)
}

fn numbered_name(path: &Path, number: usize) -> OsString {
    let mut name = path.file_stem().unwrap().to_owned();
    name.push(format!(" {number}"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    name
}

fn remapped(note: &Path, source: &Path, destination: &Path) -> PathBuf {
    if note == source {
        destination.to_owned()
    } else {
        destination.join(note.strip_prefix(source).unwrap())
    }
}

fn relocate_visible(
    vault: &mut Vault,
    item: &TrashTarget,
    move_into: Option<(&Path, Option<&Stat>)>,
    name: OsString,
) -> io::Result<PathBuf> {
    let path = item.path();
    let anchor = vault_directory(&vault.root)?;
    let source = Location::visible_at(&anchor, path)?;
    let stat = source.stat()?;
    let active_draft = vault
        .drafts
        .get(path)
        .filter(|_| move_into.is_none() && !item.is_folder && vault.current_path() == Some(path));
    let same_timestamps = (stat.st_ctime, stat.st_ctime_nsec)
        == (item.stat.st_ctime, item.stat.st_ctime_nsec)
        && (stat.st_mtime, stat.st_mtime_nsec) == (item.stat.st_mtime, item.stat.st_mtime_nsec);
    let same_selection = match &item.rename_baseline {
        Some(baseline) => active_draft.is_some_and(|draft| draft.saved == baseline.0.as_ref()),
        None => {
            same_timestamps
                || active_draft.is_some_and(|draft| draft.identity.matches_selection(&item.stat))
        }
    };
    if vault.root != item.vault || !same_item(&stat, &item.stat) || !same_selection {
        return Err(io::Error::other("item changed since it was selected"));
    }
    if let Some(draft) = active_draft {
        verify_active_note(&source, &stat, draft)?;
    }
    let active_rename = active_draft.is_some();

    let parent_path = path.parent().unwrap();
    let (destination, expected) = move_into.unwrap_or((parent_path, None));
    let parent = relocation_parent(&anchor, destination)?;
    if let Some(expected) = expected
        && !same_item(expected, &fs::fstat(&parent)?)
    {
        return Err(io::Error::other(
            "destination folder changed since it was selected",
        ));
    }
    let mut target = Location {
        parent,
        name: OsString::new(),
    };
    if destination == parent_path && name == source.name {
        return Ok(path.to_owned());
    }

    let affected = |note: &Path| affects(item, note);
    for (note, draft) in &vault.drafts {
        if affected(note) {
            if !active_rename {
                verify_draft(&anchor, note, draft)?;
            }
        } else if reserves(note, path) {
            let prefix: PathBuf = note.iter().take(path.iter().count()).collect();
            let alias = Location::at(&anchor, &prefix, None)
                .and_then(|at| at.stat())
                .is_ok_and(|found| same_item(&found, &stat));
            let candidate = remapped(note, &prefix, path);
            let renamed = Location::visible_at(&anchor, &candidate)
                .and_then(|at| at.stat())
                .is_ok_and(|found| {
                    kind(&found) == FileType::RegularFile && draft.identity.matches_stat(&found)
                });
            if alias || renamed {
                return Err(io::Error::other("an open note's path changed on disk"));
            }
        }
    }

    let last = vault
        .cache_dir
        .as_deref()
        .and_then(|dir| Vault::cache_store(&vault.root, dir))
        .and_then(|store| store.last_note().ok().flatten())
        .filter(|note| !is_template(note));
    let moved_last = last.as_deref().filter(|note| {
        affected(note)
            && markdown(note)
            && Location::visible_at(&anchor, note)
                .and_then(|at| at.stat())
                .is_ok_and(|found| kind(&found) == FileType::RegularFile)
    });
    let reserved = |vault: &Vault, matches: &dyn Fn(&Path) -> bool| {
        vault
            .drafts
            .keys()
            .map(PathBuf::as_path)
            .filter(|note| !affected(note))
            .chain(last.as_deref().filter(|_| moved_last.is_none()))
            .any(matches)
    };
    if reserved(vault, &|note| reserves(destination, note)) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination folder reserves a note path",
        ));
    }

    let moving = move_into.is_some();
    let numbers = 2..=if moving { usize::MAX } else { 1 };
    for name in std::iter::once(name).chain(numbers.map(|number| numbered_name(path, number))) {
        let candidate = destination.join(&name);
        if reserved(vault, &|note| reserves(note, &candidate)) {
            if moving {
                continue;
            }
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "name is reserved by a note",
            ));
        }
        target.name = name;
        let verify = |drafts: &BTreeMap<PathBuf, Draft>| {
            verify_destination(drafts, item, &anchor, destination, &target, active_rename)
        };
        let result = relocate_checked(&source, &target, &stat, || vault.rescan_checked(verify));
        if moving
            && matches!(&result, Err(RelocationError::NotMoved(err)) if err.kind() == io::ErrorKind::AlreadyExists)
        {
            continue;
        }
        return finish_visible(vault, item, moved_last, candidate, result, verify);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn affects(item: &TrashTarget, note: &Path) -> bool {
    note == item.path() || (item.is_folder && note.starts_with(item.path()))
}

struct VerifiedDestination {
    path: PathBuf,
    active_note: Option<NoteIdentity>,
}

fn finish_visible(
    vault: &mut Vault,
    item: &TrashTarget,
    last: Option<&Path>,
    candidate: PathBuf,
    result: Result<VerifiedDestination, RelocationError>,
    verify: impl FnOnce(&BTreeMap<PathBuf, Draft>) -> io::Result<VerifiedDestination>,
) -> io::Result<PathBuf> {
    let (destination, failure) = match result {
        Ok(destination) => (Some(destination), None),
        Err(RelocationError::Moved(failure)) => (verify(&vault.drafts).ok(), Some(failure)),
        Err(err) => return Err(err.into_io()),
    };
    if let Some(VerifiedDestination {
        path: actual,
        active_note,
    }) = &destination
    {
        let path = item.path();
        let relocated = vault
            .drafts
            .extract_if(.., |note, _| affects(item, note))
            .map(|(note, draft)| (remapped(&note, path, actual), draft))
            .collect::<Vec<_>>();
        vault.drafts.extend(relocated);
        if let Some(identity) = active_note {
            vault.drafts.get_mut(actual).unwrap().identity = *identity;
        }
        if let Some(current) = vault.current.as_mut().filter(|note| affects(item, note)) {
            *current = remapped(current, path, actual);
        }
        if let Some(last) = last
            && let Some(dir) = vault.cache_dir.as_deref()
            && let Some(store) = Vault::cache_store(&vault.root, dir)
            && store.last_note().ok().flatten().as_deref() == Some(last)
        {
            let _ = store.set_last_note(&remapped(last, path, actual));
        }
    }
    let actual = destination.map(|destination| destination.path);
    match failure {
        Some(failure) => Err(io::Error::other(PartialRelocation {
            attempted: candidate,
            reconciled: actual,
            failure,
        })),
        None => Ok(actual.unwrap()),
    }
}

fn verify_destination(
    drafts: &BTreeMap<PathBuf, Draft>,
    item: &TrashTarget,
    anchor: &OwnedFd,
    folder: &Path,
    target: &Location,
    active_rename: bool,
) -> io::Result<VerifiedDestination> {
    let path = relocated_path(anchor, folder, target, &item.stat)?;
    let mut active_note = None;
    for (note, draft) in drafts.iter().filter(|(note, _)| affects(item, note)) {
        if active_rename {
            let at = Location::visible_at(anchor, &path)?;
            active_note = Some(verify_active_note(&at, &at.stat()?, draft)?);
        } else {
            verify_draft(anchor, &remapped(note, item.path(), &path), draft)?;
        }
    }
    Ok(VerifiedDestination { path, active_note })
}

fn verify_active_note(at: &Location, stat: &Stat, draft: &Draft) -> io::Result<NoteIdentity> {
    let mut file = at.open_note()?;
    let identity = NoteIdentity::from_metadata(&file.metadata()?);
    let changed = || io::Error::other("active note changed on disk since opening");
    if !draft.identity.same_file(identity) || !identity.matches_selection(stat) {
        return Err(changed());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let after = at.stat()?;
    if bytes != draft.saved.as_bytes()
        || !same_item(&after, stat)
        || !identity.matches_selection(&after)
    {
        return Err(changed());
    }
    Ok(identity)
}

fn verify_draft(anchor: &OwnedFd, path: &Path, draft: &Draft) -> io::Result<()> {
    let disk = Location::visible_at(anchor, path)?.stat()?;
    if kind(&disk) != FileType::RegularFile || !draft.identity.matches_stat(&disk) {
        return Err(io::Error::other(format!(
            "{}: draft's file changed on disk",
            path.display()
        )));
    }
    Ok(())
}

fn relocation_parent(anchor: &OwnedFd, folder: &Path) -> io::Result<OwnedFd> {
    if folder == Path::new(TEMPLATES) {
        templates::directory(anchor)
    } else {
        exact_directory(anchor, folder)
    }
}

fn relocated_path(
    anchor: &OwnedFd,
    folder: &Path,
    target: &Location,
    stat: &Stat,
) -> io::Result<PathBuf> {
    let dir = relocation_parent(anchor, folder)?;
    if !same_item(&fs::fstat(&dir)?, &fs::fstat(&target.parent)?) {
        return Err(io::Error::other(
            "destination folder changed during relocation",
        ));
    }
    if !same_item(&target.stat()?, stat) {
        return Err(io::Error::other("relocated item was replaced"));
    }
    let names = names(&dir)?;
    if names.contains(&target.name) {
        return Ok(folder.join(&target.name));
    }
    let spelling = folded(&target.name);
    for name in names {
        if folded(&name) == spelling
            && fs::statat(&dir, &name, AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|found| same_item(&found, stat))
        {
            return Ok(folder.join(name));
        }
    }
    Err(io::Error::other(
        "relocated item is no longer at its destination",
    ))
}

#[cfg(test)]
mod tests {
    use std::fs as disk;

    use super::*;
    use tempfile::tempdir;

    #[test]
    fn failed_rollback_only_rekeys_verified_drafts() -> io::Result<()> {
        for replace_descendant in [false, true] {
            let root = tempdir()?;
            let cache = tempdir()?;
            let old = Path::new("Old/A.md");
            let new = Path::new("New/A.md");
            disk::create_dir(root.path().join("Old"))?;
            disk::write(root.path().join(old), "original")?;
            let mut vault = Vault::with_cache(root.path(), cache.path())?;
            vault.open_note(old)?;
            vault.edit("draft")?;
            let folder = vault.trash_target(Path::new("Old"))?;
            let anchor = vault_directory(vault.root())?;
            let source = Location::visible_at(&anchor, folder.path())?;
            let target = Location::at(&anchor, Path::new("New"), None)?;
            let verify = |drafts: &BTreeMap<PathBuf, Draft>| {
                verify_destination(drafts, &folder, &anchor, Path::new(""), &target, false)
            };
            let result = relocate_checked(&source, &target, &folder.stat, || {
                vault.rescan_checked(|drafts| {
                    disk::create_dir(root.path().join("Old"))?;
                    disk::write(root.path().join(old), "original")?;
                    if replace_descendant {
                        disk::rename(root.path().join(new), root.path().join("Original.md"))?;
                        disk::write(root.path().join(new), "original")?;
                        assert!(verify(drafts).is_err());
                    } else {
                        assert_eq!(verify(drafts)?.path, Path::new("New"));
                    }
                    Err(io::Error::other("injected verification failure"))
                })
            });
            let err = finish_visible(&mut vault, &folder, Some(old), "New".into(), result, verify)
                .unwrap_err();
            let failure = err
                .get_ref()
                .unwrap()
                .downcast_ref::<PartialRelocation>()
                .unwrap();
            assert_eq!(failure.attempted_path(), Path::new("New"));
            assert_eq!(vault.notes()?[0].path, old);
            assert_eq!(vault.text(), Some("draft"));
            if replace_descendant {
                assert_eq!(failure.reconciled_path(), None);
                assert_eq!(vault.current_path(), Some(old));
                assert!(vault.save_changes().is_err());
                assert_eq!(disk::read(root.path().join(old))?, b"original");
            } else {
                assert_eq!(failure.reconciled_path(), Some(Path::new("New")));
                assert_eq!(vault.current_path(), Some(new));
                vault.save_changes()?;
                assert_eq!(disk::read(root.path().join(new))?, b"draft");
            }
        }
        Ok(())
    }
}
