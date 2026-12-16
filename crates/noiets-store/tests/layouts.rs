use std::{fs, io};

use noiets_store::{LayoutStore, SavedLayout};
use tempfile::tempdir;

#[test]
fn layouts_are_saved_explicitly_and_reopen_in_order() -> io::Result<()> {
    let temp = tempdir()?;
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    let store = LayoutStore::new(&first);
    assert!(store.load()?.is_empty());
    assert!(!first.exists());

    let layouts = [
        SavedLayout {
            name: "Zürich".into(),
            query: "tag:work \"open tasks\"\n-not:done".into(),
        },
        SavedLayout {
            name: "All notes".into(),
            query: String::new(),
        },
    ];
    store.save(&layouts)?;
    assert_eq!(LayoutStore::new(&first).load()?, layouts);
    assert!(LayoutStore::new(&second).load()?.is_empty());

    store.save(&[])?;
    assert!(first.join("layouts.toml").is_file());
    assert!(LayoutStore::new(&first).load()?.is_empty());
    Ok(())
}

#[test]
fn malformed_layouts_are_not_replaced() -> io::Result<()> {
    let temp = tempdir()?;
    let file = temp.path().join("layouts.toml");
    let store = LayoutStore::new(temp.path());
    for bytes in [
        b"[[layouts]".as_slice(),
        b"[[layouts]]\nname = 'Incomplete'\n",
        b"layouts = 'wrong type'\n",
        b"\xff",
    ] {
        fs::write(&file, bytes)?;
        assert_eq!(store.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            store.save(&[]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&file)?, bytes);
    }
    Ok(())
}
