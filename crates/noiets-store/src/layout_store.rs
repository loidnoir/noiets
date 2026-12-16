use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Settings,
    file_io::{read_file, write_atomic},
    vault_store::path_bytes,
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedLayout {
    pub name: String,
    pub query: String,
}

#[derive(Debug)]
pub struct LayoutStore {
    path: PathBuf,
    vault_root: Option<PathBuf>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Layouts<T> {
    layouts: T,
}

impl LayoutStore {
    pub fn for_vault(root: &Path) -> io::Result<Self> {
        let settings = Settings::default_path().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "app settings directory unavailable",
            )
        })?;
        Self::for_vault_in(root, settings.parent().unwrap())
    }

    fn for_vault_in(root: &Path, settings_dir: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let directory = settings_dir.join("vaults").join(vault_key(&root));
        let mut store = Self::new(&directory);
        store.vault_root = Some(root);
        store.checked_path()?;
        Ok(store)
    }

    pub fn new(directory: &Path) -> Self {
        Self {
            path: directory.join("layouts.toml"),
            vault_root: None,
        }
    }

    pub fn load(&self) -> io::Result<Vec<SavedLayout>> {
        Self::read_layouts(&self.checked_path()?)
    }

    pub fn save(&self, layouts: &[SavedLayout]) -> io::Result<()> {
        self.save_if_unchanged(&self.load()?, layouts)
    }

    pub fn save_if_unchanged(
        &self,
        expected: &[SavedLayout],
        layouts: &[SavedLayout],
    ) -> io::Result<()> {
        let path = self.checked_path()?;
        fs::create_dir_all(path.parent().unwrap())?;
        let lock = crate::file_io::lock_file(&path.with_extension("lock"))?;
        lock.try_lock()?;
        if Self::read_layouts(&path)? != expected {
            return Err(io::Error::other(
                "Layouts changed elsewhere. Reopen the vault before saving.",
            ));
        }
        let text = toml_edit::ser::to_string(&Layouts { layouts }).map_err(io::Error::other)?;
        write_atomic(&path, text.as_bytes())
    }

    fn read_layouts(path: &Path) -> io::Result<Vec<SavedLayout>> {
        let Some(bytes) = read_file(path)? else {
            return Ok(Vec::new());
        };
        let text = std::str::from_utf8(&bytes)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let document: Layouts<Vec<SavedLayout>> = toml_edit::de::from_str(text)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        Ok(document.layouts)
    }

    fn checked_path(&self) -> io::Result<PathBuf> {
        let Some(root) = &self.vault_root else {
            return Ok(self.path.clone());
        };
        if self
            .path
            .components()
            .any(|part| part == Component::ParentDir)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        for ancestor in self.path.parent().unwrap().ancestors() {
            let directory = match ancestor.canonicalize() {
                Ok(directory) => directory,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err),
            };
            if is_in_vault(root, &directory)? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "layout settings must be outside the vault",
                ));
            }
            return Ok(directory.join(self.path.strip_prefix(ancestor).unwrap()));
        }
        Err(io::ErrorKind::NotFound.into())
    }
}

fn vault_key(root: &Path) -> String {
    const FNV_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const FNV_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let hash = path_bytes(root)
        .as_ref()
        .iter()
        .fold(FNV_OFFSET, |hash, &byte| {
            (hash ^ u128::from(byte)).wrapping_mul(FNV_PRIME)
        });
    format!("{hash:032x}")
}

fn is_in_vault(root: &Path, directory: &Path) -> io::Result<bool> {
    if directory.starts_with(root) {
        return Ok(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let root = root.metadata()?;
        for ancestor in directory.ancestors() {
            let ancestor = ancestor.metadata()?;
            if (root.dev(), root.ino()) == (ancestor.dev(), ancestor.ino()) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
