use std::{
    ffi::OsStr,
    fs::{File, Metadata},
    io::{self, Read},
    path::Path,
};

use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, Dir, Mode, OFlags},
    io::Errno,
};

use crate::{
    NoteIdentity, NoteSummary, TEMPLATES, is_template,
    native_fs::{
        DIRECTORY, PendingNote, names, open_regular_file, require_exact_name, vault_directory,
    },
    storage::copy_file_metadata,
};

pub(crate) fn directory(anchor: &OwnedFd) -> io::Result<OwnedFd> {
    for entry in Dir::read_from(anchor)? {
        if entry?.file_name().to_bytes() == TEMPLATES.as_bytes() {
            return Ok(fs::openat(anchor, TEMPLATES, DIRECTORY, Mode::empty())?);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

pub(crate) fn create_directory(anchor: &OwnedFd) -> io::Result<OwnedFd> {
    match fs::mkdirat(anchor, TEMPLATES, Mode::from_raw_mode(0o777)) {
        Ok(()) | Err(Errno::EXIST) => directory(anchor),
        Err(err) => Err(err.into()),
    }
}

fn location<'a>(root: &Path, path: &'a Path) -> io::Result<(OwnedFd, &'a OsStr)> {
    if !is_template(path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let dir = directory(&vault_directory(root)?)?;
    let name = path.file_name().unwrap();
    require_exact_name(&dir, name)?;
    Ok((dir, name))
}

fn unchanged(dir: &OwnedFd, name: &OsStr, identity: NoteIdentity) -> io::Result<()> {
    let attrs = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if !identity.matches_selection(&attrs) {
        return Err(io::Error::other("template changed on disk"));
    }
    Ok(())
}

pub(crate) fn verify(root: &Path, path: &Path, identity: NoteIdentity) -> io::Result<()> {
    let (dir, name) = location(root, path)?;
    unchanged(&dir, name, identity)
}

fn read_file(dir: &OwnedFd, name: &OsStr) -> io::Result<(String, Metadata)> {
    let mut file = open_regular_file(dir, name, OFlags::RDONLY)?;
    let attrs = file.metadata()?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    unchanged(dir, name, NoteIdentity::from_metadata(&attrs))?;
    Ok((text, attrs))
}

pub(crate) fn read(root: &Path, path: &Path) -> io::Result<(String, Metadata)> {
    let (dir, name) = location(root, path)?;
    let (text, attrs) = read_file(&dir, name)?;
    verify(root, path, NoteIdentity::from_metadata(&attrs))?;
    Ok((text, attrs))
}

pub(crate) fn scan(root: &Path) -> io::Result<Vec<(NoteSummary, NoteIdentity)>> {
    let dir = match directory(&vault_directory(root)?) {
        Ok(dir) => dir,
        Err(err)
            if matches!(
                Errno::from_io_error(&err),
                Some(Errno::NOENT | Errno::NOTDIR | Errno::LOOP)
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(err) => return Err(err),
    };
    let mut listed = Vec::new();
    for name in names(&dir)? {
        let path = Path::new(TEMPLATES).join(&name);
        if is_template(&path) {
            match read_file(&dir, &name) {
                Ok((text, attrs)) => listed.push((
                    NoteSummary::extract(&path, &text, &attrs)?,
                    NoteIdentity::from_metadata(&attrs),
                )),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::InvalidInput
                            | io::ErrorKind::InvalidData
                            | io::ErrorKind::PermissionDenied
                    ) => {}
                Err(err) => return Err(err),
            }
        }
    }
    Ok(listed)
}

pub(crate) fn write(
    root: &Path,
    path: &Path,
    text: &str,
    previous: &str,
    identity: NoteIdentity,
) -> io::Result<File> {
    let (dir, name) = location(root, path)?;
    let mut original = open_regular_file(&dir, name, OFlags::RDWR)?;
    original.try_lock()?;
    let attrs = original.metadata()?;
    let opened = NoteIdentity::from_metadata(&attrs);
    if attrs.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if !identity.same_file(opened) {
        return Err(io::Error::other(
            "template was replaced on disk since opening",
        ));
    }
    let mut staged = PendingNote::stage(&dir, &root.join(TEMPLATES), text)?;
    copy_file_metadata(&original, &attrs, staged.file())?;
    staged.file().sync_all()?;
    let mut disk = Vec::new();
    original.read_to_end(&mut disk)?;
    if disk != previous.as_bytes() {
        return Err(io::Error::other("template changed on disk since opening"));
    }
    unchanged(&dir, name, opened)?;
    verify(root, path, opened)?;
    let file = staged.file().try_clone()?;
    staged.replace(name, opened)?;
    Ok(file)
}
