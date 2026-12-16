#![cfg(any(target_vendor = "apple", target_os = "linux"))]

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use noiets_core::{TrashEntry, Vault};
use tempfile::tempdir;

#[test]
fn folder_round_trip_survives_cache_reset_and_preserves_bytes() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = Path::new("Work/Folder");
    let note = path.join("Nested/A.md");
    let text = "---\r\ntags: [saved]\r\n---\r\nOriginal\r\n";
    fs::create_dir_all(root.path().join(path).join("Empty"))?;
    fs::create_dir_all(root.path().join(path).join("Nested"))?;
    fs::write(root.path().join(&note), text)?;
    fs::write(root.path().join(path).join("asset.bin"), [0, 255])?;
    fs::write(root.path().join(path).join(".Hidden.md"), "hidden")?;
    fs::write(root.path().join("Keep.md"), "keep")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note(&note)?;
    vault.move_to_trash(path, false)?;
    assert!(vault.current_path().is_none());
    assert!(vault.draft_text(&note).is_none());
    assert_eq!(vault.folders(), [PathBuf::from("Work")]);
    assert!(vault.notes_with_tag("saved")?.is_empty());
    let id = vault.trash_entries()?[0].id().to_owned();
    assert!(id.is_relative());
    drop(vault);
    cache.close()?;
    fs::remove_dir(root.path().join("Work"))?;

    let cache = tempdir()?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let entries: Vec<TrashEntry> = vault.trash_entries()?;
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.id(), id);
    assert_eq!(entry.original, path);
    assert!(entry.is_folder);
    assert_eq!(entry.notes.len(), 1);
    assert_eq!(entry.notes[0].note.path, note);
    assert_eq!(vault.read_trashed(entry, &note)?, text);
    assert_eq!(vault.restore_from_trash(entry)?, path);
    assert!(vault.trash_entries()?.is_empty());
    assert_eq!(vault.notes_with_tag("saved")?[0].path, note);
    assert!(root.path().join(path).join("Empty").is_dir());
    assert_eq!(fs::read(root.path().join(&note))?, text.as_bytes());
    assert_eq!(
        fs::read(root.path().join(path).join("asset.bin"))?,
        [0, 255]
    );
    assert_eq!(
        fs::read(root.path().join(path).join(".Hidden.md"))?,
        b"hidden"
    );
    Ok(())
}

#[test]
fn a_native_markdown_name_and_non_utf8_contents_survive_a_round_trip() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    #[cfg(target_os = "linux")]
    let name = {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(b"Native-\xff.MARKDOWN")
    };
    #[cfg(target_vendor = "apple")]
    let name = std::ffi::OsStr::new("Ébauche 夏.MARKDOWN");
    let bytes = b"Valid prefix\r\n\xff\xfe";
    fs::write(root.path().join(name), bytes)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let original = vault.summaries()[0].note.path.clone();
    vault.move_to_trash(&original, false)?;
    let entry = vault.trash_entries()?.remove(0);
    assert_eq!(entry.original, original);
    assert_eq!(entry.notes[0].note.path, original);
    assert_eq!(
        vault.read_trashed(&entry, &original).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(vault.restore_from_trash(&entry)?, original);
    assert_eq!(fs::read(root.path().join(original))?, bytes);
    Ok(())
}

