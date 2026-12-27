#![cfg(any(target_vendor = "apple", target_os = "linux"))]

use std::{fs, io, os::unix::fs::symlink, path::Path};

use noiets_core::{TEMPLATES, Vault, is_template};
use tempfile::tempdir;

#[test]
fn discovered_template_is_an_editable_draft_but_not_an_indexed_or_startup_note() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let template = Path::new(".templates/Agenda.md");
    let normal = Path::new("Note.md");
    fs::create_dir(root.path().join(".templates"))?;
    fs::write(
        root.path().join(template),
        "---\r\ntags: [template]\r\n---\r\nAgenda\r\n",
    )?;
    fs::write(root.path().join(normal), "Note")?;

    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(vault.folders().is_empty());
    assert!(vault.summary_index(template).is_some());
    assert_eq!(vault.notes()?.len(), 1);
    assert!(vault.notes_with_tag("template")?.is_empty());

    vault.open_note(normal)?;
    vault.open_note(template)?;
    vault.edit("Edited template\r\n")?;
    assert!(vault.trash_target(template)?.is_current());
    vault.open_note(normal)?;
    vault.save_all_changes()?;
    assert_eq!(vault.open_note(template)?, "Edited template\r\n");
    assert_eq!(
        fs::read(root.path().join(template))?,
        b"Edited template\r\n"
    );
    assert_eq!(vault.notes()?.len(), 1);
    assert_eq!(
        Vault::with_cache(root.path(), cache.path())?.current_path(),
        Some(normal)
    );
    Ok(())
}

#[test]
fn creates_templates_lazily_and_copies_saved_utf8_exactly() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let parent = Path::new("Work");
    fs::create_dir(root.path().join(parent))?;
    let occupied = parent.join("Untitled.md");
    fs::write(root.path().join(&occupied), "occupied")?;
    symlink("missing", root.path().join(parent.join("Untitled 2.md")))?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert!(!root.path().join(TEMPLATES).exists());
    let template = vault.create_template()?;
    assert!(is_template(&template));
    assert_eq!(vault.current_path(), Some(template.as_path()));
    assert_eq!(vault.text(), Some("---\ntags: []\n---\n"));
    let saved = "\u{feff}---\r\nname: 'Agenda 船'\r\ntags: [agenda]\r\n---\r\n# Ship log\r\n\r\nTrailing space  ";
    vault.edit(saved)?;
    vault.save_changes()?;
    let second = vault.create_template()?;
    assert_ne!(second, template);
    assert_eq!(vault.current_path(), Some(second.as_path()));
    assert_eq!(vault.open_note(&template)?, saved);
    vault.edit("unsaved draft")?;

    assert!(
        vault
            .create_note_from_template(Some(Path::new(TEMPLATES)), &template)
            .is_err()
    );
    assert_eq!(vault.current_path(), Some(template.as_path()));
    let note = vault.create_note_from_template(Some(parent), &template)?;
    assert_eq!(note, parent.join("Untitled 3.md"));
    assert_eq!(vault.current_path(), Some(note.as_path()));
    assert_eq!(vault.text(), Some(saved));
    assert_eq!(fs::read(root.path().join(&note))?, saved.as_bytes());
    assert_eq!(fs::read(root.path().join(&template))?, saved.as_bytes());
    assert_eq!(vault.draft_text(&template), Some("unsaved draft"));
    assert_eq!(fs::read(root.path().join(occupied))?, b"occupied");
    assert_eq!(
        fs::read_link(root.path().join(parent.join("Untitled 2.md")))?,
        Path::new("missing")
    );
    assert_eq!(vault.notes_with_tag("agenda")?[0].path, note);
    assert_eq!(vault.notes_with_tag("agenda")?.len(), 1);
    Ok(())
}

#[test]
fn renames_a_dirty_template_with_its_history_then_trashes_and_restores_it() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let template = vault.create_template()?;
    let saved = vault.text().unwrap().to_owned();
    vault.edit("dirty\r\n")?;
    let rename = vault.listed_rename_target(&template)?;
    let renamed = vault.rename_item(&rename, "Renamed")?;
    assert_eq!(renamed, Path::new(TEMPLATES).join("Renamed.md"));
    assert_eq!(vault.current_path(), Some(renamed.as_path()));
    assert!(vault.summary_index(&template).is_none());
    assert!(vault.summary_index(&renamed).is_some());
    assert!(vault.history()?.undo());
    assert_eq!(vault.text(), Some(saved.as_str()));
    assert!(vault.history()?.redo());
    assert_eq!(vault.text(), Some("dirty\r\n"));
    let target = vault.listed_trash_target(&renamed)?;
    assert!(vault.move_item(&target, Path::new("")).is_err());
    assert!(vault.move_confirmed_to_trash(&target, false).is_err());
    vault.move_confirmed_to_trash(&target, true)?;
    assert_eq!(vault.current_path(), None);
    assert!(vault.summary_index(&renamed).is_none());
    let entries = vault.trash_entries()?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].original, renamed);
    assert_eq!(vault.read_trashed(&entries[0], &renamed)?, "dirty\r\n");

    fs::remove_dir(root.path().join(TEMPLATES))?;
    let outside = tempdir()?;
    symlink(outside.path(), root.path().join(TEMPLATES))?;
    assert!(vault.restore_from_trash(&entries[0]).is_err());
    assert_eq!(fs::read_dir(outside.path())?.count(), 0);
    fs::remove_file(root.path().join(TEMPLATES))?;
    assert_eq!(vault.restore_from_trash(&entries[0])?, renamed);
    assert!(vault.trash_entries()?.is_empty());
    assert_eq!(vault.open_note(&renamed)?, "dirty\r\n");
    assert!(vault.notes()?.is_empty());
    Ok(())
}

