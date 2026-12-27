#![cfg(any(target_vendor = "apple", target_os = "linux"))]

use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};

use noiets_core::Vault;

#[test]
fn unavailable_templates_do_not_block_the_vault() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    let dir = root.path().join(".templates");
    let blocked = dir.join("Blocked.md");
    fs::create_dir(&dir)?;
    fs::write(root.path().join("Home.md"), "Home")?;
    fs::write(dir.join("Visible.md"), "Visible")?;
    fs::write(&blocked, "Private")?;
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000))?;
    if fs::File::open(&blocked).is_ok() {
        return Ok(());
    }
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    assert_eq!(vault.summaries().len(), 2);
    assert!(
        vault
            .summary_index(Path::new(".templates/Visible.md"))
            .is_some()
    );
    assert_eq!(vault.open_note("Home.md")?, "Home");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000))?;
    let scan = vault.rescan();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    scan?;
    assert_eq!(vault.summaries().len(), 1);
    assert_eq!(vault.text(), Some("Home"));
    Ok(())
}
