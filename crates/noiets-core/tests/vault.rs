use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
};

use jiff::{Timestamp, civil::Date};
use noiets_core::{NoteSummary, Vault};
use tempfile::tempdir;

fn vault_cache(root: &Path, base: &Path) -> io::Result<PathBuf> {
    let mut key = DefaultHasher::new();
    root.canonicalize()?.hash(&mut key);
    Ok(base
        .join("noiets-core-v1")
        .join(format!("{:016x}", key.finish())))
}

fn modified(path: &Path) -> io::Result<Timestamp> {
    Timestamp::try_from(fs::metadata(path)?.modified()?).map_err(io::Error::other)
}

fn created(path: &Path) -> io::Result<Timestamp> {
    let attrs = fs::metadata(path)?;
    Timestamp::try_from(attrs.created().or_else(|_| attrs.modified())?).map_err(io::Error::other)
}

#[test]
fn opening_one_file_does_not_scan_or_change_its_siblings() -> io::Result<()> {
    let dir = tempdir()?;
    let file = dir.path().join("First.md");
    fs::write(&file, "First")?;
    let sibling = dir.path().join("Second.md");
    fs::write(&sibling, "Second")?;
    fs::create_dir(dir.path().join("Empty"))?;
    let mut vault = Vault::open_file(&file)?;
    assert_eq!(vault.root(), dir.path().canonicalize()?);
    assert!(vault.is_single_file());
    assert!(vault.folders().is_empty());
    assert_eq!(vault.text(), Some("First"));
    assert_eq!(vault.notes()?.len(), 1);
    assert_eq!(vault.summaries()[0].excerpt, "First");
    vault.rescan()?;
    assert!(vault.folders().is_empty());
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(vault.notes()?.len(), 1);
    vault.edit("Changed")?;
    assert_eq!(fs::read(&file)?, b"First");
    vault.save_changes()?;
    assert_eq!(fs::read(&file)?, b"Changed");
    assert_eq!(fs::read(sibling)?, b"Second");
    Ok(())
}

#[test]
fn browsing_snapshot_includes_visible_empty_folders_and_raw_markdown() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    for folder in ["Work/Archive", "Empty", ".hidden/Secret", "Work/.private"] {
        fs::create_dir_all(root.path().join(folder))?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path().join("Work"), root.path().join("Alias"))?;
    let body = "# The **ferry**\n\nAt 18:40, *Élan* [left](https://example.org).\nThe café was `open`.\n\n- [x] Board\n  - [X] Find a seat\n  - [ ] Order tea\n- An ordinary bullet with [x] inside\n\n```md\n- [x] Code example\n```\n\n    - [x] Indented code\n";
    let text = format!(
        "\u{feff}---\r\nname: The ferry\r\ntags: [harbor]\r\ndescription: Not the excerpt\r\nexample: |\r\n  - [x] In YAML\r\n...\r\n{body}"
    );
    fs::write(root.path().join("Work/Ferry.md"), text)?;
    fs::write(root.path().join("Welcome.md"), "---\nname: Welcome\n---\n")?;
    fs::write(root.path().join(".hidden/Secret/Old.md"), "Hidden")?;

    let mut vault = Vault::with_cache(root.path().join("Work/.."), cache.path())?;
    assert_eq!(vault.root(), root.path().canonicalize()?);
    assert!(!vault.is_single_file());
    assert_eq!(
        vault.folders(),
        ["Empty", "Work", "Work/Archive"].map(PathBuf::from)
    );
    assert_eq!(vault.summaries().len(), 2);
    assert!(vault.summaries()[0].excerpt.is_empty());
    let ferry: NoteSummary = vault.summaries()[1].clone();
    assert_eq!(ferry.note, vault.notes_with_tag("harbor")?[0]);
    assert_eq!(ferry.note.path, Path::new("Work/Ferry.md"));
    assert_eq!(ferry.body, body);
    assert_eq!((ferry.done, ferry.total), (2, 3));
    assert_eq!(
        ferry.excerpt,
        "At 18:40, Élan left. The café was open. Board Find a seat Order tea An ordinary bullet with [x] inside"
    );

    fs::remove_file(root.path().join("Work/Ferry.md"))?;
    fs::remove_dir(root.path().join("Empty"))?;
    fs::create_dir(root.path().join("New"))?;
    assert_eq!(vault.summaries()[1].body, body);
    vault.rescan()?;
    assert_eq!(
        vault.folders(),
        ["New", "Work", "Work/Archive"].map(PathBuf::from)
    );
    assert_eq!(vault.summaries().len(), 1);
    Ok(())
}

