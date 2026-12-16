use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::OsStrExt,
    path::Path,
};

use rustix::{
    fd::OwnedFd,
    fs::{self, Dir, Mode, OFlags},
};

pub(crate) const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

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