#[test]
fn folder_move_saves_only_affected_drafts_and_rejects_disk_conflicts() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let folder = Path::new("Folder");
    let a = Path::new("Folder/A.md");
    let z = Path::new("Folder/Z.md");
    let keep = Path::new("Keep.md");
    fs::create_dir(root.path().join(folder))?;
    for note in [a, z, keep] {
        fs::write(root.path().join(note), "original")?;
    }
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    for note in [a, z, keep] {
        vault.open_note(note)?;
        vault.edit("draft")?;
    }
    assert!(vault.move_to_trash(folder, false).is_err());
    assert!(!root.path().join(".trash").exists());
    fs::write(root.path().join(z), "external")?;
    assert!(vault.move_to_trash(folder, true).is_err());
    assert_eq!(fs::read_to_string(root.path().join(a))?, "original");
    assert_eq!(fs::read_to_string(root.path().join(z))?, "external");
    assert_eq!(vault.dirty_notes().count(), 3);

    fs::write(root.path().join(z), "original")?;
    vault.move_to_trash(folder, true)?;
    assert_eq!(vault.current_path(), Some(keep));
    assert_eq!(vault.text(), Some("draft"));
    assert_eq!(vault.dirty_notes().collect::<Vec<_>>(), [keep]);
    assert_eq!(fs::read_to_string(root.path().join(keep))?, "original");
    assert!(vault.draft_text(a).is_none());
    let entry = &vault.trash_entries()?[0];
    assert_eq!(vault.read_trashed(entry, a)?, "draft");
    assert_eq!(vault.read_trashed(entry, z)?, "draft");
    assert!(vault.read_trashed(entry, keep).is_err());
    Ok(())
}

#[test]
fn restore_avoids_existing_files_and_missing_dirty_draft_paths() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Note.MD");
    let reserved = Path::new("Note (restored).MD");
    fs::write(root.path().join(note), "trashed")?;
    fs::write(root.path().join(reserved), "saved")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.move_to_trash(note, false)?;
    let entry = vault.trash_entries()?.remove(0);
    fs::write(root.path().join(note), "replacement")?;
    vault.open_note(reserved)?;
    vault.edit("unsaved")?;
    fs::remove_file(root.path().join(reserved))?;

    let restored = vault.restore_from_trash(&entry)?;
    assert_ne!(restored, note);
    assert_ne!(restored, reserved);
    assert_eq!(fs::read_to_string(root.path().join(restored))?, "trashed");
    assert_eq!(fs::read_to_string(root.path().join(note))?, "replacement");
    assert!(!root.path().join(reserved).exists());
    assert_eq!(vault.current_path(), Some(reserved));
    assert_eq!(vault.text(), Some("unsaved"));
    assert!(vault.restore_from_trash(&entry).is_err());
    Ok(())
}

#[test]
fn active_note_still_reserves_its_path_when_removed_externally() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Log.md");
    fs::write(root.path().join(note), "older")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.move_to_trash(note, false)?;
    let entry = vault.trash_entries()?.remove(0);
    fs::write(root.path().join(note), "open in editor")?;
    vault.open_note(note)?;
    fs::remove_file(root.path().join(note))?;
    let restored = vault.restore_from_trash(&entry)?;
    assert_ne!(restored, note);
    assert_eq!(fs::read(root.path().join(restored))?, b"older");
    assert_eq!(vault.text(), Some("open in editor"));
    Ok(())
}

#[test]
fn unreadable_entry_does_not_hide_another_note() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempdir()?;
    let cache = tempdir()?;
    let trash = root.path().join(".trash");
    fs::create_dir(&trash)?;
    let blocked = trash.join("Blocked.md");
    fs::write(&blocked, "private")?;
    fs::write(trash.join("Good.md"), "accessible")?;
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000))?;
    if fs::File::open(&blocked).is_ok() {
        return Ok(());
    }
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let entries = vault.trash_entries()?;
    assert_eq!(entries.len(), 2);
    let good = entries
        .iter()
        .find(|e| e.original == Path::new("Good.md"))
        .unwrap();
    vault.restore_from_trash(good)?;
    assert_eq!(fs::read(root.path().join("Good.md"))?, b"accessible");
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[test]
fn case_only_external_rename_cannot_strand_a_draft() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let folder = root.path().join("Folder");
    fs::create_dir(&folder)?;
    fs::write(folder.join("One.md"), "one")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("Folder/One.md")?;
    vault.edit("draft")?;
    fs::rename(&folder, root.path().join("folder"))?;
    if !folder.exists() {
        return Ok(());
    }
    vault.rescan()?;
    assert!(vault.move_to_trash(Path::new("folder"), false).is_err());
    assert_eq!(vault.text(), Some("draft"));
    assert_eq!(fs::read(folder.join("One.md"))?, b"one");
    Ok(())
}

