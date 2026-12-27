#![cfg(any(target_vendor = "apple", target_os = "linux"))]

use std::{fs, io, os::unix::fs::symlink, path::Path};

use noiets_core::{ImageSource, Vault};
use tempfile::tempdir;

const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

#[test]
fn paste_requires_an_active_note_and_keeps_the_cache_out_of_the_index() -> io::Result<()> {
    let root = tempdir()?;
    let state = tempdir()?;
    let note = Path::new("Work/Nested/Note.md");
    fs::create_dir_all(root.path().join(note.parent().unwrap()))?;
    fs::write(root.path().join(note), "on disk")?;
    let cache = root.path().join(".cache");
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    assert!(vault.image_source().is_none());
    assert!(vault.store_image(b"first", "png").is_err());
    assert!(!cache.exists());

    vault.open_note(note)?;
    vault.edit("unsaved")?;
    let source: ImageSource = vault.image_source().unwrap();
    assert_eq!(source, source.clone());
    assert!(source.read(".cache/missing.png").is_err());
    for ext in ["../png", ".png", "png/evil", "png\\evil", "svg", "png\0"] {
        assert!(vault.store_image(b"invalid", ext).is_err(), "{ext:?}");
    }
    assert!(!cache.exists());

    let first = vault.store_image(b"first", "PNG")?;
    let second = vault.store_image(b"second", "png")?;
    assert_eq!(first.parent(), Some(Path::new(".cache")));
    assert_eq!(second.parent(), first.parent());
    assert_ne!(first, second);
    let name = first.file_name().unwrap().to_str().unwrap();
    let stamp = name
        .strip_prefix("pasted-")
        .unwrap()
        .strip_suffix(".png")
        .unwrap();
    assert_eq!(stamp.len(), 15);
    assert_eq!(&stamp[8..9], "-");
    assert!(
        stamp[..8]
            .bytes()
            .chain(stamp[9..].bytes())
            .all(|b| b.is_ascii_digit())
    );
    assert_eq!(source.read(first.to_str().unwrap())?, b"first");
    assert_eq!(source.read(second.to_str().unwrap())?, b"second");
    assert_eq!(vault.text(), Some("unsaved"));
    assert_eq!(fs::read(root.path().join(note))?, b"on disk");

    fs::write(cache.join("Never indexed.md"), "hidden")?;
    vault.rescan()?;
    assert_eq!(vault.notes()?.len(), 1);
    assert_eq!(
        vault.folders(),
        [Path::new("Work"), Path::new("Work/Nested")]
    );
    Ok(())
}

#[test]
fn reads_local_paths_in_order_and_uses_fresh_context_after_relocation() -> io::Result<()> {
    let root = tempdir()?;
    let state = tempdir()?;
    let note = Path::new("Work/Nested/Note.md");
    for dir in [
        "Work/Nested/.cache",
        "Moved",
        ".cache",
        "assets",
        "Elsewhere",
    ] {
        fs::create_dir_all(root.path().join(dir))?;
    }
    for (name, bytes) in [
        ("Work/Nested/Note.md", "note"),
        ("Work/Nested/Map é #1.JPG", "note relative"),
        ("Work/Nested/.cache/image.png", "nested cache"),
        ("Work/parent.gif", "parent"),
        ("Map é #1.JPG", "vault relative"),
        ("assets/Map é #1.JPG", "assets"),
        (".cache/image.png", "vault cache"),
        ("Elsewhere/unlisted.webp", "no whole-vault lookup"),
    ] {
        fs::write(root.path().join(name), bytes)?;
    }
    let mut vault = Vault::with_cache(root.path(), state.path())?;
    vault.open_note(note)?;
    let source = vault.image_source().unwrap();
    let map = "Map%20%C3%A9%20%231.JPG";
    assert_eq!(source.read(map)?, b"note relative");
    assert_eq!(source.read("Map é #1.JPG")?, b"note relative");
    assert_eq!(source.read("../parent.gif")?, b"parent");
    assert_eq!(source.read(".cache/image.png")?, b"vault cache");
    assert_eq!(source.read("../../.cache/image.png")?, b"vault cache");
    assert_eq!(source.read("./%2Ecache/image.png")?, b"vault cache");
    assert!(source.read("unlisted.webp").is_err());
    assert!(source.read("../Work/Nested/.cache/image.png").is_err());

    let renamed = vault.rename_item(&vault.trash_target(note)?, "Renamed")?;
    assert_eq!(vault.image_source().unwrap().read(map)?, b"note relative");
    vault.move_item(&vault.trash_target(&renamed)?, Path::new("Moved"))?;
    let moved = vault.image_source().unwrap();
    assert_ne!(moved, source);
    assert_eq!(moved.read(map)?, b"vault relative");
    assert_eq!(moved.read(".cache/image.png")?, b"vault cache");
    vault.create_template()?;
    let template = vault.image_source().unwrap();
    fs::write(root.path().join(".templates/Map é #1.JPG"), "hidden")?;
    assert_eq!(template.read(map)?, b"vault relative");
    assert_eq!(template.read(".cache/image.png")?, b"vault cache");
    assert!(template.read(&format!(".templates/{map}")).is_err());
    assert!(template.read(&format!("../{map}")).is_err());
    fs::remove_file(root.path().join("Map é #1.JPG"))?;
    assert_eq!(template.read(map)?, b"assets");
    assert_eq!(moved.read(map)?, b"assets");
    assert!(moved.read("./Map%20%C3%A9%20%231.JPG").is_err());
    Ok(())
}