#[test]
fn summaries_follow_disk_reads_and_saves_while_drafts_stay_separate() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = root.path().join("A.md");
    let original = "---\ndate: 2023-11-30\n---\nOriginal";
    fs::write(&path, original)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert_eq!(vault.draft_text(Path::new("A.md")), None);
    vault.open_note("A.md")?;
    vault.create("B.md")?;
    assert_eq!(vault.summaries()[1].note.path, Path::new("B.md"));
    assert!(vault.summaries()[1].body.is_empty());
    vault.open_note("A.md")?;

    let draft = "---\nname: Revised\ntags: [draft]\ndate: '29.02.24'\nupdated_at: 1999-01-01\n---\n# Revised\n\n- [ ] New *task*";
    vault.edit(draft)?;
    vault.open_note("B.md")?;
    let saved = &vault.summaries()[0];
    assert_eq!(saved.body, "Original");
    assert_eq!(saved.note.date, Some(Date::new(2023, 11, 30).unwrap()));
    let notes = vault.notes()?;
    assert_eq!(notes[0], saved.note);
    assert_eq!(notes[1].date, None);
    let draft_text = vault.draft_text(Path::new("A.md")).unwrap();
    assert_eq!(draft_text, draft);
    let overlay = saved.with_text(draft_text);
    assert_eq!(overlay.note.path, saved.note.path);
    assert_eq!(overlay.note.created_at, saved.note.created_at);
    assert_eq!(overlay.note.updated_at, saved.note.updated_at);
    assert_eq!(overlay.note.name, "Revised");
    assert_eq!(overlay.note.tags, ["draft"]);
    assert_eq!(overlay.note.date, Some(Date::new(2024, 2, 29).unwrap()));
    assert_eq!(
        saved.with_text("---\ndate: 2023-02-29\n---\n").note.date,
        None
    );
    assert_eq!(saved.with_text("No frontmatter").note.date, None);
    assert_eq!(overlay.excerpt, "New task");
    assert_eq!((overlay.done, overlay.total), (0, 1));
    assert_eq!(fs::read_to_string(&path)?, original);

    vault.open_note("A.md")?;
    vault.save_changes()?;
    assert_eq!(vault.summaries()[0].body, overlay.body);
    assert_eq!(vault.summaries()[0].note.date, overlay.note.date);
    assert_eq!(vault.summaries()[0].note.updated_at, modified(&path)?);
    assert_eq!(vault.notes_with_tag("draft")?[0], vault.summaries()[0].note);

    let external = "# A\n\n- [X] Reloaded";
    fs::write(&path, external)?;
    vault.open_note("A.md")?;
    let summary = &vault.summaries()[0];
    assert_eq!(summary.note.name, "A");
    assert!(summary.note.tags.is_empty());
    assert_eq!(summary.note.date, None);
    assert_eq!(summary.note.updated_at, modified(&path)?);
    assert_eq!(summary.body, external);
    assert_eq!(summary.excerpt, "Reloaded");
    assert_eq!((summary.done, summary.total), (1, 1));
    vault.edit("Unsaved")?;
    fs::write(&path, "External after draft")?;
    assert_eq!(vault.open_note("A.md")?, "Unsaved");
    assert_eq!(vault.summaries()[0].body, external);
    vault.discard_changes()?;
    assert_eq!(vault.summaries()[0].body, "External after draft");
    Ok(())
}

#[test]
fn draft_switch_save_and_rebuild() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    fs::write(root.path().join("Plan.md"), "# Plan\n")?;
    fs::write(root.path().join("Other.markdown"), "Other")?;
    fs::create_dir(root.path().join(".trash"))?;
    fs::write(root.path().join(".trash/Old.md"), "old")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.current_path().is_none());
    assert_eq!(vault.notes()?.len(), 2);
    assert_eq!(vault.open_note("Plan.md")?, "# Plan\n");
    vault.edit("# Edited\n")?;
    vault.open_note("Other.markdown")?;
    assert_eq!(vault.open_note("Plan.md")?, "# Edited\n");
    assert_eq!(fs::read(root.path().join("Plan.md"))?, b"# Plan\n");
    assert!(vault.is_dirty());
    vault.save_changes()?;
    let saved = "# Edited\n";
    assert_eq!(fs::read_to_string(root.path().join("Plan.md"))?, saved);
    assert_eq!(vault.text(), Some(saved));
    assert!(!vault.is_dirty());
    let mtime = modified(&root.path().join("Plan.md"))?;
    vault.save_changes()?;
    assert_eq!(modified(&root.path().join("Plan.md"))?, mtime);
    assert_eq!(fs::read_to_string(root.path().join("Plan.md"))?, saved);
    let before = vault.notes()?;
    let plan = before
        .iter()
        .find(|n| n.path == Path::new("Plan.md"))
        .unwrap();
    assert_eq!(plan.name, "Plan");
    assert_eq!(plan.updated_at, mtime);
    drop(vault);
    cache.close()?;
    let empty_cache = tempdir()?;
    let reopened = Vault::with_cache(root.path(), empty_cache.path())?;
    assert_eq!(reopened.notes()?, before);
    assert!(!root.path().join(".noiets").exists());
    Ok(())
}

