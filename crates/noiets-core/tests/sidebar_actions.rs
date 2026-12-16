#![cfg(any(target_vendor = "apple", target_os = "linux"))]

use std::{
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::Duration,
};

use noiets_core::Vault;
use tempfile::tempdir;

#[test]
fn listed_trash_target_rejects_unlisted_and_replaced_notes() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = Path::new("Note.md");
    let file = root.path().join(path);
    fs::write(&file, "original")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let target = vault.listed_trash_target(path)?;
    assert_eq!(target.path(), path);

    let replacement = tempfile::NamedTempFile::new_in(root.path())?;
    fs::write(replacement.path(), "original")?;
    replacement
        .as_file()
        .set_times(fs::FileTimes::new().set_modified(file.metadata()?.modified()?))?;
    replacement.persist(&file)?;
    assert!(vault.trash_target(path).is_ok());
    assert!(vault.listed_trash_target(path).is_err());
    assert!(vault.move_confirmed_to_trash(&target, false).is_err());
    assert_eq!(fs::read_to_string(&file)?, "original");

    let unlisted = Path::new("New.md");
    fs::write(root.path().join(unlisted), "new")?;
    assert!(vault.trash_target(unlisted).is_ok());
    assert!(vault.listed_trash_target(unlisted).is_err());

    vault.rescan()?;
    assert!(vault.listed_trash_target(path).is_ok());
    Ok(())
}

#[test]
fn listed_trash_target_rejects_an_in_place_mtime_change() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = Path::new("Note.md");
    let file = root.path().join(path);
    fs::write(&file, "original")?;
    let vault = Vault::with_cache(root.path(), cache.path())?;
    let file = fs::File::options().write(true).open(file)?;
    file.set_times(
        fs::FileTimes::new().set_modified(file.metadata()?.modified()? + Duration::from_secs(1)),
    )?;
    assert!(vault.listed_trash_target(path).is_err());
    assert!(vault.listed_rename_target(path).is_err());
    Ok(())
}

#[test]
fn listed_trash_target_accepts_explicit_saves() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = Path::new("Note.md");
    fs::write(root.path().join(path), "original")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(path)?;
    vault.edit("saved here")?;
    vault.save_changes()?;

    let target = vault.listed_trash_target(path)?;
    vault.move_confirmed_to_trash(&target, false)?;
    let entry = vault.trash_entries()?.remove(0);
    assert_eq!(vault.read_trashed(&entry, path)?, "saved here");
    Ok(())
}

