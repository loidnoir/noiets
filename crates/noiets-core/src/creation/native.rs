use std::{
    ffi::OsString,
    fmt::Display,
    fs::File,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, Mode, OFlags, RenameFlags},
    io::Errno,
};

use crate::{
    Draft, NoteIdentity, NoteSummary, Vault,
    metadata::NEW_NOTE_TEMPLATE,
    native_fs::{DIRECTORY, exact_directory, visible},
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
    let mut dir = fs::open("/", DIRECTORY, Mode::empty())?;
    for name in root.strip_prefix("/").map_err(io::Error::other)? {
        dir = fs::openat(dir, name, DIRECTORY, Mode::empty())?;
    }
    Ok((exact_directory(&dir, &parent)?, parent))
}

fn names(base: &str, extension: &str) -> impl Iterator<Item = String> {
    std::iter::once(format!("{base}{extension}"))
        .chain((2..=usize::MAX).map(move |n| format!("{base} {n}{extension}")))
}

struct PendingNote<'a> {
    dir: &'a OwnedFd,
    name: OsString,
    file: File,
    published: bool,
}

impl Drop for PendingNote<'_> {
    fn drop(&mut self) {
        if !self.published
            && let Ok(file) = fs::fstat(&self.file)
            && let Ok(entry) = fs::statat(self.dir, &self.name, AtFlags::SYMLINK_NOFOLLOW)
            && (file.st_dev, file.st_ino) == (entry.st_dev, entry.st_ino)
        {
            let _ = fs::unlinkat(self.dir, &self.name, AtFlags::empty());
        }
    }
}

fn index_error(err: impl Display) -> io::Error {
    io::Error::other(format!("note was created; indexing failed: {err}"))
}

pub(super) fn note(vault: &mut Vault, parent: &Path) -> io::Result<PathBuf> {
    let (dir, parent) = open_parent(&vault.root, parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".noiets-new-")
        .disable_cleanup(true)
        .make_in(vault.root.join(&parent), |path| {
            let name = path.file_name().unwrap().to_owned();
            let file = fs::openat(
                &dir,
                &name,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )?;
            Ok(PendingNote {
                dir: &dir,
                name,
                file: File::from(file),
                published: false,
            })
        })?;
    let staged = staged.as_file_mut();
    staged.file.write_all(NEW_NOTE_TEMPLATE.as_bytes())?;
    staged.file.sync_all()?;
    for name in names("Untitled", ".md") {
        let path = parent.join(&name);
        if vault.drafts.contains_key(&path) {
            continue;
        }
        match fs::renameat_with(&dir, &staged.name, &dir, &name, RenameFlags::NOREPLACE) {
            Ok(()) => {
                staged.published = true;
                let attrs = staged.file.metadata().map_err(index_error)?;
                let summary =
                    NoteSummary::extract(&path, NEW_NOTE_TEMPLATE, &attrs).map_err(index_error)?;
                let indexed = vault.index.upsert(&summary.note);
                vault.update_summary(summary, NoteIdentity::from_metadata(&attrs));
                indexed.map_err(index_error)?;
                vault.drafts.insert(
                    path.clone(),
                    Draft::new(
                        NEW_NOTE_TEMPLATE.into(),
                        NoteIdentity::from_metadata(&attrs),
                    ),
                );
                vault.select(&path);
                return Ok(path);
            }
            Err(Errno::EXIST) => continue,
            Err(err) => return Err(err.into()),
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