#[test]
fn last_note_survives_an_index_rebuild_but_not_a_vault_cache_reset() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let dir = vault_cache(root.path(), cache.path())?;
    let index = dir.join("index.sqlite");
    let old_index = dir.with_extension("sqlite");
    fs::create_dir(old_index.parent().unwrap())?;
    fs::write(&old_index, "old index")?;
    fs::write(root.path().join("A.md"), "on disk")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.current_path().is_none());
    vault.create("B.md")?;
    drop(vault);
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert_eq!(vault.current_path(), Some(Path::new("B.md")));
    vault.open_note("A.md")?;
    vault.edit("unsaved draft")?;
    assert!(vault.open_note("missing.md").is_err());
    drop(vault);
    fs::remove_file(&index)?;
    assert!(dir.join("last-note").is_file());
    let vault = Vault::with_cache(root.path(), cache.path())?;
    assert_eq!(vault.current_path(), Some(Path::new("A.md")));
    assert_eq!(vault.text(), Some("on disk"));
    assert!(!vault.is_dirty());
    assert_eq!(vault.notes()?.len(), 2);
    assert!(index.is_file());
    drop(vault);
    fs::remove_file(root.path().join("A.md"))?;
    let vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.current_path().is_none());
    assert_eq!(vault.notes()?.len(), 1);
    drop(vault);
    fs::write(root.path().join("A.md"), "on disk")?;
    fs::remove_dir_all(&dir)?;
    let vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.current_path().is_none());
    assert_eq!(vault.notes()?.len(), 2);
    assert_eq!(fs::read_to_string(old_index)?, "old index");
    Ok(())
}

#[test]
fn old_index_schema_is_upgraded_in_place() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = root.path().join("A.md");
    let text = "---\ndate: 09.01.24\ntags: [work]\n---\nOriginal";
    fs::write(&path, text)?;
    let timestamps = (created(&path)?, modified(&path)?);
    let dir = vault_cache(root.path(), cache.path())?;
    fs::create_dir_all(&dir)?;
    let index_path = dir.join("index.sqlite");
    rusqlite::Connection::open(&index_path)
        .and_then(|db| {
            db.execute_batch(
                "CREATE TABLE notes (
                    path BLOB PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL,
                    description TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE note_tags (
                    path BLOB NOT NULL REFERENCES notes(path) ON DELETE CASCADE,
                    position INTEGER NOT NULL,
                    tag TEXT NOT NULL,
                    PRIMARY KEY (path, position)
                );
                CREATE INDEX note_tags_by_tag ON note_tags(tag, path);",
            )
        })
        .map_err(io::Error::other)?;

    for _ in 0..2 {
        let vault = Vault::with_cache(root.path(), cache.path())?;
        let notes = vault.notes_with_tag("work")?;
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0], vault.summaries()[0].note);
        assert_eq!((notes[0].created_at, notes[0].updated_at), timestamps);
        let stored: String = rusqlite::Connection::open(&index_path)
            .and_then(|db| db.query_row("SELECT date FROM notes", [], |row| row.get(0)))
            .map_err(io::Error::other)?;
        assert_eq!(stored, "2024-01-09");
    }
    assert_eq!(fs::read_to_string(&path)?, text);
    assert_eq!((created(&path)?, modified(&path)?), timestamps);
    Ok(())
}