#[test]
fn a_dirty_draft_reserves_a_missing_restore_parent() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let parent = Path::new("Folder.md");
    let source = parent.join("Note.md");
    fs::create_dir(root.path().join(parent))?;
    fs::write(root.path().join(&source), "trashed")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.move_to_trash(&source, false)?;
    let entry = vault.trash_entries()?.remove(0);
    fs::remove_dir(root.path().join(parent))?;
    fs::write(root.path().join(parent), "saved")?;
    vault.open_note(parent)?;
    vault.edit("draft")?;
    fs::remove_file(root.path().join(parent))?;
    assert_eq!(
        vault.restore_from_trash(&entry).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(!root.path().join(parent).exists());
    assert_eq!(vault.read_trashed(&entry, &source)?, "trashed");
    assert_eq!(vault.text(), Some("draft"));
    Ok(())
}

#[test]
fn repeated_moves_are_distinct_newest_first_and_legacy_items_keep_their_names() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("A.md");
    fs::create_dir_all(root.path().join(".trash/Old/Empty"))?;
    fs::write(root.path().join(".trash/Old/Legacy.md"), "legacy folder")?;
    fs::write(root.path().join(".trash/Legacy.markdown"), "legacy note")?;
    fs::write(root.path().join(".trash/.Hidden.md"), "hidden")?;
    fs::write(root.path().join(".trash/data.bin"), "attachment")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    for text in ["first", "second"] {
        fs::write(root.path().join(note), text)?;
        vault.move_to_trash(note, false)?;
    }

    let entries = vault.trash_entries()?;
    assert_eq!(entries.len(), 4);
    assert_ne!(entries[0].id(), entries[1].id());
    assert_eq!(vault.read_trashed(&entries[0], note)?, "second");
    assert_eq!(vault.read_trashed(&entries[1], note)?, "first");
    let legacy = &entries
        .iter()
        .find(|entry| entry.original == Path::new("Old"))
        .unwrap();
    assert_eq!(
        vault.read_trashed(legacy, Path::new("Old/Legacy.md"))?,
        "legacy folder"
    );
    assert_eq!(vault.restore_from_trash(legacy)?, Path::new("Old"));
    assert!(root.path().join("Old/Empty").is_dir());
    let legacy = &entries
        .iter()
        .find(|entry| entry.original == Path::new("Legacy.markdown"))
        .unwrap();
    assert_eq!(vault.restore_from_trash(legacy)?, legacy.original);
    assert_eq!(
        fs::read(root.path().join("Legacy.markdown"))?,
        b"legacy note"
    );
    Ok(())
}

