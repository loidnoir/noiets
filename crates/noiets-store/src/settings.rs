use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, Item};

use crate::file_io::{read_file, write_atomic};

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SidebarWidth {
    Pixels(u32),
    Percent(#[serde(with = "percent")] f32),
}

mod percent {
    use serde::{Deserialize, Deserializer, Serializer};

    const INVALID: &str = "expected a sidebar percentage between 0% and 100%";

    pub fn serialize<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
        if !(*value > 0. && *value < 100.) {
            return Err(serde::ser::Error::custom(INVALID));
        }
        serializer.collect_str(&format_args!("{value}%"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
        String::deserialize(deserializer)?
            .strip_suffix('%')
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|&value| value > 0. && value < 100.)
            .ok_or_else(|| serde::de::Error::custom(INVALID))
    }
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub autosave: bool,
    pub transparency: bool,
    pub vim: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation_width: Option<SidebarWidth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes_width: Option<SidebarWidth>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autosave: false,
            transparency: false,
            vim: true,
            navigation_width: None,
            notes_width: None,
        }
    }
}

impl Settings {
    pub fn default_path() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("noiets/settings.toml"))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let (settings, _) = Self::read_document(path)?;
        Ok(settings)
    }

    pub fn update(path: &Path, change: impl FnOnce(&mut Self)) -> io::Result<()> {
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = WRITER.lock().unwrap_or_else(|err| err.into_inner());
        let (mut settings, mut doc) = Self::read_document(path)?;
        change(&mut settings);
        if settings.navigation_width.is_none() {
            doc.remove("navigation_width");
        }
        if settings.notes_width.is_none() {
            doc.remove("notes_width");
        }
        let fields = toml_edit::ser::to_document(&settings).map_err(io::Error::other)?;
        for (key, mut item) in fields.into_table() {
            if let (Some(old), Some(new)) =
                (doc.get(&key).and_then(Item::as_value), item.as_value_mut())
            {
                *new.decor_mut() = old.decor().clone();
            }
            doc[&key] = item;
        }
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        write_atomic(path, doc.to_string().as_bytes())
    }

    fn read_document(path: &Path) -> io::Result<(Self, DocumentMut)> {
        let Some(bytes) = read_file(path)? else {
            return Ok((Self::default(), DocumentMut::new()));
        };
        let doc = std::str::from_utf8(&bytes)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?
            .parse::<DocumentMut>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let settings = toml_edit::de::from_document(doc.clone())
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        Ok((settings, doc))
    }
}