#[test]
fn active_untitled_rename_survives_timestamp_churn_before_and_after_selection() -> io::Result<()> {
    for dirty in [false, true] {
        let root = tempdir()?;
        let cache = tempdir()?;
        let parent = Path::new("Work/Nested");
        fs::create_dir_all(root.path().join(parent))?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        let note = vault.create_untitled_note(Some(parent))?;
        assert_eq!(note, parent.join("Untitled.md"));
        let saved = if dirty {
            vault.open_note(&note)?.to_owned()
        } else {
            assert_eq!(vault.current_path(), Some(note.as_path()));
            vault.text().unwrap().to_owned()
        };
        vault.edit("New draft")?;
        if !dirty {
            assert!(vault.history()?.undo());
        }
        let strict_target = vault.listed_trash_target(&note)?;
        let file = fs::File::options()
            .write(true)
            .open(root.path().join(&note))?;
        let tick = Duration::from_secs(2);
        let before_selection = file.metadata()?.modified()? + tick;
        file.set_modified(before_selection)?;
        assert!(vault.listed_trash_target(&note).is_err());
        assert!(vault.move_item(&strict_target, Path::new("")).is_err());
        let target = vault.listed_rename_target(&note)?;
        assert_eq!(
            vault.move_item(&target, Path::new("")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            vault
                .move_confirmed_to_trash(&target, true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        let modified = before_selection + tick;
        file.set_modified(modified)?;

        let renamed = vault.rename_item(&target, "Renamed")?;
        assert_eq!(renamed, parent.join("Renamed.md"));
        assert!(!root.path().join(&note).exists());
        assert_eq!(fs::read(root.path().join(&renamed))?, saved.as_bytes());
        assert_eq!(
            fs::metadata(root.path().join(&renamed))?.modified()?,
            modified
        );
        assert_eq!(vault.current_path(), Some(renamed.as_path()));
        assert_eq!(vault.is_dirty(), dirty);
        assert_eq!(vault.dirty_notes().count(), usize::from(dirty));
        if dirty {
            assert_eq!(vault.text(), Some("New draft"));
            assert!(vault.history()?.undo());
            assert_eq!(vault.text(), Some(saved.as_str()));
        }
        assert!(vault.history()?.redo());
        assert_eq!(vault.text(), Some("New draft"));
        assert_eq!(
            Vault::with_cache(root.path(), cache.path())?.current_path(),
            Some(renamed.as_path())
        );
        let target = vault.listed_trash_target(&renamed)?;
        assert_eq!(
            vault.move_item(&target, Path::new(""))?,
            Path::new("Renamed.md")
        );
        vault.save_changes()?;
        assert_eq!(fs::read(root.path().join("Renamed.md"))?, b"New draft");
    }
    Ok(())
}

#[test]
fn active_rename_rejects_conflicts_and_does_not_retarget_a_stale_selection() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Note.md");
    let file = root.path().join(note);
    fs::write(&file, "original")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(note)?;
    let original_mtime = file.metadata()?.modified()?;
    fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(original_mtime + Duration::from_secs(2))?;
    let selected = vault.listed_rename_target(note)?;
    vault.edit("draft")?;
    fs::write(&file, "external")?;
    fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(original_mtime)?;
    let selected_after_edit = vault.listed_trash_target(note)?;
    assert!(vault.listed_rename_target(note).is_err());
    assert!(vault.rename_item(&selected, "Wrong").is_err());
    assert!(vault.rename_item(&selected_after_edit, "Wrong").is_err());
    assert_eq!(vault.current_path(), Some(note));
    assert_eq!(vault.text(), Some("draft"));
    assert_eq!(fs::read(&file)?, b"external");
    assert!(!root.path().join("Wrong.md").exists());

    vault.discard_changes()?;
    assert_eq!(vault.text(), Some("external"));
    assert!(vault.rename_item(&selected, "Wrong").is_err());
    let selected = vault.listed_rename_target(note)?;
    let original = root.path().join("Moved.md");
    fs::rename(&file, &original)?;
    fs::write(&file, "external")?;
    assert!(vault.listed_rename_target(note).is_err());
    assert!(vault.rename_item(&selected, "Wrong").is_err());
    fs::remove_file(&file)?;
    symlink(&original, &file)?;
    assert!(vault.listed_rename_target(note).is_err());
    assert!(vault.rename_item(&selected, "Wrong").is_err());
    assert!(file.is_symlink());
    assert_eq!(fs::read(original)?, b"external");
    assert!(!root.path().join("Wrong.md").exists());
    Ok(())
}

#[test]
fn rename_then_move_preserves_drafts_histories_and_the_last_note() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let a = Path::new("Work/Nested/A.MARKDOWN");
    let b = Path::new("Work/B.md");
    fs::create_dir_all(root.path().join("Work/Nested"))?;
    fs::create_dir(root.path().join("Destination"))?;
    fs::write(
        root.path().join(a),
        "---\r\ntags: [saved]\r\n---\r\nOriginal\r\n",
    )?;
    fs::write(root.path().join(b), "B on disk")?;
    fs::write(root.path().join("Keep.md"), "unchanged")?;
    let saved = fs::read(root.path().join(a))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("Keep.md")?;
    vault.edit("unrelated draft")?;
    vault.open_note(b)?;
    vault.edit("clean history")?;
    assert!(vault.history()?.undo());
    vault.open_note(a)?;
    vault.edit("active draft")?;
    let selection = vault.history()?.selection();

    let target = vault.listed_trash_target(a)?;
    let renamed = vault.rename_item(&target, "  Better  ")?;
    assert_eq!(renamed, Path::new("Work/Nested/Better.MARKDOWN"));
    assert_eq!(vault.current_path(), Some(renamed.as_path()));
    let folder = vault.trash_target(Path::new("Work"))?;
    assert_eq!(
        vault.move_item(&folder, Path::new("Destination"))?,
        Path::new("Destination/Work")
    );
    let active = Path::new("Destination/Work/Nested/Better.MARKDOWN");
    let moved_b = Path::new("Destination/Work/B.md");
    assert_eq!(vault.current_path(), Some(active));
    assert_eq!(vault.history()?.selection(), selection);
    assert!(vault.history()?.undo());
    assert!(vault.history()?.redo());
    assert_eq!(vault.text(), Some("active draft"));
    assert_eq!(fs::read(root.path().join(active))?, saved);
    assert_eq!(vault.notes_with_tag("saved")?[0].path, active);
    assert!(vault.summary_index(a).is_none());
    assert!(vault.summary_index(&renamed).is_none());
    assert!(
        vault
            .folders()
            .contains(&PathBuf::from("Destination/Work/Nested"))
    );
    assert_eq!(
        vault.draft_text(Path::new("Keep.md")),
        Some("unrelated draft")
    );
    assert_eq!(vault.draft_text(moved_b), Some("B on disk"));
    assert!(vault.draft_text(b).is_none());

    let reopened = Vault::with_cache(root.path(), cache.path())?;
    assert_eq!(reopened.current_path(), Some(active));
    assert_eq!(reopened.text().unwrap().as_bytes(), saved);
    drop(reopened);
    vault.open_note(moved_b)?;
    assert!(vault.history()?.redo());
    assert_eq!(vault.text(), Some("clean history"));
    let target = vault.listed_trash_target(moved_b)?;
    assert_eq!(vault.move_item(&target, Path::new(""))?, Path::new("B.md"));
    assert_eq!(vault.text(), Some("clean history"));
    assert_eq!(fs::read(root.path().join("B.md"))?, b"B on disk");
    vault.save_changes()?;
    let target = vault.listed_trash_target(Path::new("B.md"))?;
    assert_eq!(vault.rename_item(&target, "Saved")?, Path::new("Saved.md"));
    assert!(vault.history()?.undo());
    assert_eq!(vault.text(), Some("B on disk"));
    assert_eq!(fs::read(root.path().join("Saved.md"))?, b"clean history");
    assert!(!root.path().join(b).exists());
    assert!(!root.path().join(moved_b).exists());
    Ok(())
}

#[test]
fn rename_refuses_collisions_and_move_skips_occupied_and_draft_names() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Note.MD");
    let reserved = Path::new("To/Note 2.MD");
    fs::create_dir(root.path().join("To"))?;
    fs::create_dir(root.path().join("From"))?;
    fs::write(root.path().join(note), "source")?;
    fs::write(root.path().join("From/Note.MD"), "second source")?;
    fs::write(root.path().join("Collision.MD"), "keep")?;
    fs::write(root.path().join(reserved), "old")?;
    symlink("missing", root.path().join("To/Note.MD"))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(reserved)?;
    vault.edit("redo here")?;
    assert!(vault.history()?.undo());
    vault.open_note(note)?;
    fs::remove_file(root.path().join(reserved))?;
    let target = vault.listed_trash_target(note)?;
    let second = vault.listed_trash_target(Path::new("From/Note.MD"))?;
    assert_eq!(
        vault.rename_item(&target, "Collision").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(vault.rename_item(&target, "Note")?, note);
    assert_eq!(vault.move_item(&target, Path::new(""))?, note);
    assert_eq!(
        vault.move_item(&target, Path::new("To"))?,
        Path::new("To/Note 3.MD")
    );
    assert_eq!(
        vault.move_item(&second, Path::new("To"))?,
        Path::new("To/Note 4.MD")
    );
    assert_eq!(
        fs::read(root.path().join("To/Note 4.MD"))?,
        b"second source"
    );
    assert_eq!(fs::read(root.path().join("Collision.MD"))?, b"keep");
    assert!(root.path().join("To/Note.MD").is_symlink());
    assert_eq!(fs::read(root.path().join("To/Note 3.MD"))?, b"source");
    assert_eq!(vault.draft_text(reserved), Some("old"));
    Ok(())
}

#[test]
fn move_picker_snapshot_survives_batch_moves_but_rejects_a_replaced_folder() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    fs::create_dir(root.path().join("To"))?;
    for file in ["A.md", "B.md", "C.md"] {
        fs::write(root.path().join(file), file)?;
    }
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    fs::create_dir(root.path().join("Unlisted"))?;
    for path in ["", "A.md", "Unlisted", "../To"] {
        assert!(vault.move_destination(Path::new(path)).is_err());
    }
    let folder = vault.move_destination(Path::new("To"))?;
    let a = vault.listed_trash_target(Path::new("A.md"))?;
    let b = vault.listed_trash_target(Path::new("B.md"))?;
    let c = vault.listed_trash_target(Path::new("C.md"))?;
    assert_eq!(vault.move_item_to(&a, &folder)?, Path::new("To/A.md"));
    assert_eq!(vault.move_item_to(&b, &folder)?, Path::new("To/B.md"));
    fs::rename(root.path().join("To"), root.path().join("Original"))?;
    fs::create_dir(root.path().join("To"))?;
    vault.rescan()?;
    assert!(vault.move_item_to(&c, &folder).is_err());
    assert!(vault.move_item_to(&c, &a).is_err());
    assert!(root.path().join("C.md").exists());
    assert_eq!(fs::read_dir(root.path().join("To"))?.count(), 0);
    assert_eq!(fs::read_dir(root.path().join("Original"))?.count(), 2);
    Ok(())
}