#[test]
fn two_vaults_sharing_a_new_cache_base_keep_separate_state() -> io::Result<()> {
    let first = tempdir()?;
    let second = tempdir()?;
    let cache = tempdir()?;
    let base = cache.path().join("new/cache");
    fs::write(first.path().join("A.md"), "first note")?;
    fs::write(first.path().join("B.md"), "second note")?;
    fs::write(second.path().join("B.md"), "another note")?;
    let mut left = Vault::with_cache(first.path(), &base)?;
    left.open_note("A.md")?;
    let mut right = Vault::with_cache(second.path(), &base)?;
    assert!(right.current_path().is_none());
    right.open_note("B.md")?;
    assert_eq!(left.notes()?.len(), 2);
    let mut reopened = Vault::with_cache(first.path(), &base)?;
    assert_eq!(reopened.current_path(), Some(Path::new("A.md")));
    reopened.open_note("B.md")?;
    left.rescan()?;
    assert_eq!(left.current_path(), Some(Path::new("A.md")));
    assert_eq!(right.notes()?.len(), 1);
    let reopened = Vault::with_cache(second.path(), &base)?;
    assert_eq!(reopened.current_path(), Some(Path::new("B.md")));
    assert_eq!(reopened.text(), Some("another note"));
    Ok(())
}

#[test]
fn broken_last_note_never_blocks_notes_or_index() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let dir = vault_cache(root.path(), cache.path())?;
    let broken = dir.join("last-note");
    fs::create_dir_all(&broken)?;
    fs::write(broken.join("keep"), "untouched")?;
    fs::write(root.path().join("A.md"), "note")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.current_path().is_none());
    assert_eq!(vault.notes()?.len(), 1);
    assert_eq!(vault.open_note("A.md")?, "note");
    vault.edit("edited")?;
    vault.save_changes()?;
    assert_eq!(fs::read_to_string(root.path().join("A.md"))?, "edited");
    assert_eq!(vault.notes()?.len(), 1);
    assert!(dir.join("index.sqlite").is_file());
    assert_eq!(fs::read_to_string(broken.join("keep"))?, "untouched");
    Ok(())
}

#[test]
fn header_drives_queries_and_save_preserves_unrelated_bytes() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let text = "---\r\n# keep this\r\nname: Project Atlas\r\ndescription: A plan\r\ntags: [work, home]\r\ncustom: 'untouched'\r\ncreated_at: 2020-05-06\r\nupdated_at: 2000-01-01 # keep me\r\n---\r\nBody #idea\r\n";
    fs::write(root.path().join("Work.md"), text)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let notes = vault.notes_with_tag("work")?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].name, "Project Atlas");
    assert_eq!(notes[0].description.as_deref(), Some("A plan"));
    let path = root.path().join("Work.md");
    assert_eq!(notes[0].updated_at, modified(&path)?);
    assert_eq!(notes[0].created_at, created(&path)?);
    assert!(vault.notes_with_tag("idea")?.is_empty());
    vault.open_note("Work.md")?;
    let edit = text
        .replace("Body #idea", "Revised")
        .replace("2000-01-01", "1999-01-01");
    vault.edit(&edit)?;
    vault.save_changes()?;
    assert_eq!(fs::read_to_string(&path)?, edit);
    assert_eq!(vault.notes_with_tag("work")?[0].created_at, created(&path)?);
    assert_eq!(
        vault.notes_with_tag("work")?[0].updated_at,
        modified(&path)?
    );
    fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))?;
    let touched = modified(&path)?;
    vault.save_changes()?;
    assert_eq!(modified(&path)?, touched);
    vault.rescan()?;
    assert_eq!(vault.notes_with_tag("work")?[0].created_at, created(&path)?);
    assert_eq!(
        vault.notes_with_tag("work")?[0].updated_at,
        modified(&path)?
    );
    Ok(())
}

#[test]
fn new_note_template_and_existing_file_are_safe() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    fs::create_dir(root.path().join("Work"))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.create("Work/New.md")?;
    let new = root.path().join("Work/New.md");
    let contents = fs::read_to_string(&new)?;
    assert_eq!(contents, "---\ntags: []\n---\n");
    assert_eq!(vault.notes()?[0].created_at, created(&new)?);
    assert_eq!(vault.notes()?[0].updated_at, modified(&new)?);
    assert_eq!(
        vault.create("Work/New.md").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    vault.open_note("Work//New.md")?;
    vault.edit("edited")?;
    vault.save_changes()?;
    assert_eq!(vault.notes()?.len(), 1);
    vault.edit("local")?;
    fs::write(&new, "external")?;
    assert!(vault.save_changes().is_err());
    assert_eq!(fs::read_to_string(new)?, "external");
    assert_eq!(vault.text(), Some("local"));
    assert!(vault.is_dirty());
    vault.discard_changes()?;
    assert_eq!(vault.text(), Some("external"));
    assert!(!vault.is_dirty());
    Ok(())
}

