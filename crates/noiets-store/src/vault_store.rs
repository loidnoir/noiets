#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::{
    ffi::OsString,
    io,
    path::{Component, Path, PathBuf},
};

use crate::file_io::{read_file, write_atomic};

#[derive(Debug)]
pub struct VaultStore {
    path: PathBuf,
}

impl VaultStore {
    pub fn new(cache_dir: &Path) -> Self {
        Self {
            path: cache_dir.join("last-note"),
        }
    }

    pub fn last_note(&self) -> io::Result<Option<PathBuf>> {
        let Some(bytes) = read_file(&self.path)? else {
            return Ok(None);
        };
        let note = path_from_bytes(bytes)?;
        if !is_relative_note(&note) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected a vault-relative note path",
            ));
        }
        Ok(Some(note))
    }

    pub fn set_last_note(&self, note: &Path) -> io::Result<()> {
        if !is_relative_note(note) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a vault-relative note path",
            ));
        }
        write_atomic(&self.path, path_bytes(note).as_ref())
    }
}

fn is_relative_note(path: &Path) -> bool {
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return false;
    }
    let mut has_name = false;
    for part in path.components() {
        match part {
            #[cfg(windows)]
            Component::Normal(name) if name.as_encoded_bytes().trim_ascii_end() == b".." => {
                return false;
            }
            Component::Normal(_) => has_name = true,
            Component::CurDir => {}
            _ => return false,
        }
    }
    has_name
}

#[cfg(unix)]
pub(super) fn path_bytes(path: &Path) -> impl AsRef<[u8]> {
    path.as_os_str().as_bytes()
}

#[cfg(windows)]
pub(super) fn path_bytes(path: &Path) -> impl AsRef<[u8]> {
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>()
}

#[cfg(unix)]
fn path_from_bytes(bytes: Vec<u8>) -> io::Result<PathBuf> {
    Ok(OsString::from_vec(bytes).into())
}

#[cfg(windows)]
fn path_from_bytes(bytes: Vec<u8>) -> io::Result<PathBuf> {
    let (units, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid UTF-16 path encoding",
        ));
    }
    let units: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
    Ok(OsString::from_wide(&units).into())
}
