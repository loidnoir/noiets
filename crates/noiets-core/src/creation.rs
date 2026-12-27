use std::{
    io,
    path::{Path, PathBuf},
};

use crate::Vault;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod native;
#[cfg(all(test, any(target_vendor = "apple", target_os = "linux")))]
mod tests;

impl Vault {
    pub fn create_untitled_note(&mut self, parent: Option<&Path>) -> io::Result<PathBuf> {
        self.require_creation()?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return native::note(self, parent.unwrap_or(Path::new("")));
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        {
            let _ = parent;
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    pub fn create_template(&mut self) -> io::Result<PathBuf> {
        self.require_creation()?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return native::template(self);
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn create_note_from_template(
        &mut self,
        parent: Option<&Path>,
        template: &Path,
    ) -> io::Result<PathBuf> {
        self.require_creation()?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return native::from_template(self, parent.unwrap_or(Path::new("")), template);
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        {
            let _ = (parent, template);
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    pub fn create_untitled_folder(&mut self, parent: Option<&Path>) -> io::Result<PathBuf> {
        self.require_creation()?;
        #[cfg(any(target_vendor = "apple", target_os = "linux"))]
        return native::folder(self, parent.unwrap_or(Path::new("")));
        #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
        {
            let _ = parent;
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    fn require_creation(&self) -> io::Result<()> {
        if self.is_single_file() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "creation is unavailable in single-file mode",
            ));
        }
        Ok(())
    }
}
