use std::{
    ffi::OsStr,
    io,
    path::{Component, Path, PathBuf},
};

use rustix::{
    fd::OwnedFd,
    fs::{self, Mode},
    io::Errno,
};

use crate::{
    Draft, NoteIdentity, NoteSummary, TEMPLATES, Vault,
    metadata::NEW_NOTE_TEMPLATE,
    native_fs::{PendingNote, exact_directory, vault_directory, visible},
    templates::native as templates,
    trash::reserves,
};

fn open_parent(root: &Path, parent: &Path) -> io::Result<(OwnedFd, PathBuf)> {
    let parent: PathBuf = parent
        .components()
        .map(|part| match part {
            Component::Normal(name) if visible(name) => Ok(name),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a visible vault-relative folder",
            )),
        })
        .collect::<io::Result<_>>()?;
    Ok((exact_directory(&vault_directory(root)?, &parent)?, parent))
}

fn names(base: &str, extension: &str) -> impl Iterator<Item = String> {
    std::iter::once(format!("{base}{extension}"))
        .chain((2..=usize::MAX).map(move |n| format!("{base} {n}{extension}")))
}

pub(super) fn note(vault: &mut Vault, parent: &Path) -> io::Result<PathBuf> {
    let (dir, parent) = open_parent(&vault.root, parent)?;
    publish_note(vault, &dir, &parent, NEW_NOTE_TEMPLATE.into(), None)
}

pub(super) fn template(vault: &mut Vault) -> io::Result<PathBuf> {
    let dir = templates::create_directory(&vault_directory(&vault.root)?)?;
    publish_note(
        vault,
        &dir,
        Path::new(TEMPLATES),
        NEW_NOTE_TEMPLATE.into(),
        None,
    )
}

pub(super) fn from_template(
    vault: &mut Vault,
    parent: &Path,
    template: &Path,
) -> io::Result<PathBuf> {
    let (dir, parent) = open_parent(&vault.root, parent)?;
    let (text, attrs) = templates::read(&vault.root, template)?;
    let identity = NoteIdentity::from_metadata(&attrs);
    if let Some(pos) = vault.summary_index(template)
        && !vault.summary_identities[pos].same_version(identity)
    {
        return Err(io::Error::other("listed template changed on disk"));
    }
    publish_note(vault, &dir, &parent, text, Some((template, identity)))
}

fn publish_note(
    vault: &mut Vault,
    dir: &OwnedFd,
    parent: &Path,
    text: String,
    source: Option<(&Path, NoteIdentity)>,
) -> io::Result<PathBuf> {
    let mut staged = PendingNote::stage(dir, &vault.root.join(parent), &text)?;
    staged.file().sync_all()?;
    let original = fs::fstat(dir)?;
    for name in names("Untitled", ".md") {
        let path = parent.join(&name);
        if vault.drafts.keys().any(|draft| reserves(draft, &path)) {
            continue;
        }
        let anchor = vault_directory(&vault.root)?;
        let current = if parent == Path::new(TEMPLATES) {
            templates::directory(&anchor)?
        } else {
            exact_directory(&anchor, parent)?
        };
        let current = fs::fstat(&current)?;
        if (original.st_dev, original.st_ino) != (current.st_dev, current.st_ino) {
            return Err(io::Error::other("creation directory changed on disk"));
        }
        if let Some((template, identity)) = source {
            templates::verify(&vault.root, template, identity)?;
        }
        match staged.publish(OsStr::new(&name)) {
            Ok(()) => {
                let index_error =
                    |err| io::Error::other(format!("note was created; indexing failed: {err}"));
                let attrs = staged.file().metadata().map_err(index_error)?;
                let identity = NoteIdentity::from_metadata(&attrs);
                let summary = NoteSummary::extract(&path, &text, &attrs).map_err(index_error)?;
                vault
                    .record_saved_summary(summary, identity)
                    .map_err(index_error)?;
                vault
                    .drafts
                    .insert(path.clone(), Draft::new(text, identity));
                vault.select(&path);
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub(super) fn folder(vault: &mut Vault, parent: &Path) -> io::Result<PathBuf> {
    let (dir, parent) = open_parent(&vault.root, parent)?;
    for name in names("Untitled Folder", "") {
        match fs::mkdirat(&dir, &name, Mode::from_raw_mode(0o777)) {
            Ok(()) => {
                let path = parent.join(name);
                if let Err(pos) = vault.folders.binary_search(&path) {
                    vault.folders.insert(pos, path.clone());
                }
                return Ok(path);
            }
            Err(Errno::EXIST) => continue,
            Err(err) => return Err(err.into()),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