#[test]
fn saving_a_relocated_draft_does_not_overwrite_a_same_text_replacement() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Folder/A.md");
    fs::create_dir(root.path().join("Folder"))?;
    fs::write(root.path().join(note), "original")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(note)?;
    vault.edit("draft")?;
    let folder = vault.trash_target(Path::new("Folder"))?;
    vault.rename_item(&folder, "Renamed")?;
    let moved = Path::new("Renamed/A.md");
    fs::rename(root.path().join(moved), root.path().join("Original.md"))?;
    fs::write(root.path().join(moved), "original")?;
    assert!(vault.save_changes().is_err());
    assert_eq!(vault.current_path(), Some(moved));
    assert_eq!(vault.text(), Some("draft"));
    assert_eq!(fs::read(root.path().join(moved))?, b"original");
    Ok(())
}

#[test]
fn relocation_rejects_unsafe_and_stale_paths() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("A.md");
    fs::create_dir_all(root.path().join("Folder/Nested"))?;
    fs::create_dir(root.path().join(".Hidden"))?;
    fs::write(root.path().join(note), "original")?;
    symlink("Folder", root.path().join("Link"))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let target = vault.listed_trash_target(note)?;
    let folder = vault.trash_target(Path::new("Folder"))?;
    assert!(vault.trash_target(Path::new("")).is_err());
    for name in [
        "",
        "   ",
        ".",
        "..",
        ".Hidden",
        "bad/name",
        "bad\\name",
        "bad\0name",
    ] {
        assert!(vault.rename_item(&target, name).is_err(), "{name:?}");
    }
    for path in [".", "..", "Folder/..", ".Hidden", "Link", "/", "A.md"] {
        assert!(
            vault.move_item(&target, Path::new(path)).is_err(),
            "{path:?}"
        );
    }
    for path in ["Folder", "Folder/Nested"] {
        assert!(vault.move_item(&folder, Path::new(path)).is_err());
    }
    fs::create_dir(root.path().join("Unlisted"))?;
    assert!(vault.move_item(&target, Path::new("Unlisted")).is_err());
    fs::rename(root.path().join("Folder"), root.path().join("Renamed"))?;
    symlink("Renamed", root.path().join("Folder"))?;
    assert!(vault.move_item(&target, Path::new("Folder")).is_err());
    fs::remove_file(root.path().join("Folder"))?;
    fs::rename(root.path().join("Renamed"), root.path().join("Folder"))?;
    let mut single = Vault::open_file(root.path().join(note))?;
    assert!(single.rename_item(&target, "New").is_err());
    assert!(single.move_item(&target, Path::new("")).is_err());
    let file = fs::File::options()
        .write(true)
        .open(root.path().join(note))?;
    file.set_times(
        fs::FileTimes::new().set_modified(file.metadata()?.modified()? + Duration::from_secs(2)),
    )?;
    assert!(vault.rename_item(&target, "New").is_err());
    let target = vault.trash_target(note)?;
    fs::rename(root.path().join(note), root.path().join("Other.md"))?;
    symlink("Other.md", root.path().join(note))?;
    assert!(vault.move_item(&target, Path::new("Folder")).is_err());
    assert!(root.path().join(note).is_symlink());
    assert_eq!(fs::read(root.path().join("Other.md"))?, b"original");
    Ok(())
}

