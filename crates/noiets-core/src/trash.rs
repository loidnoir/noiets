use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use crate::NoteSummary;

#[derive(Clone, Debug)]
pub struct TrashEntry {
    pub original: PathBuf,
    pub is_folder: bool,
    pub notes: Vec<NoteSummary>,
    pub preview_error: Option<String>,
    id: PathBuf,
    identity: TrashTarget,
}

#[derive(Clone, Debug)]
pub struct TrashTarget {
    vault: PathBuf,
    original: PathBuf,
    is_folder: bool,
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    stat: rustix::fs::Stat,
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    rename_baseline: Option<RenameBaseline>,
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
#[derive(Clone)]
struct RenameBaseline(std::sync::Arc<str>);

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
impl fmt::Debug for RenameBaseline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenameBaseline").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct PartialRelocation {
    attempted: PathBuf,
    reconciled: Option<PathBuf>,
    failure: io::Error,
}

impl PartialRelocation {
    pub fn attempted_path(&self) -> &Path {
        &self.attempted
    }

    pub fn reconciled_path(&self) -> Option<&Path> {
        self.reconciled.as_deref()
    }
}

impl fmt::Display for PartialRelocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not roll back relocation to {}: {}",
            self.attempted.display(),
            self.failure
        )
    }
}

impl std::error::Error for PartialRelocation {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.failure)
    }
}

#[derive(Clone, Copy)]
pub(super) struct NoteIdentity {
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    dev_ino: (u64, u64),
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    mtime: (i64, i64),
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    ctime: (i64, i64),
}

impl NoteIdentity {
    pub(super) fn from_metadata(_attrs: &fs::Metadata) -> Self {
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                dev_ino: (_attrs.dev(), _attrs.ino()),
                mtime: (_attrs.mtime(), _attrs.mtime_nsec()),
                ctime: (_attrs.ctime(), _attrs.ctime_nsec()),
            }
        }
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        Self {}
    }

    pub(super) fn same_file(self, _other: Self) -> bool {
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return self.dev_ino == _other.dev_ino;
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        true
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(super) fn matches_stat(self, stat: &rustix::fs::Stat) -> bool {
        self.dev_ino == (stat.st_dev as u64, stat.st_ino)
            && i128::from(self.mtime.0) == i128::from(stat.st_mtime)
            && i128::from(self.mtime.1) == i128::from(stat.st_mtime_nsec)
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(super) fn same_version(self, other: Self) -> bool {
        self.same_file(other) && self.mtime == other.mtime && self.ctime == other.ctime
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(super) fn matches_selection(self, stat: &rustix::fs::Stat) -> bool {
        self.matches_stat(stat)
            && i128::from(self.ctime.0) == i128::from(stat.st_ctime)
            && i128::from(self.ctime.1) == i128::from(stat.st_ctime_nsec)
    }
}

impl TrashTarget {
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(super) fn matches_note(&self, identity: NoteIdentity) -> bool {
        !self.is_folder && identity.matches_stat(&self.stat)
    }

    pub fn is_current(&self) -> bool {
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return target(&self.vault, &self.original)
            .is_ok_and(|now| native::same_item(&self.stat, &now.stat));
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        false
    }

    pub fn path(&self) -> &Path {
        &self.original
    }
    pub fn is_folder(&self) -> bool {
        self.is_folder
    }
}

impl TrashEntry {
    pub fn id(&self) -> &Path {
        &self.id
    }
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod native;
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
pub(super) use native::{
    active_rename_target, list, move_destination, move_item, move_visible, move_visible_to, read,
    rename_visible, reserves, restore, target,
};

#[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
mod unsupported {
    use super::*;
    use crate::Vault;

    fn unavailable() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "vault trash is unavailable on this platform",
        )
    }

    pub(crate) fn list(_: &Path) -> io::Result<Vec<TrashEntry>> {
        Err(unavailable())
    }

    pub(crate) fn target(_: &Path, _: &Path) -> io::Result<TrashTarget> {
        Err(unavailable())
    }

    pub(crate) fn move_item(_: &mut Vault, _: &TrashTarget, _: bool) -> io::Result<()> {
        Err(unavailable())
    }

    pub(crate) fn rename_visible(_: &mut Vault, _: &TrashTarget, _: &str) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn move_visible(_: &mut Vault, _: &TrashTarget, _: &Path) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn move_destination(_: &Vault, _: &Path) -> io::Result<TrashTarget> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn move_visible_to(
        _: &mut Vault,
        _: &TrashTarget,
        _: &TrashTarget,
    ) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn read(_: &Path, _: &TrashEntry, _: &Path) -> io::Result<String> {
        Err(unavailable())
    }

    pub(crate) fn restore(_: &mut Vault, _: &TrashEntry) -> io::Result<PathBuf> {
        Err(unavailable())
    }
}

#[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
pub(super) use unsupported::{
    list, move_destination, move_item, move_visible, move_visible_to, read, rename_visible,
    restore, target,
};