#[test]
fn trash_does_not_traverse_symlinks_or_expose_hidden_items() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempdir()?;
    let outside = tempdir()?;
    let cache = tempdir()?;
    fs::write(outside.path().join("Secret.md"), "secret")?;
    fs::write(root.path().join("A.md"), "note")?;
    fs::write(root.path().join(".Hidden.md"), "hidden")?;
    fs::write(root.path().join("data.bin"), [0])?;
    fs::create_dir(root.path().join("Folder"))?;
    symlink(outside.path(), root.path().join("Alias"))?;
    symlink(
        outside.path().join("Secret.md"),
        root.path().join("Alias.md"),
    )?;
    symlink(outside.path(), root.path().join("Folder/Alias"))?;
    symlink(
        outside.path().join("Secret.md"),
        root.path().join("Folder/Alias.md"),
    )?;
    fs::write(root.path().join("Folder/.Hidden.md"), "hidden inside")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    for path in [
        Path::new(""),
        Path::new("."),
        Path::new("../A.md"),
        Path::new("Folder/../A.md"),
        Path::new(".Hidden.md"),
        Path::new("data.bin"),
        Path::new("Alias.md"),
        Path::new("Alias/Secret.md"),
        &root.path().join("A.md"),
    ] {
        assert!(vault.move_to_trash(path, false).is_err(), "{path:?}");
    }
    symlink(outside.path(), root.path().join(".trash"))?;
    assert!(vault.trash_entries().is_err());
    assert!(vault.move_to_trash(Path::new("A.md"), false).is_err());
    fs::remove_file(root.path().join(".trash"))?;
    let single = &mut Vault::open_file(root.path().join("A.md"))?;
    assert!(single.trash_entries().is_err());
    assert!(single.move_to_trash(Path::new("A.md"), false).is_err());

    vault.move_to_trash(Path::new("Folder"), false)?;
    let entry = vault.trash_entries()?.remove(0);
    assert!(entry.notes.is_empty());
    for path in [
        "Folder/Alias/Secret.md",
        "Folder/Alias.md",
        "Folder/.Hidden.md",
        "Folder/../A.md",
    ] {
        assert!(vault.read_trashed(&entry, Path::new(path)).is_err());
    }
    assert!(single.restore_from_trash(&entry).is_err());
    assert!(
        single
            .read_trashed(&entry, Path::new("Folder/Alias.md"))
            .is_err()
    );
    let stored = root.path().join(".trash").join(entry.id());
    fs::rename(&stored, stored.with_extension("kept"))?;
    symlink(outside.path(), &stored)?;
    assert!(vault.restore_from_trash(&entry).is_err());
    assert!(vault.trash_entries()?.is_empty());
    fs::remove_file(&stored)?;
    fs::rename(stored.with_extension("kept"), &stored)?;
    symlink(outside.path(), root.path().join("Folder"))?;
    let restored = vault.restore_from_trash(&entry)?;
    assert_ne!(restored, Path::new("Folder"));
    assert!(root.path().join("Folder").is_symlink());
    assert!(root.path().join(&restored).join("Alias").is_symlink());
    assert!(root.path().join(&restored).join("Alias.md").is_symlink());
    assert_eq!(fs::read(outside.path().join("Secret.md"))?, b"secret");
    Ok(())
}

#[test]
fn refresh_failure_rolls_back_the_rename_without_discarding_drafts() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let note = Path::new("Work/Sub/Note.md");
    fs::create_dir_all(root.path().join("Work/Sub"))?;
    fs::write(root.path().join(note), "content")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let cache_dir = fs::read_dir(cache.path().join("noiets-core-v1"))?
        .next()
        .unwrap()?
        .path();
    let db =
        rusqlite::Connection::open(cache_dir.join("index.sqlite")).map_err(io::Error::other)?;
    let execute = |sql| db.execute_batch(sql).map_err(io::Error::other);
    execute(
        "CREATE TRIGGER reject_delete BEFORE DELETE ON notes BEGIN SELECT RAISE(ABORT, 'test refresh failure'); END;",
    )?;
    vault.open_note(note)?;
    assert!(vault.move_to_trash(note, false).is_err());
    assert_eq!(vault.current_path(), Some(note));
    assert_eq!(vault.text(), Some("content"));
    assert!(vault.trash_entries()?.is_empty());
    assert_eq!(vault.notes()?[0].path, note);
    assert!(root.path().join(note).is_file());

    execute("DROP TRIGGER reject_delete;")?;
    vault.move_to_trash(note, false)?;
    let entry = vault.trash_entries()?.remove(0);
    fs::remove_dir(root.path().join("Work/Sub"))?;
    fs::remove_dir(root.path().join("Work"))?;
    vault.rescan()?;
    execute(
        "CREATE TRIGGER reject_insert BEFORE INSERT ON notes BEGIN SELECT RAISE(ABORT, 'test restore failure'); END;",
    )?;
    assert!(vault.restore_from_trash(&entry).is_err());
    assert!(!root.path().join("Work").exists());
    assert_eq!(vault.read_trashed(&entry, note)?, "content");
    assert!(vault.notes()?.is_empty());
    assert!(vault.summaries().is_empty());
    Ok(())
}
