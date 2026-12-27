use std::{
    io,
    path::{Path, PathBuf},
};

use crate::Vault;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod native;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ImageRoot {
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    native: std::sync::Arc<native::Root>,
}

impl ImageRoot {
    pub(crate) fn capture(path: &Path) -> io::Result<Self> {
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        let _ = path;
        Ok(Self {
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            native: std::sync::Arc::new(native::Root::capture(path)?),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImageSource {
    root: ImageRoot,
    note_dir: PathBuf,
}

impl Vault {
    pub fn store_image(&self, bytes: &[u8], extension: &str) -> io::Result<PathBuf> {
        self.current_path()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no note open"))?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return native::store(&self.image_root.native, bytes, extension);
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        {
            let _ = (bytes, extension);
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    pub fn image_source(&self) -> Option<ImageSource> {
        let note = self.current_path()?;
        Some(ImageSource {
            root: self.image_root.clone(),
            note_dir: if crate::is_template(note) {
                PathBuf::new()
            } else {
                note.parent()?.to_owned()
            },
        })
    }
}

impl ImageSource {
    pub fn read(&self, destination: &str) -> io::Result<Vec<u8>> {
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return native::read(self, destination);
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        {
            let _ = destination;
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}