#[test]
fn malformed_legacy_header_does_not_block_saving_the_draft() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = root.path().join("Note.md");
    let original = "---\nupdated_at: \"old\" keep\n---\nbody";
    fs::write(&path, original)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("Note.md")?;
    let edit = format!("{original}!");
    vault.edit(&edit)?;
    vault.save_changes()?;
    assert!(!vault.is_dirty());
    assert_eq!(fs::read_to_string(&path)?, edit);
    assert_eq!(vault.notes()?[0].updated_at, modified(&path)?);
    Ok(())
}

#[test]
fn rescan_reads_disk_but_never_overwrites_a_draft() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    fs::write(root.path().join("A.md"), "---\ntags: [old]\n---\noriginal")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("A.md")?;
    vault.edit("draft")?;
    fs::rename(root.path().join("A.md"), root.path().join("B.md"))?;
    fs::write(root.path().join("B.md"), "---\ntags: [new]\n---\nexternal")?;
    vault.rescan()?;
    assert!(vault.notes_with_tag("old")?.is_empty());
    assert_eq!(vault.notes_with_tag("new")?[0].path, Path::new("B.md"));
    assert_eq!(vault.text(), Some("draft"));
    assert!(vault.save_changes().is_err());
    assert!(!root.path().join("A.md").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_respects_other_writers_and_preserves_extended_attributes() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = root.path().join("Plan.md");
    fs::write(&path, "original")?;
    xattr::set(&path, "user.noiets-test", b"keep this")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("Plan.md")?;
    vault.edit("draft")?;
    let competing = fs::OpenOptions::new().write(true).open(&path)?;
    competing.lock()?;
    assert_eq!(
        vault.save_changes().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read_to_string(&path)?, "original");
    drop(competing);
    vault.save_changes()?;
    assert_eq!(
        xattr::get(&path, "user.noiets-test")?.as_deref(),
        Some(b"keep this".as_slice())
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn notes_and_cache_cannot_write_through_vault_aliases() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempdir()?;
    let outside = tempdir()?;
    let cache = tempdir()?;
    symlink(outside.path(), root.path().join("link"))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.create("link/No.md").is_err());
    assert!(vault.create("../No.md").is_err());
    assert!(!outside.path().join("No.md").exists());
    assert!(Vault::with_cache(root.path(), root.path()).is_err());
    assert!(!root.path().join("noiets-core-v1").exists());
    symlink(root.path(), outside.path().join("vault-alias"))?;
    let alias = outside.path().join("vault-alias");
    assert!(Vault::with_cache(root.path(), &alias).is_err());
    assert!(Vault::with_cache(root.path(), alias.join("new/cache")).is_err());
    assert!(!root.path().join("new").exists());
    assert!(!root.path().join("noiets-core-v1").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn cache_rejects_symlinked_directories_and_index_files() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempdir()?;
    let cache = tempdir()?;
    let dir = vault_cache(root.path(), cache.path())?;
    let namespace = dir.parent().unwrap();
    let target = root.path().join("not-created");
    symlink(&target, namespace)?;
    assert!(Vault::with_cache(root.path(), cache.path()).is_err());
    fs::remove_file(namespace)?;
    fs::create_dir(namespace)?;
    symlink(root.path(), &dir)?;
    assert!(Vault::with_cache(root.path(), cache.path()).is_err());
    fs::remove_file(&dir)?;
    fs::create_dir(&dir)?;
    for name in ["index.sqlite", "index.sqlite-journal"] {
        let path = dir.join(name);
        symlink(&target, &path)?;
        assert!(Vault::with_cache(root.path(), cache.path()).is_err());
        assert!(path.is_symlink());
        fs::remove_file(path)?;
    }
    assert!(!target.exists());
    assert!(fs::read_dir(root.path())?.next().is_none());
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinked_last_note_is_ignored_without_disabling_the_index() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempdir()?;
    let cache = tempdir()?;
    let dir = vault_cache(root.path(), cache.path())?;
    let state = dir.join("last-note");
    let target = root.path().join("A.md");
    fs::write(&target, "A.md")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    symlink(&target, &state)?;
    assert_eq!(vault.open_note("A.md")?, "A.md");
    drop(vault);
    assert!(state.is_symlink());
    assert_eq!(fs::read_to_string(target)?, "A.md");
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.current_path().is_none());
    assert_eq!(vault.notes()?.len(), 1);
    assert!(dir.join("index.sqlite").is_file());
    fs::rename(&dir, cache.path().join("moved"))?;
    symlink(root.path(), &dir)?;
    assert_eq!(vault.open_note("A.md")?, "A.md");
    assert!(!root.path().join("last-note").exists());
    Ok(())
}
