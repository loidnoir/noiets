use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

use percent_encoding::percent_decode_str;
use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, FileType, Mode, OFlags, RenameFlags, Stat},
    io::Errno,
};

use super::ImageSource;
use crate::native_fs::{DIRECTORY, visible};

const CACHE: &str = ".cache";
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

fn raster_extension(extension: &str) -> bool {
    matches!(
        extension,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "tiff" | "tif" | "bmp" | "heic" | "heif"
    )
}

fn invalid_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected a local raster image path",
    )
}

fn oversized() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "image exceeds 32 MiB")
}

fn open_root(path: &Path) -> io::Result<OwnedFd> {
    let path = path.strip_prefix("/").map_err(io::Error::other)?;
    let mut dir = fs::open("/", DIRECTORY, Mode::empty())?;
    for name in path {
        dir = fs::openat(&dir, name, DIRECTORY, Mode::empty())?;
    }
    Ok(dir)
}

#[derive(Debug)]
pub(super) struct Root {
    path: PathBuf,
    stat: Stat,
    _anchor: OwnedFd,
}

impl Root {
    pub(super) fn capture(path: &Path) -> io::Result<Self> {
        let anchor = open_root(path)?;
        Ok(Self {
            path: path.to_owned(),
            stat: fs::fstat(&anchor)?,
            _anchor: anchor,
        })
    }

    fn open(&self) -> io::Result<OwnedFd> {
        let dir = open_root(&self.path)?;
        if !same_file(&self.stat, &fs::fstat(&dir)?) {
            return Err(io::Error::other("vault root changed on disk"));
        }
        Ok(dir)
    }
}

impl PartialEq for Root {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && same_file(&self.stat, &other.stat)
    }
}

impl Eq for Root {}

fn same_file(left: &Stat, right: &Stat) -> bool {
    (left.st_dev, left.st_ino) == (right.st_dev, right.st_ino)
}

pub(super) fn store(root: &Root, bytes: &[u8], extension: &str) -> io::Result<PathBuf> {
    let extension = extension.to_ascii_lowercase();
    if !raster_extension(&extension) {
        return Err(invalid_path());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(oversized());
    }
    let root = root.open()?;
    match fs::mkdirat(&root, CACHE, Mode::from_raw_mode(0o700)) {
        Ok(()) | Err(Errno::EXIST) => (),
        Err(e) => return Err(e.into()),
    }
    let cache = fs::openat(&root, CACHE, DIRECTORY, Mode::empty())?;
    let stamp = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S");
    write_unique(&cache, &format!("pasted-{stamp}"), &extension, |file| {
        file.write_all(bytes)
    })
}

