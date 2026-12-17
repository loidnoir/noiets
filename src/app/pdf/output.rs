use rustix::fs::{self, AtFlags, FileType, Mode, OFlags, RenameFlags, Stat};
use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
};

pub(super) struct Output {
    pub(super) path: PathBuf,
    directory: File,
    previous: Option<Stat>,
}

impl Output {
    pub(super) fn choose(mut path: PathBuf) -> io::Result<Self> {
        let append = path.extension().is_none();
        if append {
            path.set_extension("pdf");
        } else if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            return Err(io::Error::other("Choose a file name ending in .pdf."));
        }
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let directory = File::open(parent)?;
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let previous = match fs::statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(meta) if FileType::from_raw_mode(meta.st_mode) != FileType::RegularFile => {
                return Err(io::Error::other(
                    "Choose a regular PDF file, not a folder or symbolic link.",
                ));
            }
            Ok(_) if append => {
                return Err(io::Error::other(
                    "A PDF with that name already exists. Select it explicitly to replace it.",
                ));
            }
            Ok(meta) => Some(meta),
            Err(rustix::io::Errno::NOENT) => None,
            Err(err) => return Err(err.into()),
        };
        Ok(Self {
            path,
            directory,
            previous,
        })
    }

    pub(super) fn replacing(&self) -> bool {
        self.previous.is_some()
    }

    pub(super) fn save(self, pdf: &[u8]) -> io::Result<()> {
        if !pdf.starts_with(b"%PDF-") || !pdf.trim_ascii_end().ends_with(b"%%EOF") {
            return Err(io::Error::other(
                "The print engine did not finish creating the PDF.",
            ));
        }
        let dir = &self.directory;
        let mut staged = tempfile::Builder::new()
            .prefix(".noiets-export-")
            .disable_cleanup(true)
            .make_in(".", |path| {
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
                Ok((File::from(file), name))
            })?;
        let (file, stage) = staged.as_file_mut();
        let created = fs::fstat(&*file)?;
        let result = file
            .write_all(pdf)
            .and_then(|()| file.sync_all())
            .and_then(|()| self.publish(stage, &created));
        if result.is_err()
            && fs::statat(dir, &*stage, AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|entry| same_file(&created, &entry))
        {
            let _ = fs::unlinkat(dir, &*stage, AtFlags::empty());
        }
        result
    }

    fn publish(&self, stage: &std::ffi::OsStr, created: &Stat) -> io::Result<()> {
        let dir = &self.directory;
        let name = self.path.file_name().unwrap();
        let changed =
            || io::Error::other("The destination changed during export. Choose the file again.");
        let entry = |name: &std::ffi::OsStr| fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW);
        if !same_file(&fs::fstat(dir)?, &fs::stat(self.path.parent().unwrap())?)
            || !same_file(created, &entry(stage)?)
        {
            return Err(changed());
        }
        let Some(previous) = &self.previous else {
            return Ok(fs::renameat_with(
                dir,
                stage,
                dir,
                name,
                RenameFlags::NOREPLACE,
            )?);
        };
        let current = entry(name)?;
        if !same_file(previous, &current)
            || previous.st_ctime != current.st_ctime
            || previous.st_ctime_nsec != current.st_ctime_nsec
            || previous.st_size != current.st_size
        {
            return Err(changed());
        }
        fs::renameat_with(dir, stage, dir, name, RenameFlags::EXCHANGE)?;
        let displaced = entry(stage)?;
        if !same_file(previous, &displaced)
            || previous.st_size != displaced.st_size
            || previous.st_mtime != displaced.st_mtime
            || previous.st_mtime_nsec != displaced.st_mtime_nsec
        {
            if same_file(created, &entry(name)?) {
                fs::renameat_with(dir, stage, dir, name, RenameFlags::EXCHANGE)?;
            }
            return Err(changed());
        }
        Ok(fs::unlinkat(dir, stage, AtFlags::empty())?)
    }
}

fn same_file(left: &Stat, right: &Stat) -> bool {
    (left.st_dev, left.st_ino) == (right.st_dev, right.st_ino)
}