#[test]
fn reopening_identical_replacement_resets_clean_template_history_and_allows_save() -> io::Result<()>
{
    let root = tempdir()?;
    let cache = tempdir()?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    let template = vault.create_template()?;
    let file = root.path().join(&template);
    vault.edit("saved template")?;
    vault.save_changes()?;
    assert_eq!(vault.open_note(&template)?, "saved template");
    assert!(vault.history()?.can_undo());

    fs::rename(&file, root.path().join(".previous"))?;
    fs::write(&file, "saved template")?;
    assert_eq!(vault.open_note(&template)?, "saved template");
    assert!(!vault.history()?.can_undo());
    vault.edit("updated replacement")?;
    vault.save_changes()?;
    assert_eq!(fs::read(&file)?, b"updated replacement");
    assert_eq!(fs::read(root.path().join(".previous"))?, b"saved template");
    Ok(())
}

#[test]
fn creation_reserves_case_aliases_of_missing_dirty_drafts() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let template = Path::new(".templates/untitled.md");
    let note = Path::new("untitled.md");
    fs::create_dir(root.path().join(TEMPLATES))?;
    for path in [template, note] {
        fs::write(root.path().join(path), "saved")?;
    }
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    for path in [template, note] {
        vault.open_note(path)?;
        vault.edit("draft")?;
        fs::remove_file(root.path().join(path))?;
    }
    let source = vault.create_template()?;
    assert_eq!(source, Path::new(".templates/Untitled 2.md"));
    assert_eq!(
        vault.create_note_from_template(None, &source)?,
        Path::new("Untitled 2.md")
    );
    for path in [template, note] {
        assert_eq!(vault.draft_text(path), Some("draft"));
    }
    Ok(())
}

#[test]
fn rejects_hidden_nested_symlinked_and_stale_templates() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let outside = tempdir()?;
    let template = Path::new(".templates/Valid.MARKDOWN");
    fs::create_dir_all(root.path().join(".templates/Sub"))?;
    fs::create_dir(root.path().join(".templates/Folder.md"))?;
    fs::create_dir(root.path().join(".hidden"))?;
    fs::write(root.path().join(template), "original")?;
    fs::write(root.path().join(".templates/.Hidden.md"), "hidden")?;
    fs::write(root.path().join(".templates/Sub/Nested.md"), "nested")?;
    fs::write(root.path().join(".hidden/Other.md"), "other")?;
    fs::write(outside.path().join("Linked.md"), "outside")?;
    symlink(
        outside.path().join("Linked.md"),
        root.path().join(".templates/Linked.md"),
    )?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(vault.summaries()[0].note.path, template);
    assert!(vault.folders().is_empty());
    for invalid in [
        Path::new(TEMPLATES),
        Path::new(".templates/.Hidden.md"),
        Path::new(".templates/Sub/Nested.md"),
        Path::new(".templates/Sub/../Valid.MARKDOWN"),
        Path::new(".hidden/Other.md"),
        &root.path().join(template),
    ] {
        assert!(!is_template(invalid), "{invalid:?}");
        assert!(vault.open_note(invalid).is_err(), "{invalid:?}");
        assert!(vault.trash_target(invalid).is_err(), "{invalid:?}");
        assert!(
            vault.create_note_from_template(None, invalid).is_err(),
            "{invalid:?}"
        );
    }
    for invalid in [
        Path::new(".templates/Linked.md"),
        Path::new(".templates/Folder.md"),
    ] {
        assert!(vault.open_note(invalid).is_err());
        assert!(vault.trash_target(invalid).is_err());
        assert!(vault.create_note_from_template(None, invalid).is_err());
    }
    let stale = vault.listed_trash_target(template)?;
    vault.open_note(template)?;
    vault.edit("draft")?;
    fs::rename(root.path().join(template), root.path().join(".previous"))?;
    fs::write(root.path().join(template), "replacement")?;
    assert!(!stale.is_current());
    assert!(vault.create_note_from_template(None, template).is_err());
    assert!(vault.rename_item(&stale, "Other").is_err());
    assert!(vault.save_changes().is_err());
    assert_eq!(fs::read(root.path().join(template))?, b"replacement");
    assert!(!root.path().join("Untitled.md").exists());
    assert_eq!(vault.text(), Some("draft"));
    fs::rename(root.path().join(TEMPLATES), root.path().join(".moved"))?;
    symlink(outside.path(), root.path().join(TEMPLATES))?;
    assert!(vault.create_template().is_err());
    assert!(
        vault
            .create_note_from_template(None, Path::new(".templates/Linked.md"))
            .is_err()
    );
    assert!(vault.save_all_changes().is_err());
    vault.rescan()?;
    assert!(vault.summaries().is_empty());
    assert_eq!(fs::read_dir(outside.path())?.count(), 1);
    Ok(())
}
