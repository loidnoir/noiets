use std::{fs, io, os::unix::fs::symlink, path::Path};

use crate::{Vault, metadata::NEW_NOTE_TEMPLATE};
use tempfile::tempdir;

#[test]
fn creates_unique_notes_and_folders_without_overwriting_or_saving_drafts() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let work = Path::new("Work");
    let original = work.join("Untitled.md");
    let dir = root.path().join(work);
    fs::create_dir(&dir)?;
    fs::write(root.path().join(&original), "original")?;
    fs::create_dir(dir.join("Untitled 2.md"))?;
    symlink("missing", dir.join("Untitled 3.md"))?;
    fs::write(dir.join("Untitled Folder"), "reserved")?;
    fs::create_dir(dir.join("Untitled Folder 2"))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(&original)?;
    vault.edit("draft")?;

    let folder = vault.create_untitled_folder(Some(work))?;
    assert_eq!(folder, work.join("Untitled Folder 3"));
    assert!(root.path().join(&folder).is_dir());
    assert!(vault.folders().binary_search(&folder).is_ok());
    assert_eq!(vault.current_path(), Some(original.as_path()));
    assert_eq!(vault.text(), Some("draft"));
    assert_eq!(
        vault.create_untitled_folder(None)?,
        Path::new("Untitled Folder")
    );

    let note = vault.create_untitled_note(Some(work))?;
    assert_eq!(note, work.join("Untitled 4.md"));
    assert_eq!(vault.current_path(), Some(note.as_path()));
    assert_eq!(vault.text(), Some(NEW_NOTE_TEMPLATE));
    assert!(!vault.is_dirty());
    assert_eq!(
        fs::read_to_string(root.path().join(&note))?,
        NEW_NOTE_TEMPLATE
    );
    assert!(vault.summary_index(&note).is_some());
    assert!(vault.notes()?.iter().any(|entry| entry.path == note));
    assert_eq!(fs::read_to_string(root.path().join(&original))?, "original");
    assert_eq!(vault.draft_text(&original), Some("draft"));
    assert_eq!(
        fs::read_link(dir.join("Untitled 3.md"))?,
        Path::new("missing")
    );

    fs::remove_file(root.path().join(&original))?;
    assert_eq!(
        vault.create_untitled_note(Some(work))?,
        work.join("Untitled 5.md")
    );
    assert_eq!(vault.draft_text(&original), Some("draft"));
    assert!(!root.path().join(&original).exists());
    assert_eq!(vault.create_untitled_note(None)?, Path::new("Untitled.md"));
    Ok(())
}

#[test]
fn refuses_unsafe_parents_and_single_file_mode() -> io::Result<()> {
    let state = tempdir()?;
    let root = state.path().join("Vault");
    let outside = state.path().join("Outside");
    let work = root.join("Work");
    fs::create_dir_all(work.join("Nested"))?;
    fs::create_dir_all(outside.join("Nested"))?;
    fs::create_dir(root.join(".hidden"))?;
    fs::write(root.join("Original.md"), "original")?;
    let mut vault = Vault::with_cache(&root, state.path().join("Cache"))?;
    fs::remove_dir_all(&work)?;
    symlink(&outside, &work)?;

    for path in [
        Path::new("../Outside"),
        &outside,
        Path::new("Work"),
        Path::new("Work/Nested"),
        Path::new(".hidden"),
        Path::new("Original.md"),
        Path::new("Missing"),
    ] {
        assert!(vault.create_untitled_note(Some(path)).is_err(), "{path:?}");
        assert!(
            vault.create_untitled_folder(Some(path)).is_err(),
            "{path:?}"
        );
    }
    assert_eq!(fs::read_dir(&root)?.count(), 3);
    assert_eq!(fs::read_dir(&outside)?.count(), 1);
    assert_eq!(fs::read_dir(outside.join("Nested"))?.count(), 0);

    let mut single = Vault::open_file(root.join("Original.md"))?;
    assert_eq!(
        single.create_untitled_note(None).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(
        single.create_untitled_folder(None).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(single.current_path(), Some(Path::new("Original.md")));
    assert_eq!(fs::read_dir(&root)?.count(), 3);

    fs::rename(&root, state.path().join("Moved"))?;
    symlink(&outside, &root)?;
    assert!(vault.create_untitled_note(None).is_err());
    assert!(vault.create_untitled_folder(None).is_err());
    assert_eq!(fs::read_dir(&outside)?.count(), 1);
    Ok(())
}
