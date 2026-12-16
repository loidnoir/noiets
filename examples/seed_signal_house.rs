use std::{io, path::Path};

use noiets_store::{LayoutStore, SavedLayout};

fn main() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/Signal House");
    let store = LayoutStore::for_vault(&root)?;
    let existing = store.load()?;
    if !existing.is_empty() {
        println!(
            "Skipped seeding: kept {} existing layouts in {}",
            existing.len(),
            root.display()
        );
        return Ok(());
    }
    let layouts = [
        ("Recordings", "tag:recording"),
        ("Meetings", "tag:meeting"),
        ("North Pier", "folder:\"Fieldwork/North Pier\""),
        ("Working drafts", "tag:draft"),
        ("Listening", "title:listening"),
        ("Bells", "bell"),
    ]
    .map(|(name, query)| SavedLayout {
        name: name.into(),
        query: query.into(),
    });
    store.save_if_unchanged(&[], &layouts)?;
    println!("Created {} layouts in {}", layouts.len(), root.display());
    Ok(())
}
