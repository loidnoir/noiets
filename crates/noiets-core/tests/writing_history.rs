use std::{fs, io, time::Duration};

use noiets_core::Vault;
use noiets_history::{Change, EditKind, Selection};
use tempfile::tempdir;

fn type_at(vault: &mut Vault, text: &str, ms: u64) -> io::Result<()> {
    let history = vault.history()?;
    let pos = history.selection().head;
    history.apply(
        EditKind::Typing(Duration::from_millis(ms)),
        &[Change {
            range: pos..pos,
            text,
        }],
        Selection::caret(pos + text.len()),
    )
}

#[test]
fn undo_restores_a_typing_burst_and_only_an_explicit_save_writes_it() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let file = root.path().join("A.md");
    fs::write(&file, "")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("A.md")?;
    for (i, ch) in "first thought".char_indices() {
        type_at(&mut vault, &ch.to_string(), i as u64 * 90)?;
    }
    for (i, ch) in " and another".char_indices() {
        type_at(&mut vault, &ch.to_string(), 5000 + i as u64 * 90)?;
    }
    assert!(vault.history()?.undo());
    assert_eq!(vault.text(), Some("first thought"));
    assert_eq!(
        vault.history()?.selection(),
        Selection::caret("first thought".len())
    );
    assert!(vault.history()?.undo());
    assert!(!vault.is_dirty());
    assert!(vault.history()?.redo());
    assert!(vault.history()?.redo());
    assert_eq!(vault.text(), Some("first thought and another"));
    assert_eq!(fs::read(&file)?, b"");
    type_at(&mut vault, ".", 6010)?;
    vault.save_changes()?;
    assert!(!vault.is_dirty());
    type_at(&mut vault, "!", 6040)?;
    assert!(vault.history()?.undo());
    assert!(!vault.is_dirty());
    assert!(vault.history()?.undo());
    assert!(vault.is_dirty());
    assert_eq!(fs::read_to_string(&file)?, "first thought and another.");
    Ok(())
}

#[test]
fn notes_keep_separate_history_until_their_disk_text_is_reloaded() -> io::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let a = root.path().join("A.md");
    let b = root.path().join("B.md");
    fs::write(&a, "")?;
    fs::write(&b, "old")?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("B.md")?;
    let selected = Selection { anchor: 3, head: 1 };
    vault.history()?.set_selection(selected)?;
    vault.open_note("A.md")?;
    type_at(&mut vault, "a", 100)?;
    vault.open_note("B.md")?;
    assert_eq!(vault.history()?.selection(), selected);
    vault.edit("new")?;
    vault.save_changes()?;
    vault.open_note("A.md")?;
    type_at(&mut vault, "b", 101)?;
    assert!(vault.history()?.undo());
    assert_eq!(vault.text(), Some("a"));
    assert!(vault.history()?.undo());
    assert!(!vault.is_dirty());
    vault.open_note("B.md")?;
    assert!(vault.history()?.undo());
    assert_eq!(vault.text(), Some("old"));
    assert_eq!(fs::read_to_string(&b)?, "new");
    vault.discard_changes()?;
    assert_eq!(vault.text(), Some("new"));
    assert!(!vault.history()?.can_undo() && !vault.history()?.can_redo());
    vault.open_note("A.md")?;
    assert!(vault.history()?.redo());
    assert_eq!(vault.text(), Some("a"));
    vault.save_changes()?;
    vault.open_note("B.md")?;
    fs::write(&a, "external")?;
    assert_eq!(vault.open_note("A.md")?, "external");
    assert!(!vault.history()?.can_undo() && !vault.history()?.can_redo());

    vault.edit("my draft")?;
    fs::write(&a, "another writer")?;
    assert!(vault.save_changes().is_err());
    assert!(vault.is_dirty());
    vault.open_note("B.md")?;
    assert_eq!(vault.open_note("A.md")?, "my draft");
    assert!(vault.history()?.undo());
    assert_eq!(vault.text(), Some("external"));
    assert!(vault.history()?.redo());
    assert_eq!(vault.text(), Some("my draft"));
    assert_eq!(fs::read_to_string(&a)?, "another writer");
    Ok(())
}
