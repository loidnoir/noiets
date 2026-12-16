use std::{ffi::OsString, fs, io, path::Path};

use noiets_store::VaultStore;
use tempfile::tempdir;

#[test]
fn last_notes_persist_per_vault_as_native_path_bytes() -> io::Result<()> {
    let first = tempdir()?;
    let second = tempdir()?;
    #[cfg(unix)]
    let (name, bytes) = {
        use std::os::unix::ffi::OsStringExt;
        let bytes = b"\xff.md";
        (OsString::from_vec(bytes.to_vec()), bytes.as_slice())
    };
    #[cfg(windows)]
    let (name, bytes) = {
        use std::os::windows::ffi::OsStringExt;
        let bytes = b"\0\xd8.\0m\0d\0";
        (
            OsString::from_wide(&[0xd800, b'.' as u16, b'm' as u16, b'd' as u16]),
            bytes.as_slice(),
        )
    };
    let first_note = Path::new(&name);
    let second_note = Path::new("nested/other.md");
    let first_store = VaultStore::new(first.path());
    let second_store = VaultStore::new(second.path());

    assert_eq!(first_store.last_note()?, None);
    first_store.set_last_note(Path::new("previous.md"))?;
    assert_eq!(second_store.last_note()?, None);
    second_store.set_last_note(second_note)?;
    #[cfg(unix)]
    let previous = fs::File::open(first.path().join("last-note"))?;
    first_store.set_last_note(first_note)?;

    #[cfg(unix)]
    assert_eq!(io::read_to_string(previous)?, "previous.md");
    assert_eq!(fs::read(first.path().join("last-note"))?, bytes);
    assert_eq!(fs::read_dir(first.path())?.count(), 1);
    assert_eq!(
        VaultStore::new(first.path()).last_note()?.as_deref(),
        Some(first_note)
    );
    assert_eq!(
        VaultStore::new(second.path()).last_note()?.as_deref(),
        Some(second_note)
    );
    Ok(())
}

#[test]
fn rejects_invalid_paths_on_write_and_read() -> io::Result<()> {
    let dir = tempdir()?;
    let store = VaultStore::new(dir.path());
    let valid = Path::new("note.md");
    store.set_last_note(valid)?;
    let absolute = dir.path().canonicalize()?.join(valid);
    for invalid in [
        Path::new(""),
        Path::new("."),
        Path::new("../other.md"),
        Path::new("nested/../other.md"),
        Path::new("nul\0.md"),
        &absolute,
    ] {
        assert_eq!(
            store.set_last_note(invalid).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(store.last_note()?.as_deref(), Some(valid));
    }
    #[cfg(windows)]
    for invalid in [r"\rooted.md", "C:drive-relative.md", r"nested\.. \other.md"] {
        assert_eq!(
            store.set_last_note(Path::new(invalid)).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    let path = dir.path().join("last-note");
    #[cfg(unix)]
    fs::write(&path, b"../other.md")?;
    #[cfg(windows)]
    fs::write(&path, b".\0.\0/\0o\0t\0h\0e\0r\0.\0m\0d\0")?;
    assert_eq!(
        store.last_note().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    #[cfg(windows)]
    {
        fs::write(&path, b"odd")?;
        assert_eq!(
            store.last_note().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    Ok(())
}

#[test]
fn does_not_create_missing_cache_directories_or_replace_nonregular_files() -> io::Result<()> {
    let dir = tempdir()?;
    let missing = dir.path().join("missing");
    let store = VaultStore::new(&missing);
    assert!(store.set_last_note(Path::new("note.md")).is_err());
    assert!(!missing.exists());

    let path = dir.path().join("last-note");
    fs::create_dir(&path)?;
    let store = VaultStore::new(dir.path());
    assert!(store.last_note().is_err());
    assert!(store.set_last_note(Path::new("note.md")).is_err());
    assert!(path.is_dir());
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_live_and_dangling_symlinks() -> io::Result<()> {
    let dir = tempdir()?;
    let cache = tempdir()?;
    let store = VaultStore::new(cache.path());
    let target = dir.path().join("target");
    let link = cache.path().join("last-note");
    let bytes = b"original.md";
    fs::write(&target, bytes)?;
    std::os::unix::fs::symlink(&target, &link)?;

    assert!(store.last_note().is_err());
    assert!(store.set_last_note(Path::new("replacement.md")).is_err());
    assert_eq!(fs::read(&target)?, bytes);
    assert_eq!(fs::read_link(&link)?, target);

    fs::remove_file(&target)?;
    assert!(store.last_note().is_err());
    assert!(store.set_last_note(Path::new("replacement.md")).is_err());
    assert!(!target.exists());
    assert_eq!(fs::read_link(&link)?, target);
    Ok(())
}