#[test]
fn replacing_a_drafted_descendant_cannot_retarget_its_history() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Folder/A.md");
    fs::create_dir(root.path().join("Folder"))?;
    fs::write(root.path().join(note), "same bytes")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(note)?;
    vault.edit("unsaved")?;
    fs::rename(root.path().join(note), root.path().join("Original.md"))?;
    fs::write(root.path().join(note), "same bytes")?;
    vault.rescan()?;
    let folder = vault.trash_target(Path::new("Folder"))?;
    assert!(vault.rename_item(&folder, "Renamed").is_err());
    assert_eq!(vault.current_path(), Some(note));
    assert_eq!(vault.text(), Some("unsaved"));
    assert!(!root.path().join("Renamed").exists());
    assert_eq!(fs::read(root.path().join(note))?, b"same bytes");
    Ok(())
}

#[test]
fn stale_last_note_does_not_start_pointing_at_an_unrelated_note() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("A.md");
    fs::write(root.path().join(note), "last note")?;
    fs::write(root.path().join("B.md"), "unrelated")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(note)?;
    vault.move_to_trash(note, false)?;
    assert!(vault.current_path().is_none());
    let target = vault.listed_trash_target(Path::new("B.md"))?;
    assert_eq!(
        vault.rename_item(&target, "A").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(root.path().join("B.md"))?, b"unrelated");
    let reopened = Vault::with_cache(root.path(), cache.path())?;
    assert!(reopened.current_path().is_none());
    Ok(())
}