fn write_unique(
    cache: &OwnedFd,
    base: &str,
    ext: &str,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let mut staged = tempfile::Builder::new()
        .prefix(".noiets-paste-")
        .disable_cleanup(true)
        .make_in(".", |path| {
            let name = path.file_name().unwrap().to_owned();
            let fd = fs::openat(
                cache,
                &name,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )?;
            Ok((File::from(fd), name))
        })?;
    let (file, staged_name) = staged.as_file_mut();
    let result = (|| {
        write(file)?;
        file.sync_all()?;
        let names = std::iter::once(format!("{base}.{ext}"))
            .chain((2..=usize::MAX).map(|n| format!("{base}-{n}.{ext}")));
        for name in names {
            match fs::renameat_with(
                cache,
                &*staged_name,
                cache,
                name.as_str(),
                RenameFlags::NOREPLACE,
            ) {
                Ok(()) => return Ok(Path::new(CACHE).join(name)),
                Err(Errno::EXIST) => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    })();
    if result.is_err()
        && let Ok(opened) = fs::fstat(file)
        && let Ok(named) = fs::statat(cache, &*staged_name, AtFlags::SYMLINK_NOFOLLOW)
        && same_file(&opened, &named)
    {
        let _ = fs::unlinkat(cache, &*staged_name, AtFlags::empty());
    }
    result
}

pub(super) fn read(source: &ImageSource, destination: &str) -> io::Result<Vec<u8>> {
    let decoded = percent_decode_str(destination)
        .decode_utf8()
        .map_err(|_| invalid_path())?;
    let (first, last) = (
        decoded.split('/').next().unwrap(),
        decoded.rsplit('/').next().unwrap(),
    );
    if first.is_empty()
        || first.contains(':')
        || decoded.starts_with("~/")
        || decoded.contains('\\')
        || decoded.chars().any(char::is_control)
        || !visible(last.as_ref())
        || !Path::new(last)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| raster_extension(&ext.to_ascii_lowercase()))
    {
        return Err(invalid_path());
    }
    let path = Path::new(decoded.as_ref());
    let root = source.root.native.open()?;
    let vault_dir = Path::new("");
    if path.components().find(|part| *part != Component::CurDir)
        == Some(Component::Normal(CACHE.as_ref()))
    {
        return read_from(&root, vault_dir, path);
    }
    if !source.note_dir.as_os_str().is_empty() {
        match read_from(&root, &source.note_dir, path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            result => return result,
        }
    }
    match read_from(&root, vault_dir, path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && !decoded.contains('/') => {
            read_from(&root, Path::new("assets"), path)
        }
        result => result,
    }
}

fn read_from(root: &OwnedFd, base: &Path, path: &Path) -> io::Result<Vec<u8>> {
    let mut dirs = Vec::new();
    for part in base.components().chain(path.parent().unwrap().components()) {
        match part {
            Component::CurDir => (),
            Component::ParentDir if dirs.pop().is_some() => (),
            Component::Normal(name) if visible(name) || (dirs.is_empty() && name == CACHE) => {
                dirs.push(fs::openat(
                    dirs.last().unwrap_or(root),
                    name,
                    DIRECTORY,
                    Mode::empty(),
                )?);
            }
            _ => return Err(invalid_path()),
        }
    }
    let dir = dirs.last().unwrap_or(root);
    let name = path.file_name().unwrap();
    let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(invalid_path());
    }
    let file = File::from(fs::openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let attrs = file.metadata()?;
    if !attrs.is_file() {
        return Err(invalid_path());
    }
    if attrs.len() > MAX_IMAGE_BYTES as u64 {
        return Err(oversized());
    }
    let mut bytes = Vec::with_capacity(attrs.len() as usize);
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(oversized());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::{self, Write},
        os::unix::fs::symlink,
        path::Path,
    };

    use super::{open_root, write_unique};
    use tempfile::tempdir;

    #[test]
    fn paste_is_not_visible_until_complete_and_failed_staging_is_removed() -> io::Result<()> {
        let cache = tempdir()?;
        let dir = open_root(&cache.path().canonicalize()?)?;
        let base = "pasted-20260401-123456";
        let final_path = cache.path().join(format!("{base}.png"));

        let result = write_unique(&dir, base, "png", |file| {
            file.write_all(b"partial")?;
            assert!(!final_path.exists());
            Err(io::Error::other("simulated failed write"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_dir(cache.path())?.count(), 0);

        write_unique(&dir, base, "png", |file| {
            file.write_all(b"part")?;
            assert!(!final_path.exists());
            file.write_all(b" two")
        })?;
        assert_eq!(fs::read_dir(cache.path())?.count(), 1);
        assert_eq!(fs::read(final_path)?, b"part two");
        Ok(())
    }

    #[test]
    fn collisions_skip_existing_files_and_dangling_symlinks() -> io::Result<()> {
        let cache = tempdir()?;
        let base = "pasted-20260401-123456";
        fs::write(cache.path().join(format!("{base}.png")), b"first")?;
        symlink("missing.png", cache.path().join(format!("{base}-2.png")))?;
        let dir = open_root(&cache.path().canonicalize()?)?;
        let path = write_unique(&dir, base, "png", |file| file.write_all(b"third"))?;
        assert_eq!(path, Path::new(".cache/pasted-20260401-123456-3.png"));
        assert_eq!(
            fs::read(cache.path().join(format!("{base}.png")))?,
            b"first"
        );
        assert_eq!(
            fs::read(cache.path().join(path.file_name().unwrap()))?,
            b"third"
        );
        assert!(!cache.path().join("missing.png").exists());
        Ok(())
    }
}
