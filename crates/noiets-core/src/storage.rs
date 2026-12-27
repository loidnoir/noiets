use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

use tempfile::NamedTempFile;

use crate::NoteIdentity;

pub(super) fn markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

pub(crate) fn note_path(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    if !markdown(relative)
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(s) if !s.as_encoded_bytes().starts_with(b".")))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a visible vault-relative Markdown path",
        ));
    }
    let path = root.join(relative);
    let parent = path.parent().unwrap();
    if parent.canonicalize()? != parent {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "symlinked note directory",
        ));
    }
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() || path.canonicalize()? != path => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular note file",
        )),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(path),
    }
}

pub(super) fn copy_file_metadata(
    original: &fs::File,
    attrs: &fs::Metadata,
    replacement: &fs::File,
) -> io::Result<()> {
    #[cfg(not(unix))]
    let _ = original;
    #[cfg(unix)]
    {
        use xattr::FileExt;
        match original.list_xattr() {
            Ok(names) => {
                for name in names {
                    if let Some(value) = original.get_xattr(&name)? {
                        replacement.set_xattr(&name, &value)?;
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Unsupported => (),
            Err(e) => return Err(e),
        }
    }
    replacement.set_permissions(attrs.permissions())?;
    #[cfg(target_vendor = "apple")]
    if let Ok(created) = attrs.created() {
        use std::os::darwin::fs::FileTimesExt;
        replacement.set_times(fs::FileTimes::new().set_created(created))?;
    }
    Ok(())
}

pub(crate) fn write_note(
    path: &Path,
    text: &str,
    previous: Option<(&str, NoteIdentity)>,
) -> io::Result<fs::File> {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(text.as_bytes())?;
    if let Some((previous, identity)) = previous {
        let unchanged = |attrs: &fs::Metadata| {
            attrs.is_file() && identity.same_file(NoteIdentity::from_metadata(attrs))
        };
        let attrs = fs::symlink_metadata(path)?;
        if !attrs.is_file() || attrs.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "note is not writable",
            ));
        }
        let mut original = fs::OpenOptions::new().read(true).write(true).open(path)?;
        original.try_lock()?;
        if !unchanged(&original.metadata()?) {
            return Err(io::Error::other("note was replaced on disk since opening"));
        }
        copy_file_metadata(&original, &attrs, temp.as_file())?;
        temp.as_file().sync_all()?;
        let mut disk = Vec::new();
        original.read_to_end(&mut disk)?;
        if disk != previous.as_bytes() || !unchanged(&fs::symlink_metadata(path)?) {
            return Err(io::Error::other("note changed on disk since opening"));
        }
        Ok(temp.persist(path)?)
    } else {
        temp.as_file().sync_all()?;
        Ok(temp.persist_noclobber(path)?)
    }
}
