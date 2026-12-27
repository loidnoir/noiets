use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::Path,
};

use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, Dir, FileType, Mode, OFlags, RenameFlags},
};

pub(crate) const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

pub(crate) fn vault_directory(root: &Path) -> io::Result<OwnedFd> {
    let mut dir = fs::open("/", DIRECTORY, Mode::empty())?;
    for name in root.strip_prefix("/").map_err(io::Error::other)? {
        dir = fs::openat(dir, name, DIRECTORY, Mode::empty())?;
    }
    Ok(dir)
}

pub(crate) fn open_regular_file(dir: &OwnedFd, name: &OsStr, access: OFlags) -> io::Result<File> {
    let attrs = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(attrs.st_mode) != FileType::RegularFile {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = File::from(fs::openat(
        dir,
        name,
        access | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

pub(crate) struct PendingNote<'a> {
    dir: &'a OwnedFd,
    name: OsString,
    file: File,
    published: bool,
}

impl<'a> PendingNote<'a> {
    pub(crate) fn stage(dir: &'a OwnedFd, parent: &Path, text: &str) -> io::Result<Self> {
        let mut staged = tempfile::Builder::new()
            .prefix(".noiets-new-")
            .disable_cleanup(true)
            .make_in(parent, |path| {
                let name = path.file_name().unwrap().to_owned();
                let file = fs::openat(
                    dir,
                    &name,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::from_raw_mode(0o600),
                )?;
                Ok(Self {
                    dir,
                    name,
                    file: File::from(file),
                    published: false,
                })
            })?
            .into_file();
        staged.file.write_all(text.as_bytes())?;
        Ok(staged)
    }

    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    pub(crate) fn publish(&mut self, name: &OsStr) -> io::Result<()> {
        self.rename(name, RenameFlags::NOREPLACE)
    }

    pub(crate) fn replace(
        &mut self,
        name: &OsStr,
        expected: crate::NoteIdentity,
    ) -> io::Result<()> {
        self.rename(name, RenameFlags::EXCHANGE)?;
        let displaced = fs::statat(self.dir, &self.name, AtFlags::SYMLINK_NOFOLLOW)?;
        if !self.is_at(name)? {
            return Err(io::Error::other(format!(
                "note changed during save; previous file retained at {:?}",
                self.name
            )));
        }
        if !expected.matches_stat(&displaced) {
            fs::renameat_with(self.dir, &self.name, self.dir, name, RenameFlags::EXCHANGE)?;
            self.published = false;
            return Err(io::Error::other("note changed during save"));
        }
        fs::unlinkat(self.dir, &self.name, AtFlags::empty())?;
        Ok(())
    }

    fn rename(&mut self, name: &OsStr, flags: RenameFlags) -> io::Result<()> {
        if !self.is_at(&self.name)? {
            return Err(io::Error::other("staged note was replaced"));
        }
        fs::renameat_with(self.dir, &self.name, self.dir, name, flags)?;
        self.published = true;
        Ok(())
    }

    fn is_at(&self, name: &OsStr) -> io::Result<bool> {
        let opened = fs::fstat(&self.file)?;
        let named = fs::statat(self.dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        Ok((opened.st_dev, opened.st_ino) == (named.st_dev, named.st_ino))
    }
}

impl Drop for PendingNote<'_> {
    fn drop(&mut self) {
        if !self.published && self.is_at(&self.name).unwrap_or(false) {
            let _ = fs::unlinkat(self.dir, &self.name, AtFlags::empty());
        }
    }
}

#[test]
fn saving_does_not_discard_a_file_replaced_at_publication() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let parent = root.path().canonicalize()?;
    let dir = vault_directory(&parent)?;
    let path = parent.join("Brief.md");
    std::fs::write(&path, "original")?;
    let original = File::open(&path)?;
    let expected = crate::NoteIdentity::from_metadata(&original.metadata()?);
    let mut pending = PendingNote::stage(&dir, &parent, "draft")?;
    std::fs::rename(&path, parent.join("old"))?;
    std::fs::write(&path, "other writer")?;
    assert!(pending.replace(OsStr::new("Brief.md"), expected).is_err());
    drop(pending);
    assert_eq!(std::fs::read(&path)?, b"other writer");
    assert_eq!(std::fs::read_dir(parent)?.count(), 2);
    Ok(())
}

pub(crate) fn visible(name: &OsStr) -> bool {
    !name.as_bytes().starts_with(b".") && !name.as_bytes().contains(&0)
}

pub(crate) fn names(dir: &OwnedFd) -> io::Result<Vec<OsString>> {
    let mut names = Vec::new();
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if visible(name) {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

pub(crate) fn require_exact_name(dir: &OwnedFd, name: &OsStr) -> io::Result<()> {
    if !names(dir)?.iter().any(|actual| actual == name) {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(())
}

pub(crate) fn exact_directory(anchor: &OwnedFd, path: &Path) -> io::Result<OwnedFd> {
    let mut dir = fs::openat(anchor, ".", DIRECTORY, Mode::empty())?;
    for name in path {
        require_exact_name(&dir, name)?;
        dir = fs::openat(&dir, name, DIRECTORY, Mode::empty())?;
    }
    Ok(dir)
}
