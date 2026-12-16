use std::{fs, io};

use noiets_store::{Settings, SidebarWidth};
use tempfile::tempdir;

#[test]
fn global_preferences_round_trip_without_losing_other_keys() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path().join("noiets/settings.toml");
    let mut settings = Settings::load(&path)?;
    assert!(!settings.autosave && !settings.transparency);
    assert!(settings.vim);
    assert!(!path.exists());
    Settings::update(&path, |s| s.transparency = true)?;
    Settings::update(&path, |s| s.autosave = true)?;
    settings.transparency = true;
    settings.autosave = true;
    assert_eq!(Settings::load(&path)?, settings);
    fs::write(
        &path,
        "# local settings\nautosave = false # keep\nfuture_key = 3\n",
    )?;
    let mut settings = Settings::load(&path)?;
    assert!(settings.vim);
    settings.autosave = true;
    settings.vim = false;
    Settings::update(&path, |s| {
        s.autosave = true;
        s.vim = false;
    })?;
    let text = fs::read_to_string(&path)?;
    assert!(text.contains("# local settings\nautosave = true # keep\nfuture_key = 3\n"));
    assert_eq!(Settings::load(&path)?, settings);
    Ok(())
}

#[test]
fn sidebar_widths_round_trip_independently_of_other_settings() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path().join("settings.toml");
    fs::write(
        &path,
        "navigation_width = 190 # keep\n[future]\nvalue = 3\n",
    )?;
    let settings = Settings::load(&path)?;
    assert_eq!(settings.navigation_width, Some(SidebarWidth::Pixels(190)));
    assert_eq!(settings.notes_width, None);
    Settings::update(&path, |s| s.notes_width = Some(SidebarWidth::Percent(28.5)))?;
    Settings::update(&path, |s| s.vim = false)?;
    let settings = Settings::load(&path)?;
    assert_eq!(settings.navigation_width, Some(SidebarWidth::Pixels(190)));
    assert_eq!(settings.notes_width, Some(SidebarWidth::Percent(28.5)));
    assert!(!settings.vim);
    let text = fs::read_to_string(&path)?;
    assert!(text.contains("navigation_width = 190 # keep"));
    assert!(text.contains("notes_width = \"28.5%\""));
    assert!(text.contains("[future]\nvalue = 3"));
    Settings::update(&path, |s| {
        s.navigation_width = Some(SidebarWidth::Percent(19.))
    })?;
    assert!(fs::read_to_string(&path)?.contains("navigation_width = \"19%\" # keep"));
    Settings::update(&path, |s| s.navigation_width = None)?;
    let settings = Settings::load(&path)?;
    assert_eq!(settings.navigation_width, None);
    assert_eq!(settings.notes_width, Some(SidebarWidth::Percent(28.5)));
    Ok(())
}

#[test]
fn saving_does_not_replace_a_malformed_config() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path().join("settings.toml");
    for text in [
        "[unfinished",
        "autosave = 'no'",
        "navigation_width = 'NaN%'",
        "notes_width = '120%'",
    ] {
        fs::write(&path, text)?;
        assert_eq!(
            Settings::load(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(Settings::update(&path, |s| s.autosave = true).is_err());
        assert_eq!(fs::read_to_string(&path)?, text);
    }
    Ok(())
}
