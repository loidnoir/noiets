use super::*;
use tempfile::tempdir;

#[test]
fn canonical_vaults_select_isolated_app_settings() -> io::Result<()> {
    let temp = tempdir()?;
    let config = temp.path().join("config/noiets");
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    fs::create_dir(&first)?;
    fs::create_dir(&second)?;
    let store = LayoutStore::for_vault_in(&first, &config)?;
    let other = LayoutStore::for_vault_in(&second, &config)?;
    assert!(store.load()?.is_empty());
    assert!(!config.exists());

    let layouts = [SavedLayout {
        name: "All notes".into(),
        query: String::new(),
    }];
    store.save(&layouts)?;
    assert_eq!(
        LayoutStore::for_vault_in(&second.join("../first"), &config)?.load()?,
        layouts
    );
    assert!(other.load()?.is_empty());
    assert!(config.join("vaults").is_dir());
    assert!(fs::read_dir(first)?.next().is_none());
    assert!(fs::read_dir(second)?.next().is_none());
    Ok(())
}

#[test]
fn rejects_settings_inside_the_vault() -> io::Result<()> {
    let temp = tempdir()?;
    assert!(LayoutStore::for_vault_in(temp.path(), &temp.path().join("config")).is_err());
    assert!(fs::read_dir(temp.path())?.next().is_none());
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_refuses_settings_redirected_into_the_vault() -> io::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("vault");
    let config = temp.path().join("config");
    fs::create_dir(&root)?;
    let store = LayoutStore::for_vault_in(&root, &config)?;
    std::os::unix::fs::symlink(&root, &config)?;
    assert_eq!(
        store.save(&[]).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(fs::read_dir(root)?.next().is_none());
    Ok(())
}