#[test]
fn refresh_failure_rolls_back_relocation_without_changing_drafts_or_last_note() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Folder/Nested/A.md");
    fs::create_dir_all(root.path().join("Folder/Nested"))?;
    fs::write(root.path().join(note), "original")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let cache_dir = fs::read_dir(cache.path().join("noiets-core-v1"))?
        .next()
        .unwrap()?
        .path();
    let db =
        rusqlite::Connection::open(cache_dir.join("index.sqlite")).map_err(io::Error::other)?;
    db.execute_batch(
        "CREATE TRIGGER reject_delete BEFORE DELETE ON notes BEGIN SELECT RAISE(ABORT, 'test refresh failure'); END;",
    ).map_err(io::Error::other)?;
    vault.open_note(note)?;
    vault.edit("draft")?;
    let folder = vault.trash_target(Path::new("Folder"))?;
    assert!(vault.rename_item(&folder, "Renamed").is_err());
    assert_eq!(vault.current_path(), Some(note));
    assert_eq!(vault.text(), Some("draft"));
    assert_eq!(fs::read(root.path().join(note))?, b"original");
    assert!(!root.path().join("Renamed").exists());
    assert_eq!(vault.notes()?[0].path, note);
    assert_eq!(
        fs::read(cache_dir.join("last-note"))?,
        note.as_os_str().as_encoded_bytes()
    );
    db.execute_batch("DROP TRIGGER reject_delete;")
        .map_err(io::Error::other)?;
    let folder = vault.trash_target(Path::new("Folder"))?;
    assert_eq!(vault.rename_item(&folder, "Renamed")?, Path::new("Renamed"));
    assert_eq!(vault.current_path(), Some(Path::new("Renamed/Nested/A.md")));
    assert_eq!(vault.text(), Some("draft"));
    Ok(())
}

#[test]
fn creation_rejects_stale_parent_spelling() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let before = Path::new("Work/Nested");
    let after = Path::new("work/Nested");
    fs::create_dir_all(root.path().join(before))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    fs::rename(root.path().join("Work"), root.path().join("work"))?;

    assert!(vault.create_untitled_note(Some(before)).is_err());
    assert!(vault.create_untitled_folder(Some(before)).is_err());
    assert_eq!(fs::read_dir(root.path().join(after))?.count(), 0);
    assert_eq!(
        vault.create_untitled_note(Some(after))?,
        after.join("Untitled.md")
    );
    assert_eq!(
        vault.create_untitled_folder(Some(after))?,
        after.join("Untitled Folder")
    );
    Ok(())
}