#[test]
fn rejects_unsafe_paths_in_single_file_mode() -> io::Result<()> {
    let root = tempdir()?;
    let outside = tempdir()?;
    let note = root.path().join("Note.md");
    fs::write(&note, "note")?;
    fs::write(root.path().join("ok.heif"), "ok")?;
    fs::write(root.path().join("unsafe.svg"), "svg")?;
    fs::write(root.path().join(".hidden.png"), "hidden")?;
    fs::create_dir(root.path().join("folder.png"))?;
    fs::create_dir(root.path().join(".hidden"))?;
    fs::write(outside.path().join("outside.png"), "outside")?;
    symlink(outside.path(), root.path().join("linked"))?;
    symlink("ok.heif", root.path().join("linked.png"))?;
    symlink(outside.path(), root.path().join(".cache"))?;

    let vault = Vault::open_file(&note)?;
    let source = vault.image_source().unwrap();
    assert_eq!(source.read("ok.heif")?, b"ok");
    for path in [
        ".cache/outside.png",
        "linked/outside.png",
        "linked.png",
        "linked/../ok.heif",
        "../ok.heif",
        "%2e%2e/ok.heif",
        "missing/../../ok.heif",
        "./.hidden.png",
        ".hidden/../ok.heif",
        "folder.png",
        "ok.heif/",
        "unsafe.svg",
        "ok.heif%00",
        "ok.heif%FF",
        "file:ok.heif",
        "https://host/ok.heif",
        "https%3A/host/ok.heif",
        "C:/ok.heif",
        "C:\\ok.heif",
        "/ok.heif",
        "%2Fok.heif",
        "//host/ok.heif",
    ] {
        assert!(source.read(path).is_err(), "{path:?}");
    }
    assert!(
        source
            .read(outside.path().join("outside.png").to_str().unwrap())
            .is_err()
    );
    assert!(vault.store_image(b"pasted", "png").is_err());
    assert_eq!(fs::read_dir(outside.path())?.count(), 1);

    fs::remove_file(root.path().join(".cache"))?;
    let image = vault.store_image(b"pasted", "tif")?;
    assert_eq!(source.read(image.to_str().unwrap())?, b"pasted");
    Ok(())
}

#[test]
fn vault_root_replacement_with_a_symlink_cannot_redirect_images() -> io::Result<()> {
    let work = tempdir()?;
    let root = work.path().join("vault");
    let outside = work.path().join("outside");
    fs::create_dir(&root)?;
    fs::create_dir(&outside)?;
    fs::write(root.join("Note.md"), "note")?;
    fs::write(outside.join("image.png"), b"outside")?;
    let vault = Vault::open_file(root.join("Note.md"))?;
    let source = vault.image_source().unwrap();

    fs::rename(&root, work.path().join("moved"))?;
    symlink(&outside, &root)?;
    assert!(source.read("image.png").is_err());
    assert!(vault.store_image(b"pasted", "png").is_err());
    assert!(!outside.join(".cache").exists());
    Ok(())
}

#[test]
fn a_different_directory_at_the_vault_path_cannot_redirect_images() -> io::Result<()> {
    let work = tempdir()?;
    let state = tempdir()?;
    let root = work.path().join("vault");
    let moved = work.path().join("moved");
    let replacement = work.path().join("replacement");
    let note = Path::new("Note.md");
    for (dir, bytes) in [(&root, b"original"), (&replacement, b"replaced")] {
        fs::create_dir(dir)?;
        fs::write(dir.join(note), b"note")?;
        fs::write(dir.join("image.png"), bytes)?;
    }
    let mut folder = Vault::with_cache(&root, state.path())?;
    folder.open_note(note)?;
    let single = Vault::open_file(root.join(note))?;
    let source = folder.image_source().unwrap();
    assert_eq!(source.read("image.png")?, b"original");

    fs::rename(&root, &moved)?;
    fs::rename(&replacement, &root)?;
    assert!(source.read("image.png").is_err());
    for vault in [&folder, &single] {
        assert!(vault.image_source().unwrap().read("image.png").is_err());
        assert!(vault.store_image(b"pasted", "png").is_err());
    }
    assert!(!root.join(".cache").exists());
    let reopened = Vault::open_file(root.join(note))?.image_source().unwrap();
    assert_ne!(source, reopened);
    assert_eq!(reopened.read("image.png")?, b"replaced");

    fs::rename(&root, &replacement)?;
    fs::rename(&moved, &root)?;
    assert_eq!(source.read("image.png")?, b"original");
    assert_eq!(source, single.image_source().unwrap());
    Ok(())
}

#[test]
fn enforces_encoded_size_limits_without_creating_cache_for_invalid_paste() -> io::Result<()> {
    let root = tempdir()?;
    let note = root.path().join("Note.md");
    fs::write(&note, "note")?;
    let vault = Vault::open_file(note)?;
    let mut bytes = vec![1; MAX_IMAGE_BYTES + 1];
    assert!(vault.store_image(&bytes, "webp").is_err());
    assert!(!root.path().join(".cache").exists());
    let large = fs::File::create(root.path().join("large.webp"))?;
    large.set_len(bytes.len() as u64)?;
    assert!(vault.image_source().unwrap().read("large.webp").is_err());
    bytes.pop();
    let path = vault.store_image(&bytes, "webp")?;
    assert_eq!(
        vault.image_source().unwrap().read(path.to_str().unwrap())?,
        bytes
    );
    Ok(())
}
